//! The llama.cpp builds this version of the app may install (ADR 0003).

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// The processor only.
    Cpu,
    /// Graphics cards through Vulkan, and the processor for what does not fit on them.
    Vulkan,
}

impl fmt::Display for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Backend::Cpu => "cpu",
            Backend::Vulkan => "vulkan",
        })
    }
}

/// One release archive of llama.cpp, and the files the app takes from it.
#[derive(Debug)]
pub struct Package {
    /// The llama.cpp build number, such as "b12977".
    pub build: &'static str,
    pub backend: Backend,
    pub url: &'static str,
    /// The archive's size and SHA-256, carried by the app, never read from the server.
    pub size: u64,
    pub sha256: [u8; 32],
    /// The files to unpack: the server, the memory planner and what they load. The archive
    /// holds more tools; they are left out.
    pub files: &'static [&'static str],
    /// What those files take on disk.
    pub unpacked: u64,
}

impl Package {
    /// The folder under `runtimes\`, such as `b12977-cpu`.
    pub fn dir_name(&self) -> String {
        format!("{}-{}", self.build, self.backend)
    }

    /// The archive's file name, from its URL.
    pub fn archive_name(&self) -> &'static str {
        self.url.rsplit('/').next().unwrap_or(self.url)
    }
}

/// The server, the memory planner and the processor backends: one for each instruction set,
/// of which llama.cpp loads the best the processor has.
const CPU_FILES: &[&str] = &[
    "llama-server.exe",
    "llama-server-impl.dll",
    "llama-fit-params.exe",
    "llama-fit-params-impl.dll",
    "llama-common.dll",
    "llama.dll",
    "mtmd.dll",
    "ggml.dll",
    "ggml-base.dll",
    "ggml-cpu-alderlake.dll",
    "ggml-cpu-cannonlake.dll",
    "ggml-cpu-cascadelake.dll",
    "ggml-cpu-cooperlake.dll",
    "ggml-cpu-haswell.dll",
    "ggml-cpu-icelake.dll",
    "ggml-cpu-ivybridge.dll",
    "ggml-cpu-piledriver.dll",
    "ggml-cpu-sandybridge.dll",
    "ggml-cpu-sapphirerapids.dll",
    "ggml-cpu-skylakex.dll",
    "ggml-cpu-sse42.dll",
    "ggml-cpu-x64.dll",
    "ggml-cpu-zen4.dll",
    "libomp.dll",
    "LICENSE-LLVM-OpenMP",
];

const VULKAN_FILES: &[&str] = &[
    "llama-server.exe",
    "llama-server-impl.dll",
    "llama-fit-params.exe",
    "llama-fit-params-impl.dll",
    "llama-common.dll",
    "llama.dll",
    "mtmd.dll",
    "ggml.dll",
    "ggml-base.dll",
    "ggml-cpu-alderlake.dll",
    "ggml-cpu-cannonlake.dll",
    "ggml-cpu-cascadelake.dll",
    "ggml-cpu-cooperlake.dll",
    "ggml-cpu-haswell.dll",
    "ggml-cpu-icelake.dll",
    "ggml-cpu-ivybridge.dll",
    "ggml-cpu-piledriver.dll",
    "ggml-cpu-sandybridge.dll",
    "ggml-cpu-sapphirerapids.dll",
    "ggml-cpu-skylakex.dll",
    "ggml-cpu-sse42.dll",
    "ggml-cpu-x64.dll",
    "ggml-cpu-zen4.dll",
    "libomp.dll",
    "LICENSE-LLVM-OpenMP",
    "ggml-vulkan.dll",
];

pub static CPU: Package = Package {
    build: "b12977",
    backend: Backend::Cpu,
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b12977/llama-b12977-bin-win-cpu-x64.zip",
    size: 25_598_865,
    sha256: hex("1c61e1b217253870cd32b1f8b066c8d9873776b30a3f26720f33468361dd78f8"),
    files: CPU_FILES,
    unpacked: 49_729_821,
};

/// The processor build plus the Vulkan backend, which llama.cpp loads when a driver for it
/// is present and skips otherwise (ADR 0009).
pub static VULKAN: Package = Package {
    build: "b12977",
    backend: Backend::Vulkan,
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b12977/llama-b12977-bin-win-vulkan-x64.zip",
    size: 38_599_391,
    sha256: hex("7eb25d19b6279242eadcd6bca45a1ffb2660b7de7fe074014ae6e2dc739c511f"),
    files: VULKAN_FILES,
    unpacked: 93_050_653,
};

/// The package for this machine: Vulkan when Windows lists a graphics adapter, the
/// processor build otherwise.
pub fn for_machine(has_gpu: bool) -> &'static Package {
    if has_gpu { &VULKAN } else { &CPU }
}

/// A SHA-256 written as 64 hex digits, checked when the app is compiled.
pub(crate) const fn hex(digits: &str) -> [u8; 32] {
    let bytes = digits.as_bytes();
    assert!(bytes.len() == 64, "a SHA-256 is 64 hex digits");
    let mut out = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        out[i] = nibble(bytes[2 * i]) << 4 | nibble(bytes[2 * i + 1]);
        i += 1;
    }
    out
}

const fn nibble(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        _ => panic!("a SHA-256 is lowercase hex"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_digests_decode() {
        let d = hex("1c61e1b217253870cd32b1f8b066c8d9873776b30a3f26720f33468361dd78f8");
        assert_eq!(d[0], 0x1c);
        assert_eq!(d[31], 0xf8);
    }

    #[test]
    fn the_vulkan_package_is_the_cpu_package_and_its_backend() {
        assert_eq!(VULKAN.dir_name(), "b12977-vulkan");
        assert_eq!(VULKAN.archive_name(), "llama-b12977-bin-win-vulkan-x64.zip");
        assert_eq!(VULKAN.build, CPU.build);
        assert!(CPU.files.iter().all(|f| VULKAN.files.contains(f)));
        assert_eq!(VULKAN.files.len(), CPU.files.len() + 1);
        assert!(VULKAN.files.contains(&"ggml-vulkan.dll"));
        assert!(std::ptr::eq(for_machine(true), &VULKAN));
        assert!(std::ptr::eq(for_machine(false), &CPU));
    }

    #[test]
    fn the_cpu_package_is_consistent() {
        assert_eq!(CPU.dir_name(), "b12977-cpu");
        assert_eq!(CPU.archive_name(), "llama-b12977-bin-win-cpu-x64.zip");
        assert!(CPU.files.contains(&"llama-server.exe"));
        assert!(CPU.files.contains(&"llama-fit-params.exe"));
        assert!(CPU.files.iter().all(|f| !f.contains(['/', '\\', ':'])));
        let mut sorted = CPU.files.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), CPU.files.len());
    }
}
