//! Unpacking a runtime archive. The archive is checked by hash before this runs, but it is
//! still treated as hostile: a future pin could be wrong, and the cost of the checks is nil.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::{Archive, Package};

/// More entries than any llama.cpp release has had, by a wide margin.
const MAX_ENTRIES: usize = 200;
const MAX_UNPACKED: u64 = 1024 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum UnpackError {
    #[error("the archive cannot be read: {0}")]
    Unreadable(String),
    #[error("the archive is not as expected: {0}")]
    Unexpected(&'static str),
    #[error("the archive lacks {0}")]
    Missing(&'static str),
    #[error("cannot write the runtime: {0}")]
    Disk(io::Error),
}

/// Unpacks the package's files from its archives, at `archives` in the package's order, into
/// `runtimes\<dir>`, through a temporary folder renamed when everything is in place, so a
/// crash never leaves half a runtime.
pub(crate) fn unpack(
    archives: &[PathBuf],
    package: &Package,
    runtimes: &Path,
) -> Result<PathBuf, UnpackError> {
    let name = package.dir_name();
    let target = runtimes.join(&name);
    let temp = runtimes.join(format!(".{name}.{}.tmp", std::process::id()));
    remove_leftovers(runtimes, &name);

    let result = unpack_all(archives, package, &temp).and_then(|()| {
        match fs::rename(&temp, &target) {
            Ok(()) => Ok(()),
            // Installed meanwhile by another attempt: keep that one.
            Err(_) if target.is_dir() => Ok(()),
            Err(e) => Err(UnpackError::Disk(e)),
        }
    });
    let _ = fs::remove_dir_all(&temp);
    result.map(|()| target)
}

fn unpack_all(paths: &[PathBuf], package: &Package, dir: &Path) -> Result<(), UnpackError> {
    if paths.len() != package.archives.len() {
        return Err(UnpackError::Unexpected("an archive is missing"));
    }
    fs::create_dir_all(dir).map_err(UnpackError::Disk)?;
    let mut total = 0u64;
    for (path, archive) in paths.iter().zip(package.archives) {
        unpack_into(path, archive, dir, &mut total)?;
    }
    Ok(())
}

fn unpack_into(
    path: &Path,
    archive: &Archive,
    dir: &Path,
    total: &mut u64,
) -> Result<(), UnpackError> {
    let file = fs::File::open(path).map_err(UnpackError::Disk)?;
    let mut zip = zip::ZipArchive::new(io::BufReader::new(file))
        .map_err(|e| UnpackError::Unreadable(e.to_string()))?;
    if zip.len() > MAX_ENTRIES {
        return Err(UnpackError::Unexpected("it has too many entries"));
    }
    let mut found = vec![false; archive.files.len()];
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|e| UnpackError::Unreadable(e.to_string()))?;
        // Only exact, flat names from the package's list are taken, so no entry name can
        // reach outside `dir`.
        let Some(slot) = archive
            .files
            .iter()
            .position(|f| f.as_bytes() == entry.name_raw())
        else {
            continue;
        };
        if found[slot] {
            return Err(UnpackError::Unexpected("a file appears twice"));
        }
        if !entry.is_file() || entry.is_symlink() {
            return Err(UnpackError::Unexpected("a listed file is not a plain file"));
        }
        let declared = entry.size();
        *total = total
            .checked_add(declared)
            .filter(|t| *t <= MAX_UNPACKED)
            .ok_or(UnpackError::Unexpected("it unpacks to more than 1 GB"))?;
        // A name another archive of the package already wrote is refused by `create_new`.
        let mut out =
            fs::File::create_new(dir.join(archive.files[slot])).map_err(UnpackError::Disk)?;
        // Reading to the end makes the zip reader check the entry's CRC.
        let copied = io::copy(&mut (&mut entry).take(declared + 1), &mut out).map_err(|e| {
            if e.kind() == io::ErrorKind::InvalidData {
                UnpackError::Unexpected("a file does not match its checksum")
            } else {
                UnpackError::Disk(e)
            }
        })?;
        if copied != declared {
            return Err(UnpackError::Unexpected(
                "a file is not the size the archive states",
            ));
        }
        out.sync_all().map_err(UnpackError::Disk)?;
        found[slot] = true;
    }
    if let Some(missing) = found.iter().position(|f| !f) {
        return Err(UnpackError::Missing(archive.files[missing]));
    }
    Ok(())
}

/// Temporary folders from an install that crashed.
fn remove_leftovers(runtimes: &Path, name: &str) {
    let Ok(entries) = fs::read_dir(runtimes) else {
        return;
    };
    let prefix = format!(".{name}.");
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let file_name = file_name.to_string_lossy();
        if file_name.starts_with(&prefix) && file_name.ends_with(".tmp") {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
