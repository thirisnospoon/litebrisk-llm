//! Graphics adapters as DXGI reports them.
//!
//! This is what Windows knows about the hardware. Whether CUDA or Vulkan works on an adapter
//! is a separate question that only the inference runtime can answer.

use std::io;

use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND,
    IDXGIDevice, IDXGIFactory1,
};
use windows::core::Interface;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter {
    pub name: String,
    pub vendor: Vendor,
    pub device_id: u32,
    /// Memory on the adapter itself. For an integrated GPU this is the small part of system
    /// memory the firmware sets aside for it.
    pub dedicated_memory: u64,
    /// System memory the adapter may borrow, shared with everything else on the machine.
    pub shared_memory: u64,
    /// Identifies the adapter until the next restart.
    pub luid: u64,
    /// The driver's version, such as "31.0.24033.1003", if Windows reports it.
    pub driver: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vendor {
    Amd,
    Intel,
    Nvidia,
    Other(u32),
}

impl Vendor {
    fn from_pci_id(id: u32) -> Self {
        match id {
            0x1002 | 0x1022 => Vendor::Amd,
            0x8086 => Vendor::Intel,
            0x10de => Vendor::Nvidia,
            other => Vendor::Other(other),
        }
    }
}

/// Hardware adapters, in the order Windows ranks them. Software renderers are left out.
pub fn adapters() -> io::Result<Vec<Adapter>> {
    // SAFETY: plain call; the factory is a reference-counted COM object released on drop.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }?;
    let mut found = Vec::new();
    for index in 0.. {
        // SAFETY: `factory` is a live COM object; an index past the end returns NOT_FOUND.
        let adapter = match unsafe { factory.EnumAdapters1(index) } {
            Ok(adapter) => adapter,
            Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(e) => return Err(e.into()),
        };
        // SAFETY: `adapter` is a live COM object returned by the factory.
        let desc: DXGI_ADAPTER_DESC1 = unsafe { adapter.GetDesc1() }?;
        if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
            continue;
        }
        // SAFETY: `adapter` is a live COM object; the GUID is a static constant.
        let driver = unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }
            .ok()
            .map(driver_version);
        found.push(Adapter {
            name: utf16_until_nul(&desc.Description),
            vendor: Vendor::from_pci_id(desc.VendorId),
            device_id: desc.DeviceId,
            dedicated_memory: desc.DedicatedVideoMemory as u64,
            shared_memory: desc.SharedSystemMemory as u64,
            luid: (u64::from(desc.AdapterLuid.HighPart as u32) << 32)
                | u64::from(desc.AdapterLuid.LowPart),
            driver,
        });
    }
    Ok(found)
}

/// The four 16-bit parts of a driver's version number, most significant first.
fn driver_version(raw: i64) -> String {
    let raw = raw as u64;
    let part = |shift: u32| (raw >> shift) & 0xffff;
    format!("{}.{}.{}.{}", part(48), part(32), part(16), part(0))
}

fn utf16_until_nul(text: &[u16]) -> String {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adapters_can_be_listed() {
        // CI machines may have no hardware adapter at all; listing must still succeed.
        let adapters = adapters().unwrap();
        for a in &adapters {
            assert!(!a.name.is_empty());
        }
    }

    #[test]
    fn driver_versions_read_as_four_parts() {
        let raw = (31i64 << 48) | (24033 << 16) | 1003;
        assert_eq!(driver_version(raw), "31.0.24033.1003");
    }

    #[test]
    fn vendor_ids_map_to_vendors() {
        assert_eq!(Vendor::from_pci_id(0x10de), Vendor::Nvidia);
        assert_eq!(Vendor::from_pci_id(0x1002), Vendor::Amd);
        assert_eq!(Vendor::from_pci_id(0x8086), Vendor::Intel);
        assert_eq!(Vendor::from_pci_id(0x1414), Vendor::Other(0x1414));
    }

    #[test]
    fn names_stop_at_the_first_nul() {
        let mut raw = [0u16; 8];
        raw[..3].copy_from_slice(&[b'G' as u16, b'P' as u16, b'U' as u16]);
        assert_eq!(utf16_until_nul(&raw), "GPU");
        assert_eq!(utf16_until_nul(&[b'A' as u16; 4]), "AAAA");
    }
}
