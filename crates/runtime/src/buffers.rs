//! What a loaded model takes, as llama.cpp reports it while loading: the size of every
//! buffer it allocates, by device. The server process's working set is no measure of
//! this: Windows trims it under memory pressure, and memory the graphics driver holds for
//! the process is not in it, so it can read tens of megabytes for a model of 9 GB.

use domain::fit::{Device, DeviceUsage, Usage};

/// Distinct buffers kept, by device and kind. A model mapped from disk on the processor
/// reports one line per mapped piece, a hundred or more, which add up into one.
const MAX_BUFFERS: usize = 64;
const MIB: f64 = 1024.0 * 1024.0;
/// A petabyte: any figure above it is a misreading.
const MAX_MIB: f64 = (1u64 << 30) as f64;

/// The buffers the server's log has reported so far.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Buffers {
    found: Vec<(String, Kind, u64)>,
    /// The projector's weights, reported before the device they go to (ADR 0014).
    projector: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Weights,
    Context,
    Compute,
}

impl Buffers {
    /// Takes in one line of the log, without color codes. Lines that are not a buffer
    /// report are ignored.
    pub(crate) fn read(&mut self, line: &str) {
        // `load_hparams: model size:         98.95 MiB`, then
        // `mtmd_backends: using Vulkan0 backend`.
        if let Some((_, size)) = line.split_once("load_hparams: model size:") {
            self.projector = mib(size).map(|mib| (mib * MIB) as u64);
            return;
        }
        if let Some((_, rest)) = line.split_once("mtmd_backends: using ") {
            if let (Some(bytes), Some(device)) =
                (self.projector.take(), rest.trim().strip_suffix(" backend"))
                && !device.is_empty()
                && !device.contains(char::is_whitespace)
            {
                self.add(device, Kind::Weights, bytes);
            }
            return;
        }
        // `load_tensors:      Vulkan0 model buffer size =   604.15 MiB`
        let Some((head, size)) = line.split_once(" buffer size = ") else {
            return;
        };
        let Some(mib) = mib(size) else {
            return;
        };
        let mut words = head.split_whitespace().rev();
        let (Some(kind), Some(device)) = (words.next(), words.next()) else {
            return;
        };
        let kind = match kind {
            "model" => Kind::Weights,
            // The KV cache, and the state of recurrent layers: both grow with the context.
            "KV" | "RS" => Kind::Context,
            "compute" | "output" => Kind::Compute,
            _ => return,
        };
        // A line with no device before the kind starts with the function's name.
        if device.ends_with(':') {
            return;
        }
        self.add(device, kind, (mib * MIB) as u64);
    }

    /// Lines for the same device and kind add up: a mapped model comes in pieces, and a
    /// model with a sliding window reports two KV caches on one device.
    fn add(&mut self, device: &str, kind: Kind, bytes: u64) {
        if let Some(found) = self
            .found
            .iter_mut()
            .find(|(d, k, _)| d == device && *k == kind)
        {
            found.2 = found.2.saturating_add(bytes);
        } else if self.found.len() < MAX_BUFFERS {
            self.found.push((device.to_owned(), kind, bytes));
        }
    }

    /// What the model takes on each device: system memory first, then each graphics card
    /// in the order the log named it. Empty until the log reports a buffer.
    pub(crate) fn usage(&self) -> Vec<DeviceUsage> {
        let mut devices: Vec<DeviceUsage> = Vec::new();
        for (name, kind, bytes) in &self.found {
            let device = device(name);
            let at = match devices.iter().position(|d| d.device == device) {
                Some(at) => at,
                None => {
                    devices.push(DeviceUsage {
                        device,
                        usage: Usage::default(),
                    });
                    devices.len() - 1
                }
            };
            let usage = &mut devices[at].usage;
            let part = match kind {
                Kind::Weights => &mut usage.weights,
                Kind::Context => &mut usage.context,
                Kind::Compute => &mut usage.compute,
            };
            *part = part.saturating_add(*bytes);
        }
        devices.sort_by_key(|d| d.device != Device::Host);
        devices
    }
}

/// `  604.15 MiB` as a number of MiB, if it is one that makes sense.
fn mib(text: &str) -> Option<f64> {
    text.trim()
        .strip_suffix("MiB")
        .and_then(|n| n.trim().parse::<f64>().ok())
        .filter(|n| n.is_finite() && (0.0..=MAX_MIB).contains(n))
}

