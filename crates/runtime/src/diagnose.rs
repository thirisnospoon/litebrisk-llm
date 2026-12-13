//! Why the runtime stopped, read from its exit code and the last lines of its log, so the
//! app can say what happened and offer the likeliest fix.

use crate::Exited;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Diagnosis {
    /// The model, its context or a compute buffer did not fit in memory.
    OutOfMemory,
    /// The file is not a whole GGUF model: cut short, damaged, or not a model.
    DamagedFile,
    /// This llama.cpp build does not know the model's architecture, named if the log did.
    UnknownArchitecture(Option<String>),
    /// A DLL the runtime loads is missing, or a graphics driver is too old for it.
    MissingLibrary,
    /// The port picked for it was taken by another program, twice.
    PortTaken,
    Unknown,
}

/// STATUS_DLL_NOT_FOUND and STATUS_ENTRYPOINT_NOT_FOUND, as the exit codes Windows reports.
const DLL_NOT_FOUND: i32 = 0xC000_0135_u32 as i32;
const ENTRY_NOT_FOUND: i32 = 0xC000_0139_u32 as i32;

pub fn diagnose(exited: &Exited) -> Diagnosis {
    if matches!(exited.code, Some(DLL_NOT_FOUND | ENTRY_NOT_FOUND)) {
        return Diagnosis::MissingLibrary;
    }
    let log: Vec<String> = exited.log.iter().map(|l| l.to_ascii_lowercase()).collect();
    let any = |needles: &[&str]| log.iter().any(|l| needles.iter().any(|n| l.contains(n)));
    // Memory first: a failed allocation also ends in "failed to load model".
    if any(&[
        "out of memory",
        "outofdevicememory",
        "failed to allocate",
        "unable to allocate",
        "memory allocation of",
        "cudamalloc failed",
        "not enough memory",
        "failed to create context",
    ]) {
        return Diagnosis::OutOfMemory;
    }
    if let Some(line) = log
        .iter()
        .zip(&exited.log)
        .find(|(l, _)| l.contains("unknown model architecture"))
    {
        let name = line
            .1
            .rsplit(':')
            .next()
            .map(|n| n.trim().trim_matches('\'').to_owned())
            .filter(|n| !n.is_empty() && n.len() <= 64);
        return Diagnosis::UnknownArchitecture(name);
    }
    if any(&[
        "invalid magic",
        "not within the file bounds",
        "corrupted or incomplete",
        "failed to read tensor",
        "failed to read key",
        "failed to read header",
        "failed to read magic",
        "gguf_init_from_file",
        "invalid gguf",
        "tensor data is not",
    ]) {
        return Diagnosis::DamagedFile;
    }
    if any(&[
        "cuda driver version is insufficient",
        "no cuda-capable device",
        "failed to load library",
        "cannot load library",
        "could not load",
    ]) {
        return Diagnosis::MissingLibrary;
    }
    if any(&["couldn't bind", "failed to bind", "address already in use"]) {
        return Diagnosis::PortTaken;
    }
    Diagnosis::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exited(code: Option<i32>, lines: &[&str]) -> Exited {
        Exited {
            code,
            log: lines.iter().map(|l| (*l).to_owned()).collect(),
        }
    }

    #[test]
    fn llama_cpp_failures_are_told_apart() {
        let cases = [
            (
                vec![
                    "ggml_vulkan: Device memory allocation of size 4294967296 failed.",
                    "llama_model_load: error loading model: unable to allocate Vulkan0 buffer",
                    "srv load_model: failed to load model",
                ],
                Diagnosis::OutOfMemory,
            ),
            (
                vec![
                    "llama_init_from_model: failed to initialize the context: failed to allocate \
                     buffer for kv cache",
                ],
                Diagnosis::OutOfMemory,
            ),
            (
                vec![
                    "llama_model_load: error loading model: tensor 'blk.3.ffn_up.weight' data is \
                     not within the file bounds, model is corrupted or incomplete",
                    "srv load_model: failed to load model",
                ],
                Diagnosis::DamagedFile,
            ),
            (
                vec!["gguf_init_from_file_impl: invalid magic characters: 'abcd', expected 'GGUF'"],
                Diagnosis::DamagedFile,
            ),
            (
                vec![
                    "llama_model_load: error loading model: error loading model architecture: \
                     unknown model architecture: 'qwen9'",
                ],
                Diagnosis::UnknownArchitecture(Some("qwen9".into())),
            ),
            (
                vec!["couldn't bind HTTP server socket, hostname: 127.0.0.1, port: 5000"],
                Diagnosis::PortTaken,
            ),
            (
                vec!["CUDA error: CUDA driver version is insufficient for CUDA runtime version"],
                Diagnosis::MissingLibrary,
            ),
            (vec!["something else"], Diagnosis::Unknown),
        ];
        for (lines, want) in cases {
            assert_eq!(diagnose(&exited(Some(1), &lines)), want, "{lines:?}");
        }
        assert_eq!(
            diagnose(&exited(Some(DLL_NOT_FOUND), &[])),
            Diagnosis::MissingLibrary
        );
        assert_eq!(diagnose(&exited(None, &[])), Diagnosis::Unknown);
    }
}
