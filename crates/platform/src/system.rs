//! What Windows says about itself and the processor, for problem reports.

use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::install::{get_dword, get_string};

const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
const PROCESSOR: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";

/// The Windows release, such as "Windows 11 Pro 24H2 (build 26100.2605)", or `None` if the
/// registry does not say.
pub fn windows_version() -> Option<String> {
    let build: u32 = get_string(HKEY_LOCAL_MACHINE, CURRENT_VERSION, "CurrentBuild")?
        .trim()
        .parse()
        .ok()?;
    let product = get_string(HKEY_LOCAL_MACHINE, CURRENT_VERSION, "ProductName")
        .unwrap_or_else(|| "Windows".into());
    // Windows 11 still calls itself Windows 10 here; the build number tells them apart.
    let product = if build >= 22000 {
        product.replacen("Windows 10", "Windows 11", 1)
    } else {
        product
    };
    let release =
        get_string(HKEY_LOCAL_MACHINE, CURRENT_VERSION, "DisplayVersion").unwrap_or_default();
    let revision = get_dword(HKEY_LOCAL_MACHINE, CURRENT_VERSION, "UBR")
        .map(|r| format!(".{r}"))
        .unwrap_or_default();
    let release = if release.is_empty() {
        String::new()
    } else {
        format!(" {release}")
    };
    Some(format!("{product}{release} (build {build}{revision})"))
}

/// The processor's name, such as "AMD Ryzen 7 7735HS with Radeon Graphics".
pub fn processor() -> Option<String> {
    let name = get_string(HKEY_LOCAL_MACHINE, PROCESSOR, "ProcessorNameString")?;
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    (!name.is_empty()).then_some(name)
}

/// How far into today it is on the user's clock.
pub fn seconds_since_midnight() -> u32 {
    // SAFETY: takes nothing and returns a struct.
    let now = unsafe { GetLocalTime() };
    u32::from(now.wHour) * 3600 + u32::from(now.wMinute) * 60 + u32::from(now.wSecond)
}

/// The display language of Windows, as far as the app tells them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayLanguage {
    Russian,
    Ukrainian,
    Other,
}

pub fn display_language() -> DisplayLanguage {
    // SAFETY: takes nothing and only returns the language identifier.
    let id = unsafe { GetUserDefaultUILanguage() };
    // The low ten bits are the language, the rest the region.
    match id & 0x3ff {
        0x19 => DisplayLanguage::Russian,
        0x22 => DisplayLanguage::Ukrainian,
        _ => DisplayLanguage::Other,
    }
}

/// Logical processors.
pub fn processor_threads() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machine_describes_itself() {
        let windows = windows_version().unwrap();
        assert!(windows.starts_with("Windows"), "{windows}");
        assert!(windows.contains("(build "), "{windows}");
        assert!(!processor().unwrap().is_empty());
        assert!(processor_threads() >= 1);
    }
}
