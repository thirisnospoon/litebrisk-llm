//! Whether a model fits this computer (docs/adr/0004-memory-fit.md).
//!
//! The numbers come from llama.cpp's planner; this module only turns them into a verdict a
//! person can act on. Memory on a graphics card and system memory are separate pools and are
//! never added together.

/// Memory one device would use, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    pub weights: u64,
    /// The KV cache, which grows with the context length.
    pub context: u64,
    /// Scratch buffers for computing.
    pub compute: u64,
}

impl Usage {
    pub fn total(&self) -> u64 {
        self.weights
            .saturating_add(self.context)
            .saturating_add(self.compute)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Device {
    /// System memory, used by the processor.
    Host,
    /// A graphics card, by the name the runtime gives it.
    Gpu(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceUsage {
    pub device: Device,
    pub usage: Usage,
}

/// Where the planner could put the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// Everywhere the runtime puts it by default: all of it on the graphics card, or all of
    /// it in memory for a processor-only runtime.
    Whole,
    /// Only this many layers fit on the graphics card; the rest run on the processor.
    Split { gpu_layers: u32 },
    /// Nothing the planner tried fits.
    None,
}

/// The planner's answer for one model file at one context length.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Estimate {
    /// Tokens of context the estimate is for.
    pub context: u32,
    /// The context the user's setting asked for, capped at the model's maximum. When
    /// `context` is shorter, the memory limit cut it.
    pub wanted: u32,
    pub placement: Placement,
    /// Memory per device for that placement; for [`Placement::None`], for the default one.
    pub devices: Vec<DeviceUsage>,
}

impl Estimate {
    /// System memory the model would use.
    pub fn host(&self) -> Usage {
        self.devices
            .iter()
            .find(|d| d.device == Device::Host)
            .map(|d| d.usage)
            .unwrap_or_default()
    }

    /// Everything the model would use, on every device.
    pub fn total(&self) -> u64 {
        self.devices
            .iter()
            .fold(0u64, |sum, d| sum.saturating_add(d.usage.total()))
    }

    /// Adds a projector of `bytes` (ADR 0014) where llama-server puts it: on the graphics
    /// card the model uses, or in system memory when it uses none. The planner does not
    /// count projectors, so this is the file's size; its working buffers are not known
    /// before it loads.
    pub fn add_projector(&mut self, bytes: u64) {
        let at = self
            .devices
            .iter()
            .position(|d| matches!(d.device, Device::Gpu(_)) && d.usage.weights > 0)
            .or_else(|| self.devices.iter().position(|d| d.device == Device::Host));
        let at = match at {
            Some(at) => at,
            None => {
                self.devices.push(DeviceUsage {
                    device: Device::Host,
                    usage: Usage::default(),
                });
                self.devices.len() - 1
            }
        };
        let weights = &mut self.devices[at].usage.weights;
        *weights = weights.saturating_add(bytes);
    }

    /// Adds what another model loaded with this one takes, device by device (ADR 0020).
    pub fn add(&mut self, other: &Estimate) {
        for d in &other.devices {
            match self.devices.iter_mut().find(|own| own.device == d.device) {
                Some(own) => {
                    own.usage.weights = own.usage.weights.saturating_add(d.usage.weights);
                    own.usage.context = own.usage.context.saturating_add(d.usage.context);
                    own.usage.compute = own.usage.compute.saturating_add(d.usage.compute);
                }
                None => self.devices.push(d.clone()),
            }
        }
    }

    pub fn uses_gpu(&self) -> bool {
        self.devices
            .iter()
            .any(|d| matches!(d.device, Device::Gpu(_)) && d.usage.weights > 0)
    }

    fn gpu(&self) -> u64 {
        self.devices
            .iter()
            .filter(|d| matches!(d.device, Device::Gpu(_)))
            .map(|d| d.usage.total())
            .max()
            .unwrap_or(0)
    }
}

/// System memory, in bytes, and how much of it models may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    /// What can be given to a program now without pushing others out to disk.
    pub available: u64,
    /// What models may use: the user's setting, or [`default_limit`].
    pub limit: u64,
    /// The memory of a graphics card that has its own. The limit does not cover it. `None`
    /// for no card, or one that borrows system memory, which the limit then covers.
    pub discrete_gpu: Option<u64>,
}

const GIB: u64 = 1 << 30;
/// What llama.cpp's planner keeps free on a graphics card by default.
const GPU_MARGIN: u64 = GIB;

/// Memory models may use unless the user sets a limit: all of it but a reserve for Windows
/// and other programs, the larger of 4 GB and a quarter.
pub fn default_limit(total: u64) -> u64 {
    total.saturating_sub((4 * GIB).max(total / 4)).max(GIB)
}

impl Memory {
    /// The part of `e` the limit applies to: what stays in system memory when a graphics
    /// card has memory of its own, everything otherwise.
    pub fn counted(&self, e: &Estimate) -> u64 {
        match self.discrete_gpu {
            Some(_) => e.host().total(),
            None => e.total(),
        }
    }

