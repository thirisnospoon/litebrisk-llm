//! The release zip rides at the end of the setup executable:
//! `<exe><zip><zip length: u64 LE><MAGIC>`. `cargo xtask dist` appends it; the uninstaller is
//! the same executable without it.
//!
//! Code signing puts the Authenticode certificate table after everything else (padded to 8
//! bytes), so the trailer is looked for before that table when the PE header names one.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

const MAGIC: &[u8; 8] = b"LBLLMZIP";
const TRAILER: u64 = 16;

/// Where the signature table starts when `file` is a signed PE file, else its length.
fn content_end(file: &mut File, len: u64) -> u64 {
    let mut read = |at: u64, buf: &mut [u8]| {
        file.seek(SeekFrom::Start(at))
            .and_then(|_| file.read_exact(buf))
            .is_ok()
    };
    let (mut b4, mut b2, mut b8) = ([0u8; 4], [0u8; 2], [0u8; 8]);
    if !read(0x3c, &mut b4) {
        return len;
    }
    let pe = u64::from(u32::from_le_bytes(b4));
    if !read(pe, &mut b4) || &b4 != b"PE\0\0" || !read(pe + 24, &mut b2) {
        return len;
    }
    // The data directories follow the optional header's fixed part: 96 bytes in PE32, 112
    // in PE32+. The security directory is the fifth; its address is a file offset.
    let dirs = pe
        + 24
        + if u16::from_le_bytes(b2) == 0x20b {
            112
        } else {
            96
        };
    if !read(dirs + 4 * 8, &mut b8) {
        return len;
    }
    let at = u64::from(u32::from_le_bytes([b8[0], b8[1], b8[2], b8[3]]));
    let size = u64::from(u32::from_le_bytes([b8[4], b8[5], b8[6], b8[7]]));
    if at > 0 && size > 0 && at.saturating_add(size) <= len {
        at
    } else {
        len
    }
}

/// Where the zip starts in `exe` and how long it is, when it carries one.
pub fn find(exe: &Path) -> Option<(u64, u64)> {
    let mut file = File::open(exe).ok()?;
    let len = file.metadata().ok()?.len();
    let end = content_end(&mut file, len);
    // Up to 7 bytes of padding may sit between the trailer and a signature.
    let pads = if end == len { 0..1 } else { 0..8 };
    for pad in pads {
        let at = end.checked_sub(TRAILER + pad)?;
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut trailer = [0u8; 16];
        file.read_exact(&mut trailer).ok()?;
        if &trailer[8..] == MAGIC {
            let mut size = [0u8; 8];
            size.copy_from_slice(&trailer[..8]);
            let zip_len = u64::from_le_bytes(size);
            return Some((at.checked_sub(zip_len)?, zip_len));
        }
    }
    None
}

/// Copies the first `len` bytes of `src` to `dest`: the executable without its zip.
pub fn copy_head(src: &Path, len: u64, dest: &Path) -> io::Result<()> {
    let from = File::open(src)?;
    let mut to = File::create(dest)?;
    io::copy(&mut from.take(len), &mut to)?;
    to.sync_all()
}

/// Writes the zip carried by `exe` to `dest`.
pub fn extract(exe: &Path, (start, len): (u64, u64), dest: &Path) -> io::Result<()> {
    let mut from = File::open(exe)?;
    from.seek(SeekFrom::Start(start))?;
    let mut to = File::create(dest)?;
    let copied = io::copy(&mut from.take(len), &mut to)?;
    if copied != len {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the setup is cut short",
        ));
    }
    to.sync_all()
}

/// Appends `zip` to `exe` as its payload: the packaging step, before any code signing.
pub fn append(exe: &Path, zip: &Path) -> io::Result<()> {
    let mut from = File::open(zip)?;
    let mut to = std::fs::OpenOptions::new().append(true).open(exe)?;
    let len = io::copy(&mut from, &mut to)?;
    to.write_all(&len.to_le_bytes())?;
    to.write_all(MAGIC)?;
    to.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zip_goes_in_and_comes_out() {
        let dir = crate::test_dir::TestDir::new();
        let (exe, zip) = (dir.path().join("s.exe"), dir.path().join("p.zip"));
        std::fs::write(&exe, b"MZ program").unwrap();
        assert_eq!(find(&exe), None);
        std::fs::write(&zip, b"PK zip bytes").unwrap();
        append(&exe, &zip).unwrap();
        let at = find(&exe).unwrap();
        assert_eq!(at, (10, 12));
        extract(&exe, at, &dir.path().join("out.zip")).unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("out.zip")).unwrap(),
            b"PK zip bytes"
        );
        copy_head(&exe, at.0, &dir.path().join("u.exe")).unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("u.exe")).unwrap(),
            b"MZ program"
        );
        assert_eq!(find(&dir.path().join("u.exe")), None);
    }

    #[test]
    fn the_zip_is_found_before_a_signature() {
        let dir = crate::test_dir::TestDir::new();
        let (exe, zip) = (dir.path().join("s.exe"), dir.path().join("p.zip"));
        // A minimal PE32+ header whose security directory points past the payload.
        let mut head = vec![0u8; 0x200];
        head[..2].copy_from_slice(b"MZ");
        head[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        head[0x80..0x84].copy_from_slice(b"PE\0\0");
        head[0x98..0x9a].copy_from_slice(&0x20bu16.to_le_bytes());
        std::fs::write(&exe, &head).unwrap();
        std::fs::write(&zip, b"PK zip").unwrap();
        append(&exe, &zip).unwrap();
        let mut bytes = std::fs::read(&exe).unwrap();
        bytes.extend_from_slice(&[0, 0]);
        let signature_at = bytes.len() as u32;
        bytes.extend_from_slice(&[7u8; 24]);
        let directory = 0x98 + 112 + 32;
        bytes[directory..directory + 4].copy_from_slice(&signature_at.to_le_bytes());
        bytes[directory + 4..directory + 8].copy_from_slice(&24u32.to_le_bytes());
        std::fs::write(&exe, &bytes).unwrap();
        assert_eq!(find(&exe), Some((0x200, 6)));
    }

    #[test]
    fn a_lying_trailer_is_not_a_payload() {
        let dir = crate::test_dir::TestDir::new();
        let exe = dir.path().join("s.exe");
        let mut bytes = b"MZ".to_vec();
        bytes.extend_from_slice(&u64::MAX.to_le_bytes());
        bytes.extend_from_slice(MAGIC);
        std::fs::write(&exe, &bytes).unwrap();
        assert_eq!(find(&exe), None);
    }
}
