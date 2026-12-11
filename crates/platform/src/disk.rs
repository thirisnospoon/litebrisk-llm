use std::fs::File;
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::FSCTL_SET_SPARSE;
use windows::core::PCWSTR;

/// Bytes this user may still write on the volume that holds `path`, which must exist.
pub fn free_space(path: &Path) -> io::Result<u64> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0u64;
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call; the one
    // out-pointer is a valid u64 and the others are null, which the API allows.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut available), None, None) }?;
    Ok(available)
}

/// Creates `path` as a sparse file of `len` bytes that starts with `head`; the rest reads
/// as zeros and takes no disk space. Fails on a volume without sparse files rather than
/// allocating the whole length.
pub fn create_sparse(path: &Path, head: &[u8], len: u64) -> io::Result<()> {
    if head.len() as u64 > len {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the start is longer than the file",
        ));
    }
    let mut file = File::options().write(true).create_new(true).open(path)?;
    let handle = HANDLE(file.as_raw_handle());
    let mut returned = 0u32;
    // SAFETY: `handle` is an open file handle owned by `file`, which outlives the call;
    // FSCTL_SET_SPARSE takes no input or output buffer, and `returned` is a valid u32.
    let marked = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_SET_SPARSE,
            None,
            0,
            None,
            0,
            Some(&mut returned),
            None,
        )
    };
    let written = marked
        .map_err(io::Error::from)
        .and_then(|()| file.write_all(head))
        .and_then(|()| file.set_len(len));
    if let Err(error) = written {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sparse_file_is_long_but_holds_only_its_start() {
        let dir = std::env::temp_dir().join(format!("platform-sparse-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("big.bin");
        let len = 64 * 1024 * 1024 * 1024;
        create_sparse(&path, b"GGUF-head", len).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), len);
        let mut start = [0u8; 12];
        std::io::Read::read_exact(&mut File::open(&path).unwrap(), &mut start).unwrap();
        assert_eq!(&start, b"GGUF-head\0\0\0");
        // A second file of that name is refused, not overwritten.
        assert!(create_sparse(&path, b"x", 1).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_start_longer_than_the_file_is_refused() {
        let path = std::env::temp_dir().join(format!("platform-short-{}", std::process::id()));
        assert!(create_sparse(&path, b"abc", 2).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn the_temp_folder_has_some_space() {
        assert!(free_space(&std::env::temp_dir()).unwrap() > 0);
    }

    #[test]
    fn a_missing_path_is_an_error() {
        assert!(free_space(Path::new(r"Q:\no\such\folder\here")).is_err());
    }
}