    /// Room for everything a model uses, on any device: what [`longest_context`] fills.
    /// Whether `e` fits: what the limit covers within it, everything within [`Self::room`],
    /// and what goes on a graphics card with its own memory within that card's memory.
    pub fn holds(&self, e: &Estimate) -> bool {
        let on_cards = e
            .devices
            .iter()
            .filter(|d| matches!(d.device, Device::Gpu(_)))
            .fold(0u64, |sum, d| sum.saturating_add(d.usage.total()));
        let cards_ok = self
            .discrete_gpu
            .is_none_or(|gpu| on_cards <= gpu.saturating_sub(GPU_MARGIN));
        self.counted(e) <= self.limit && e.total() <= self.room() && cards_ok
    }

    pub fn room(&self) -> u64 {
        self.limit.saturating_add(
            self.discrete_gpu
                .map_or(0, |gpu| gpu.saturating_sub(GPU_MARGIN)),
        )
    }
}

/// Context lengths a person may pick. `Auto` takes the longest that fits the limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ContextChoice {
    #[default]
    Auto,
    Tokens(u32),
}

/// The shortest context worth chatting with; below it, the model does not fit.
pub const MIN_CONTEXT: u32 = 2048;
/// A model that fits only with less than this runs with reduced settings.
pub const GOOD_CONTEXT: u32 = 8192;
/// The longest context Automatic picks: the KV cache is allocated when the model loads, so
/// more costs memory whether the chat uses it or not.
pub const AUTO_CONTEXT: u32 = 32_768;
/// The lengths the planner is asked about to find how memory grows with the context.
pub const PROBES: [u32; 2] = [4096, 8192];
const STEP: u32 = 1024;

impl ContextChoice {
    /// The context this choice aims for on a model trained for `model_max` tokens (`None`
    /// when the file does not say).
    pub fn wanted(self, model_max: Option<u32>) -> u32 {
        let cap = match self {
            ContextChoice::Auto => AUTO_CONTEXT,
            ContextChoice::Tokens(n) => n.max(MIN_CONTEXT),
        };
        model_max.map_or(cap, |max| cap.min(max.max(MIN_CONTEXT)))
    }
}

/// The longest context up to `wanted` whose memory fits in `room`, from what the model
/// needs at two context lengths: llama.cpp's numbers grow linearly with the context. A
/// multiple of 1,024 tokens, or `None` when not even [`MIN_CONTEXT`] fits.
pub fn longest_context(at: [(u32, u64); 2], room: u64, wanted: u32) -> Option<u32> {
    let [(c0, m0), (c1, m1)] = at;
    if c1 <= c0 {
        return None;
    }
    // Bytes per token; a model whose memory does not grow with the context (or seems to
    // shrink, from rounding) is limited by its fixed part only.
    let per_token = m1.saturating_sub(m0) as f64 / f64::from(c1 - c0);
    let fixed = m0 as f64 - per_token * f64::from(c0);
    let longest = if per_token > 0.0 {
        ((room as f64 - fixed) / per_token).min(f64::from(u32::MAX))
    } else if fixed <= room as f64 {
        f64::from(u32::MAX)
    } else {
        0.0
    };
    if longest < f64::from(MIN_CONTEXT) {
        return None;
    }
    let longest = (longest as u32).min(wanted);
    let rounded = if longest == wanted {
        wanted
    } else {
        longest / STEP * STEP
    };
    (rounded >= MIN_CONTEXT).then_some(rounded)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    RunsWell,
    /// Runs, but with part of it moved to the processor or a shorter context.
    Reduced,
    WillNotFit,
    /// The planner could not answer.
    Unknown,
}

/// The one line of reason shown next to a verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Fits within the memory limit, and that much is free now.
    Fits { needed: u64, limit: u64 },
    /// Fits on a graphics card with memory of its own; `needed` is what it takes there.
    OnGpu { needed: u64 },
    /// Fits the limit, but more memory is in use now than leaves room for it.
    TightNow { needed: u64, available: u64 },
    /// Only part fits on the graphics card; the rest runs on the slower processor.
    Split,
    /// Fits only with a context shorter than wanted.
    ShortContext { context: u32 },
    /// Would fit this computer's memory, but not the limit set for models.
    OverLimit { needed: u64, limit: u64 },
    /// More than this computer's memory.
    TooLarge { needed: u64, total: u64 },
    /// More than the graphics card and system memory can hold, even split between them.
    TooLargeEvenSplit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Assessment {
    pub verdict: Verdict,
    pub reason: Reason,
}

