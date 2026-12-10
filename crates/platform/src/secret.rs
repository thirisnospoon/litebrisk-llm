//! Secrets the app hands to its own child processes: random keys, and files only the user
//! who owns them can open.

use std::fs::File;
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::FromRawHandle;
use std::path::Path;

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE, FILE_SHARE_MODE,
};
use windows::core::{PCWSTR, w};

/// Fills `buf` from the system's cryptographic random number generator.
pub fn random(buf: &mut [u8]) -> io::Result<()> {
    // SAFETY: the buffer is a valid, writable slice; no algorithm handle is needed with the
    // system-preferred flag.
    unsafe { BCryptGenRandom(None, buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok()?;
    Ok(())
}

/// Creates `path`, which must not exist, with `bytes` in it and an access list that lets
/// only the file's owner open it. Inherited permissions of the folder do not apply.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // Protected DACL with one entry: full access for the owner.
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the SDDL string is a static NUL-terminated literal; `descriptor` receives a
    // LocalAlloc'd descriptor that is freed below.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("D:P(A;;FA;;;OW)"),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )
    }?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `wide` is NUL-terminated and outlives the call; `attributes` points at the
    // descriptor converted above, which is still allocated.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_GENERIC_WRITE.0,
            FILE_SHARE_MODE(0),
            Some(&attributes),
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    };
    // SAFETY: the descriptor came from LocalAlloc in the conversion and is used no more.
    unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    let handle = handle?;
    // SAFETY: `handle` is a file handle just opened for writing and owned by nobody else.
    let mut file = unsafe { File::from_raw_handle(handle.0) };
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_bytes_differ() {
        let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
        random(&mut a).unwrap();
        random(&mut b).unwrap();
        assert_ne!(a, b);
        assert_ne!(a, [0; 32]);
    }

    #[test]
    fn a_private_file_is_readable_by_its_owner_only() {
        let path =
            std::env::temp_dir().join(format!("litebrisk-private-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        write_private(&path, b"secret").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"secret");
        // A second create must not replace it.
        assert!(write_private(&path, b"other").is_err());

        let acl = std::process::Command::new("icacls")
            .arg(&path)
            .output()
            .unwrap();
        let acl = String::from_utf8_lossy(&acl.stdout).into_owned();
        std::fs::remove_file(&path).unwrap();
        let entries: Vec<&str> = acl.lines().filter(|l| l.contains(":(")).collect();
        assert_eq!(entries.len(), 1, "{acl}");
        assert!(entries[0].contains("OWNER RIGHTS"), "{acl}");
    }
}