/// `CPU`, `CPU_Mapped` and `CPU_REPACK` are system memory, and so are the buffers a
/// graphics backend keeps on the processor's side (`Vulkan_Host`, `CUDA_Host`).
fn device(name: &str) -> Device {
    if name.starts_with("CPU") || name.ends_with("_Host") {
        Device::Host
    } else {
        Device::Gpu(name.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: u64 = 1024 * 1024;

    fn read(log: &str) -> Vec<DeviceUsage> {
        let mut buffers = Buffers::default();
        for line in log.lines() {
            buffers.read(line);
        }
        buffers.usage()
    }

    #[test]
    fn reads_a_model_on_the_graphics_card() {
        // From llama-server b12977 with Qwen3 0.6B on a Radeon 680M.
        let usage = read(
            "0.00.637.367 I load_tensors: offloaded 29/29 layers to GPU\n\
             0.00.637.372 I load_tensors:      Vulkan0 model buffer size =   604.15 MiB\n\
             0.00.637.374 I load_tensors:  Vulkan_Host model buffer size =   157.65 MiB\n\
             0.00.790.287 I llama_context: Vulkan_Host  output buffer size =     2.32 MiB\n\
             0.00.827.238 I llama_kv_cache:    Vulkan0 KV buffer size =   448.00 MiB\n\
             0.00.827.253 I llama_kv_cache: size =  448.00 MiB (  4096 cells,  28 layers,  4/1 seqs), K (f16):  224.00 MiB, V (f16):  224.00 MiB\n\
             0.00.850.398 I sched_reserve:    Vulkan0 compute buffer size =    26.08 MiB\n\
             0.00.850.404 I sched_reserve: Vulkan_Host compute buffer size =    12.08 MiB\n\
             0.00.914.624 I srv    load_model: prompt cache is enabled, size limit: 8192 MiB\n",
        );
        assert_eq!(usage.len(), 2);
        assert_eq!(usage[0].device, Device::Host);
        assert_eq!(usage[0].usage.weights, (157.65 * M as f64) as u64);
        assert_eq!(
            usage[0].usage.compute,
            (2.32 * M as f64) as u64 + (12.08 * M as f64) as u64
        );
        assert_eq!(usage[0].usage.context, 0);
        assert_eq!(usage[1].device, Device::Gpu("Vulkan0".into()));
        assert_eq!(usage[1].usage.context, 448 * M);
        // The breakdown table llama.cpp prints for the same load: 1078 MiB on the card.
        assert_eq!(usage[1].usage.total() / M, 1078);
    }

    #[test]
    fn reads_a_model_on_the_processor_and_a_sliding_window_cache() {
        let usage = read(
            "load_tensors:   CPU_Mapped model buffer size =  1000.00 MiB\n\
             load_tensors:   CPU_REPACK model buffer size =   500.00 MiB\n\
             llama_kv_cache:        CPU KV buffer size =   100.00 MiB\n\
             llama_kv_cache:        CPU KV buffer size =    20.00 MiB\n\
             llama_memory_recurrent:        CPU RS buffer size =     5.00 MiB\n\
             sched_reserve:        CPU compute buffer size =    30.00 MiB\n",
        );
        assert_eq!(
            usage,
            vec![DeviceUsage {
                device: Device::Host,
                usage: Usage {
                    weights: 1500 * M,
                    context: 125 * M,
                    compute: 30 * M,
                },
            }]
        );
    }

    #[test]
    fn ignores_what_is_not_a_buffer_report() {
        for line in [
            "",
            "load_tensors: model buffer size = 10.00 MiB",
            "load_tensors: Vulkan0 model buffer size = 10.00 GiB",
            "load_tensors: Vulkan0 model buffer size = -10.00 MiB",
            "load_tensors: Vulkan0 model buffer size = NaN MiB",
            "load_tensors: Vulkan0 model buffer size = inf MiB",
            "load_tensors: Vulkan0 model buffer size = 1e300 MiB",
            "load_tensors: Vulkan0 weird buffer size = 10.00 MiB",
            "load_tensors: Vulkan0 model buffer size = ",
            "srv  update:  - cache state: 0 prompts, 0.000 MiB (limits: 8192.000 MiB)",
        ] {
            assert!(read(line).is_empty(), "{line:?}");
        }
    }

    #[test]
    fn a_flood_of_lines_is_bounded() {
        let mut buffers = Buffers::default();
        for n in 0..10_000 {
            buffers.read(&format!("x: Vulkan{n} model buffer size = 10.00 MiB"));
        }
        assert_eq!(buffers.found.len(), MAX_BUFFERS);
        let mut buffers = Buffers::default();
        for _ in 0..20_000 {
            buffers.read("x: CPU model buffer size = 1000000000.00 MiB");
        }
        assert_eq!(buffers.found.len(), 1);
        assert_eq!(
            buffers.usage()[0].usage.weights,
            u64::MAX,
            "adds up without overflow"
        );
    }

    #[test]
    fn a_projector_counts_on_the_device_it_uses() {
        // From llama-server b12977 with SmolVLM 256M and its projector on a Radeon 680M.
        let usage = read(
            "0.00.404.082 I load_tensors:      Vulkan0 model buffer size =   136.47 MiB\n\
             0.00.537.576 I load_hparams: model size:         98.95 MiB\n\
             0.00.537.577 I load_hparams: metadata size:      0.07 MiB\n\
             0.00.682.077 I mtmd_backends: using Vulkan0 backend\n\
             0.00.703.188 I mtmd_context:    Vulkan0 compute buffer size =    21.00 MiB\n\
             0.00.703.195 I mtmd_context:        CPU compute buffer size =     3.00 MiB",
        );
        let gpu = &usage[1];
        assert_eq!(gpu.device, Device::Gpu("Vulkan0".into()));
        assert_eq!(
            gpu.usage.weights,
            (136.47 * MIB) as u64 + (98.95 * MIB) as u64
        );
        assert_eq!(gpu.usage.compute, 21 * M);
        assert_eq!(usage[0].usage.compute, 3 * M);
        // On the processor.
        let usage = read(
            "load_hparams: model size:         98.95 MiB\n\
             mtmd_backends: using CPU backend",
        );
        assert_eq!(usage[0].device, Device::Host);
        assert_eq!(usage[0].usage.weights, (98.95 * MIB) as u64);
        // A backend line without a size before it adds nothing.
        assert!(read("mtmd_backends: using Vulkan0 backend").is_empty());
    }

    #[test]
    fn a_model_mapped_in_many_pieces_adds_up() {
        let mut log = String::new();
        for _ in 0..150 {
            log.push_str("load_tensors:   CPU_Mapped model buffer size =    10.00 MiB\n");
        }
        log.push_str("load_tensors:   CPU_REPACK model buffer size =  6075.00 MiB\n");
        log.push_str("llama_kv_cache:        CPU KV buffer size =  1280.00 MiB\n");
        let usage = read(&log);
        assert_eq!(usage.len(), 1);
        assert_eq!(usage[0].usage.weights, (1500 + 6075) * M);
        assert_eq!(usage[0].usage.context, 1280 * M);
    }
}