pub fn assess(estimate: &Estimate, memory: Memory) -> Assessment {
    let counted = memory.counted(estimate);
    let (verdict, reason) = if estimate.placement == Placement::None {
        if estimate.uses_gpu() {
            (Verdict::WillNotFit, Reason::TooLargeEvenSplit)
        } else {
            (
                Verdict::WillNotFit,
                Reason::TooLarge {
                    needed: counted,
                    total: memory.total,
                },
            )
        }
    } else if counted > memory.limit {
        let reason = if counted < memory.total {
            Reason::OverLimit {
                needed: counted,
                limit: memory.limit,
            }
        } else {
            Reason::TooLarge {
                needed: counted,
                total: memory.total,
            }
        };
        (Verdict::WillNotFit, reason)
    } else if matches!(estimate.placement, Placement::Split { .. }) {
        (Verdict::Reduced, Reason::Split)
    } else if estimate.context < estimate.wanted.min(GOOD_CONTEXT) {
        (
            Verdict::Reduced,
            Reason::ShortContext {
                context: estimate.context,
            },
        )
    } else if counted > memory.available {
        (
            Verdict::RunsWell,
            Reason::TightNow {
                needed: counted,
                available: memory.available,
            },
        )
    } else if estimate.uses_gpu() && memory.discrete_gpu.is_some() {
        (
            Verdict::RunsWell,
            Reason::OnGpu {
                needed: estimate.gpu(),
            },
        )
    } else {
        (
            Verdict::RunsWell,
            Reason::Fits {
                needed: counted,
                limit: memory.limit,
            },
        )
    };
    Assessment { verdict, reason }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * MIB;

    #[test]
    fn a_projector_goes_with_the_model() {
        let gpu = Device::Gpu("Vulkan0".into());
        let mut on_card = Estimate {
            context: 4096,
            wanted: 4096,
            placement: Placement::Whole,
            devices: vec![
                DeviceUsage {
                    device: Device::Host,
                    usage: usage(10, 0, 5),
                },
                DeviceUsage {
                    device: gpu,
                    usage: usage(500, 90, 20),
                },
            ],
        };
        on_card.add_projector(100 * MIB);
        assert_eq!(on_card.devices[1].usage.weights, 600 * MIB);
        assert_eq!(on_card.devices[0].usage.weights, 10 * MIB);

        let mut on_processor = Estimate {
            devices: vec![DeviceUsage {
                device: Device::Host,
                usage: usage(500, 90, 20),
            }],
            ..on_card.clone()
        };
        on_processor.add_projector(100 * MIB);
        assert_eq!(on_processor.devices[0].usage.weights, 600 * MIB);

        let mut empty = Estimate {
            devices: Vec::new(),
            ..on_card
        };
        empty.add_projector(100 * MIB);
        assert_eq!(empty.host().weights, 100 * MIB);
    }

    #[test]
    fn a_card_with_its_own_memory_must_hold_what_goes_on_it() {
        let gpu = Device::Gpu("CUDA0".into());
        let both = Estimate {
            context: 8192,
            wanted: 8192,
            placement: Placement::Split { gpu_layers: 30 },
            devices: vec![
                DeviceUsage {
                    device: Device::Host,
                    usage: usage(2000, 200, 100),
                },
                DeviceUsage {
                    device: gpu,
                    usage: usage(6000, 1000, 500),
                },
            ],
        };
        let memory = |card_gb: u64| Memory {
            total: 32 * GIB,
            available: 20 * GIB,
            limit: 24 * GIB,
            discrete_gpu: Some(card_gb * GIB),
        };
        assert!(
            !memory(8).holds(&both),
            "7.3 GB on an 8 GB card leaves no margin"
        );
        assert!(memory(12).holds(&both));
        let shared = Memory {
            discrete_gpu: None,
            ..memory(8)
        };
        assert!(shared.holds(&both));
    }

    #[test]
    fn a_helper_adds_up_device_by_device() {
        let gpu = Device::Gpu("Vulkan0".into());
        let mut model = Estimate {
            context: 8192,
            wanted: 8192,
            placement: Placement::Whole,
            devices: vec![DeviceUsage {
                device: gpu.clone(),
                usage: usage(8600, 1280, 300),
            }],
        };
        let helper = Estimate {
            devices: vec![
                DeviceUsage {
                    device: Device::Host,
                    usage: usage(158, 0, 16),
                },
                DeviceUsage {
                    device: gpu,
                    usage: usage(604, 896, 30),
                },
            ],
            ..model.clone()
        };
        let before = model.total();
        model.add(&helper);
        assert_eq!(model.total(), before + helper.total());
        assert_eq!(model.devices.len(), 2);
        assert_eq!(model.devices[0].usage, usage(9204, 2176, 330));
        assert_eq!(model.host(), usage(158, 0, 16));
    }

    fn usage(weights: u64, context: u64, compute: u64) -> Usage {
        Usage {
            weights: weights * MIB,
            context: context * MIB,
            compute: compute * MIB,
        }
    }

    fn host_only(placement: Placement, u: Usage) -> Estimate {
        Estimate {
            context: 4096,
            wanted: 4096,
            placement,
            devices: vec![DeviceUsage {
                device: Device::Host,
                usage: u,
            }],
        }
    }

    fn with_gpu(placement: Placement, gpu: Usage, host: Usage) -> Estimate {
        Estimate {
            context: 4096,
            wanted: 4096,
            placement,
            devices: vec![
                DeviceUsage {
                    device: Device::Gpu("Vulkan0".into()),
                    usage: gpu,
                },
                DeviceUsage {
                    device: Device::Host,
                    usage: host,
                },
            ],
        }
    }

    const PLENTY: Memory = Memory {
        total: 28 * GIB,
        available: 20 * GIB,
        limit: 21 * GIB,
        discrete_gpu: None,
    };

    #[test]
    fn a_small_model_on_the_processor_runs_well() {
        // Qwen3 0.6B Q8_0 at 4K context, as the CPU planner reports it.
        let e = host_only(Placement::Whole, usage(604, 448, 312));
        assert_eq!(
            assess(&e, PLENTY),
            Assessment {
                verdict: Verdict::RunsWell,
                reason: Reason::Fits {
                    needed: 1364 * MIB,
                    limit: 21 * GIB
                }
            }
        );
    }

    #[test]
    fn little_free_memory_now_is_said_so() {
        let e = host_only(Placement::Whole, usage(8000, 1000, 500));
        let busy = Memory {
            available: 6 * GIB,
            ..PLENTY
        };
        assert_eq!(
            assess(&e, busy).reason,
            Reason::TightNow {
                needed: 9500 * MIB,
                available: 6 * GIB
            }
        );
    }

    #[test]
    fn a_model_larger_than_memory_will_not_fit() {
        let e = host_only(Placement::None, usage(604, 109_396, 1004));
        let a = assess(&e, PLENTY);
        assert_eq!(a.verdict, Verdict::WillNotFit);
        assert_eq!(
            a.reason,
            Reason::TooLarge {
                needed: 111_004 * MIB,
                total: 28 * GIB
            }
        );
    }

    #[test]
    fn a_model_on_the_graphics_card_reports_that_pool_only() {
        let e = with_gpu(Placement::Whole, usage(604, 448, 312), usage(157, 0, 12));
        let discrete = Memory {
            discrete_gpu: Some(8 * GIB),
            ..PLENTY
        };
        assert_eq!(
            assess(&e, discrete).reason,
            Reason::OnGpu { needed: 1364 * MIB }
        );
        // A card that shares system memory is one pool with it, counted against the limit.
        assert_eq!(
            assess(&e, PLENTY).reason,
            Reason::Fits {
                needed: 1533 * MIB,
                limit: PLENTY.limit
            }
        );
    }

    #[test]
    fn a_split_model_runs_with_reduced_settings() {
        let e = with_gpu(
            Placement::Split { gpu_layers: 9 },
            usage(285, 2000, 300),
            usage(476, 5000, 398),
        );
        assert_eq!(
            assess(&e, PLENTY),
            Assessment {
                verdict: Verdict::Reduced,
                reason: Reason::Split
            }
        );
    }

    #[test]
    fn more_than_the_limit_but_less_than_memory_names_the_limit() {
        let e = host_only(Placement::Whole, usage(20_000, 2000, 500));
        assert_eq!(
            assess(&e, PLENTY),
            Assessment {
                verdict: Verdict::WillNotFit,
                reason: Reason::OverLimit {
                    needed: 22_500 * MIB,
                    limit: 21 * GIB
                }
            }
        );
    }

    #[test]
    fn an_integrated_card_counts_against_the_limit() {
        // An integrated card borrows system memory: its part counts too.
        let e = with_gpu(
            Placement::Whole,
            usage(20_000, 2000, 300),
            usage(157, 0, 12),
        );
        assert_eq!(assess(&e, PLENTY).verdict, Verdict::WillNotFit);
        // A discrete card has memory of its own: only what stays in system memory counts.
        let discrete = Memory {
            discrete_gpu: Some(24 * GIB),
            ..PLENTY
        };
        assert_eq!(assess(&e, discrete).verdict, Verdict::RunsWell);
    }

    #[test]
    fn a_context_cut_by_the_limit_is_reduced() {
        let mut e = host_only(Placement::Whole, usage(604, 448, 312));
        e.wanted = 32_768;
        assert_eq!(
            assess(&e, PLENTY),
            Assessment {
                verdict: Verdict::Reduced,
                reason: Reason::ShortContext { context: 4096 }
            }
        );
        // Cut, but still at 8K or more: that is enough to run well.
        e.context = 8192;
        assert_eq!(assess(&e, PLENTY).verdict, Verdict::RunsWell);
        // The model's own maximum is not a cut.
        e.context = 4096;
        e.wanted = 4096;
        assert_eq!(assess(&e, PLENTY).verdict, Verdict::RunsWell);
    }

    #[test]
    fn the_default_limit_leaves_room_for_windows() {
        assert_eq!(default_limit(28 * GIB), 21 * GIB);
        assert_eq!(default_limit(16 * GIB), 12 * GIB);
        assert_eq!(default_limit(8 * GIB), 4 * GIB);
        assert_eq!(default_limit(4 * GIB), GIB);
        assert_eq!(default_limit(0), GIB);
    }

    #[test]
    fn the_longest_context_fills_the_room() {
        // Qwen3 0.6B on the 680M: 1,089 MiB at 4K and 1,557 MiB at 8K, everything counted.
        let at = [(4096, 1089 * MIB), (8192, 1557 * MIB)];
        // 117 KiB per token over a fixed 621 MiB: 2 GiB holds 12,489 tokens.
        assert_eq!(longest_context(at, 2 * GIB, 32_768), Some(12_288));
        assert_eq!(longest_context(at, 21 * GIB, 32_768), Some(32_768));
        // Never past what was wanted, even when that is not a multiple of 1,024.
        assert_eq!(longest_context(at, 21 * GIB, 40_000), Some(40_000));
        assert_eq!(longest_context(at, 21 * GIB, 30_500), Some(30_500));
        // Not even the minimum.
        assert_eq!(longest_context(at, 800 * MIB, 32_768), None);
    }

    #[test]
    fn odd_planner_numbers_do_not_break_the_search() {
        // No growth with the context: only the fixed part decides.
        let flat = [(4096, GIB), (8192, GIB)];
        assert_eq!(longest_context(flat, 2 * GIB, 32_768), Some(32_768));
        assert_eq!(longest_context(flat, GIB / 2, 32_768), None);
        // Shrinking from rounding is treated as flat.
        let shrinking = [(4096, GIB + 1), (8192, GIB)];
        assert_eq!(longest_context(shrinking, 2 * GIB, 32_768), Some(32_768));
        // Probes out of order, and huge numbers.
        assert_eq!(
            longest_context([(8192, GIB), (4096, GIB)], 2 * GIB, 32_768),
            None
        );
        let huge = [(4096, u64::MAX / 2), (8192, u64::MAX)];
        assert_eq!(longest_context(huge, u64::MAX, 32_768), Some(8192));
    }

    #[test]
    fn the_wanted_context_respects_the_model() {
        assert_eq!(ContextChoice::Auto.wanted(None), AUTO_CONTEXT);
        assert_eq!(ContextChoice::Auto.wanted(Some(40_960)), AUTO_CONTEXT);
        assert_eq!(ContextChoice::Auto.wanted(Some(8192)), 8192);
        assert_eq!(ContextChoice::Tokens(65_536).wanted(Some(40_960)), 40_960);
        assert_eq!(ContextChoice::Tokens(512).wanted(None), MIN_CONTEXT);
        assert_eq!(ContextChoice::Auto.wanted(Some(100)), MIN_CONTEXT);
    }

    #[test]
    fn too_large_even_split_does_not_add_pools() {
        let e = with_gpu(Placement::None, usage(604, 43_764, 412), usage(157, 0, 398));
        assert_eq!(assess(&e, PLENTY).reason, Reason::TooLargeEvenSplit);
    }

    #[test]
    fn huge_numbers_do_not_overflow() {
        let u = Usage {
            weights: u64::MAX,
            context: u64::MAX,
            compute: 1,
        };
        assert_eq!(u.total(), u64::MAX);
    }
}
