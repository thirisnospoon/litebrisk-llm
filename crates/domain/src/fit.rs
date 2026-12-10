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

    fn uses_gpu(&self) -> bool {
        self.devices
            .iter()
            .any(|d| matches!(d.device, Device::Gpu(_)) && d.usage.weights > 0)
    }
}

/// System memory, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    /// What can be given to a program now without pushing others out to disk.
    pub available: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    RunsWell,
    /// Runs, but with part of it moved to the processor or a smaller context.
    Reduced,
    WillNotFit,
    /// The planner could not answer.
    Unknown,
}

/// The one line of reason shown next to a verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Fits in system memory, and that much is free now.
    Fits { needed: u64, total: u64 },
    /// Fits on the graphics card; `needed` is what it takes there.
    OnGpu { needed: u64 },
    /// Fits this computer, but more memory is in use now than leaves room for it.
    TightNow { needed: u64, available: u64 },
    /// Only part fits on the graphics card; the rest runs on the slower processor.
    Split,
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
    let host = estimate.host().total();
    let (verdict, reason) = match estimate.placement {
        Placement::None if estimate.uses_gpu() => (Verdict::WillNotFit, Reason::TooLargeEvenSplit),
        Placement::None => (
            Verdict::WillNotFit,
            Reason::TooLarge {
                needed: host,
                total: memory.total,
            },
        ),
        Placement::Split { .. } => (Verdict::Reduced, Reason::Split),
        Placement::Whole if host > memory.available => (
            Verdict::RunsWell,
            Reason::TightNow {
                needed: host,
                available: memory.available,
            },
        ),
        Placement::Whole if estimate.uses_gpu() => {
            let needed = estimate
                .devices
                .iter()
                .filter(|d| matches!(d.device, Device::Gpu(_)))
                .map(|d| d.usage.total())
                .max()
                .unwrap_or(0);
            (Verdict::RunsWell, Reason::OnGpu { needed })
        }
        Placement::Whole => (
            Verdict::RunsWell,
            Reason::Fits {
                needed: host,
                total: memory.total,
            },
        ),
    };
    Assessment { verdict, reason }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * MIB;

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
                    total: 28 * GIB
                }
            }
        );
    }

    #[test]
    fn little_free_memory_now_is_said_so() {
        let e = host_only(Placement::Whole, usage(8000, 1000, 500));
        let busy = Memory {
            total: 28 * GIB,
            available: 6 * GIB,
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
        assert_eq!(
            assess(&e, PLENTY).reason,
            Reason::OnGpu { needed: 1364 * MIB }
        );
    }

    #[test]
    fn a_split_model_runs_with_reduced_settings() {
        let e = with_gpu(
            Placement::Split { gpu_layers: 9 },
            usage(285, 12_504, 1977),
            usage(476, 31_260, 398),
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
