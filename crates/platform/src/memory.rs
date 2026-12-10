//! System memory.

use std::io;
use std::mem::size_of;

use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// Physical memory of the machine, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemMemory {
    /// Installed memory usable by Windows (less than what is installed when an integrated
    /// GPU reserves part of it).
    pub total: u64,
    /// Memory that can be given to a process now without writing other memory to disk.
    pub available: u64,
}

pub fn system() -> io::Result<SystemMemory> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is writable and its `dwLength` is set, as the API requires.
    unsafe { GlobalMemoryStatusEx(&mut status) }?;
    Ok(SystemMemory {
        total: status.ullTotalPhys,
        available: status.ullAvailPhys,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn available_memory_is_part_of_total() {
        let m = system().unwrap();
        assert!(m.total > 0);
        assert!(m.available <= m.total);
    }
}
