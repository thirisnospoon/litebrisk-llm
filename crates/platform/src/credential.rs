//! Secrets kept in Windows Credential Manager, as generic credentials of the current user.

use std::io;

use windows::Win32::Foundation::{ERROR_NOT_FOUND, FILETIME};
use windows::Win32::Security::Credentials::{
    CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
    CredReadW, CredWriteW,
};
use windows::core::{HSTRING, PWSTR};

/// Credential Manager refuses larger secrets.
const MAX_SECRET: usize = 2560;

/// The secret stored under `target`, or `None` if there is none.
pub fn read(target: &str) -> io::Result<Option<Vec<u8>>> {
    let name = HSTRING::from(target);
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `name` is a NUL-terminated wide string that outlives the call; `found` receives
    // a buffer that is freed below with CredFree.
    let read = unsafe { CredReadW(&name, CRED_TYPE_GENERIC, None, &mut found) };
    if let Err(error) = read {
        if error.code() == ERROR_NOT_FOUND.to_hresult() {
            return Ok(None);
        }
        return Err(error.into());
    }
    // SAFETY: the call succeeded, so `found` points at a credential Windows allocated, valid
    // until CredFree below.
    let credential = unsafe { &*found };
    let size = credential.CredentialBlobSize as usize;
    let secret = if credential.CredentialBlob.is_null() || size == 0 {
        Vec::new()
    } else {
        // SAFETY: the blob is `CredentialBlobSize` bytes long and lives in the same buffer.
        unsafe { std::slice::from_raw_parts(credential.CredentialBlob, size) }.to_vec()
    };
    // SAFETY: `found` came from CredReadW and is freed once; `credential` is not used after.
    unsafe { CredFree(found.cast()) };
    Ok(Some(secret))
}

/// Stores `secret` under `target`, replacing what was there.
pub fn write(target: &str, secret: &[u8]) -> io::Result<()> {
    if secret.len() > MAX_SECRET {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the secret is too long for Credential Manager",
        ));
    }
    let mut name: Vec<u16> = target.encode_utf16().chain([0]).collect();
    let mut blob = secret.to_vec();
    let credential = CREDENTIALW {
        Flags: CRED_FLAGS(0),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        Comment: PWSTR::null(),
        LastWritten: FILETIME::default(),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: std::ptr::null_mut(),
        TargetAlias: PWSTR::null(),
        UserName: PWSTR::null(),
    };
    // SAFETY: every pointer in `credential` points into `name` or `blob`, which outlive the
    // call; Windows copies what it keeps.
    unsafe { CredWriteW(&credential, 0) }?;
    Ok(())
}

/// Removes the secret under `target`. Removing one that is not there is not an error.
pub fn delete(target: &str) -> io::Result<()> {
    let name = HSTRING::from(target);
    // SAFETY: `name` is a NUL-terminated wide string that outlives the call.
    match unsafe { CredDeleteW(&name, CRED_TYPE_GENERIC, None) } {
        Ok(()) => Ok(()),
        Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_written_read_back_and_deleted() {
        let target = format!("platform-test/{}", std::process::id());
        assert_eq!(read(&target).unwrap(), None);
        write(&target, b"first").unwrap();
        write(&target, b"second").unwrap();
        assert_eq!(read(&target).unwrap().as_deref(), Some(&b"second"[..]));
        delete(&target).unwrap();
        assert_eq!(read(&target).unwrap(), None);
        delete(&target).unwrap();
    }

    #[test]
    fn a_secret_too_long_is_refused() {
        assert!(write("platform-test/long", &[0; MAX_SECRET + 1]).is_err());
    }
}
