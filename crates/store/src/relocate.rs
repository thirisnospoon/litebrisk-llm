//! Moving the data folder to another place (ADR 0005): copy, check, switch, then delete the
//! old folder once the app runs from the new one.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::folder::{FOLDER_NAME, POINTER_FILE};
use crate::{DataFolder, Environment};

/// Written into the new folder before the switch: the old folder's path, for the next start
/// to delete it.
const MOVED_FROM: &str = "moved-from";
/// What the copy leaves out: the lock is this process's, the database is copied by SQLite.
const NOT_COPIED: [&str; 6] = [
    "app.lock",
    "app.sqlite3",
    "app.sqlite3-wal",
    "app.sqlite3-shm",
    "app.sqlite3-journal",
    MOVED_FROM,
];
/// Written anew in the new folder from what is in memory, so its copy may differ in size:
/// the old one is deleted by name.
const REWRITTEN: &str = "settings.json";
/// Deeper than anything the app writes; a deeper tree is not the app's.
const MAX_DEPTH: usize = 16;
const MAX_FILES: usize = 100_000;
const BUFFER: usize = 1 << 20;

#[derive(Debug, thiserror::Error)]
pub enum MoveError {
    #[error("{0} is inside the data folder")]
    Inside(PathBuf),
    #[error("{0} is already the data folder")]
    Same(PathBuf),
    #[error("{0} already exists and is not empty")]
    NotEmpty(PathBuf),
    #[error("{0} is not a full path")]
    Relative(PathBuf),
    #[error("the data folder holds more files or deeper folders than the app writes")]
    TooLarge,
    #[error("{} is a link; move it by hand", .0.display())]
    Link(PathBuf),
    #[error("the copy of {} differs from the original", .0.display())]
    Mismatch(PathBuf),
    #[error("cancelled")]
    Cancelled,
    #[error("{}: {error}", path.display())]
    Io { path: PathBuf, error: io::Error },
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> MoveError + '_ {
    move |error| MoveError::Io {
        path: path.to_path_buf(),
        error,
    }
}

/// The folder a move into `parent` creates, after checking it can be used: not the current
/// folder or inside it, and new or empty.
pub fn target(folder: &DataFolder, parent: &Path) -> Result<PathBuf, MoveError> {
    if !parent.is_absolute() {
        return Err(MoveError::Relative(parent.to_path_buf()));
    }
    let target = parent.join(FOLDER_NAME);
    let root = folder.root();
    let same = |a: &Path, b: &Path| a.as_os_str().eq_ignore_ascii_case(b.as_os_str());
    if same(&target, root) {
        return Err(MoveError::Same(target));
    }
    // Compared by components, case-insensitively, as NTFS compares names.
    let lower = |p: &Path| p.to_string_lossy().to_lowercase();
    if Path::new(&lower(&target)).starts_with(lower(root)) {
        return Err(MoveError::Inside(target));
    }
    match fs::read_dir(&target) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err(MoveError::NotEmpty(target));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(io_error(&target)(e)),
    }
    Ok(target)
}

/// One file to copy, relative to the folder.
#[derive(Debug, Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub size: u64,
}

/// What the copy will take: every file but the lock and the database, which SQLite copies.
pub fn survey(root: &Path) -> Result<Vec<Entry>, MoveError> {
    let mut files = Vec::new();
    walk(root, Path::new(""), 0, &mut files)?;
    Ok(files)
}

fn walk(root: &Path, rel: &Path, depth: usize, files: &mut Vec<Entry>) -> Result<(), MoveError> {
    if depth > MAX_DEPTH {
        return Err(MoveError::TooLarge);
    }
    let dir = root.join(rel);
    for entry in fs::read_dir(&dir).map_err(io_error(&dir))? {
        let entry = entry.map_err(io_error(&dir))?;
        let name = entry.file_name();
        let path = rel.join(&name);
        if depth == 0 && NOT_COPIED.iter().any(|n| name.eq_ignore_ascii_case(n)) {
            continue;
        }
        // Not followed: a link could lead anywhere, and the move would delete its target.
        let kind = entry.file_type().map_err(io_error(&root.join(&path)))?;
        if kind.is_symlink() {
            return Err(MoveError::Link(root.join(&path)));
        }
        if kind.is_dir() {
            walk(root, &path, depth + 1, files)?;
        } else {
            let size = entry.metadata().map_err(io_error(&root.join(&path)))?.len();
            files.push(Entry { path, size });
            if files.len() > MAX_FILES {
                return Err(MoveError::TooLarge);
            }
        }
    }
    Ok(())
}

/// Copies `files` from `from` to `to` and checks every copy byte for byte against its
/// original. `progress` gets the bytes copied and checked so far, twice each file's size.
pub fn copy(
    from: &Path,
    to: &Path,
    files: &[Entry],
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<(), MoveError> {
    fs::create_dir_all(to).map_err(io_error(to))?;
    let mut done = 0u64;
    let mut buffer = vec![0u8; BUFFER];
    let mut other = vec![0u8; BUFFER];
    for file in files {
        let source = from.join(&file.path);
        let target = to.join(&file.path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(io_error(parent))?;
        }
        let mut input = fs::File::open(&source).map_err(io_error(&source))?;
        let mut output = fs::File::create_new(&target).map_err(io_error(&target))?;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(MoveError::Cancelled);
            }
            let n = input.read(&mut buffer).map_err(io_error(&source))?;
            if n == 0 {
                break;
            }
            output.write_all(&buffer[..n]).map_err(io_error(&target))?;
            done += n as u64;
            progress(done);
        }
        output.sync_all().map_err(io_error(&target))?;
        drop(output);

        let mut a = fs::File::open(&source).map_err(io_error(&source))?;
        let mut b = fs::File::open(&target).map_err(io_error(&target))?;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(MoveError::Cancelled);
            }
            let n = read_full(&mut a, &mut buffer).map_err(io_error(&source))?;
            let m = read_full(&mut b, &mut other).map_err(io_error(&target))?;
            if n != m || buffer[..n] != other[..m] {
                return Err(MoveError::Mismatch(file.path.clone()));
            }
            if n == 0 {
                break;
            }
            done += n as u64;
            progress(done);
        }
    }
    Ok(())
}

fn read_full(file: &mut fs::File, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match file.read(&mut buffer[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}

/// Removes a copy that did not finish. Only for a folder `target` returned, which was new
/// or empty, so nothing of the user's is in it.
pub fn abandon(target: &Path) {
    let _ = fs::remove_dir_all(target);
}

/// Points the app at `target` from the next start, and leaves a note there of where the old
/// folder is. A target in the default place removes the pointer instead.
pub fn switch(env: &Environment, old: &Path, target: &Path) -> Result<(), MoveError> {
    let note = target.join(MOVED_FROM);
    write_atomic(&note, old.as_os_str().to_string_lossy().as_bytes())?;
    let local = env
        .local_app_data
        .as_ref()
        .ok_or_else(|| MoveError::Relative(PathBuf::from("%LOCALAPPDATA%")))?;
    let pointer_dir = local.join(FOLDER_NAME);
    let pointer = pointer_dir.join(POINTER_FILE);
    let default = env.user_profile.as_ref().map(|p| p.join(FOLDER_NAME));
    let is_default = default
        .as_ref()
        .is_some_and(|d| d.as_os_str().eq_ignore_ascii_case(target.as_os_str()));
    if is_default {
        match fs::remove_file(&pointer) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_error(&pointer)(e)),
        }
        return Ok(());
    }
    fs::create_dir_all(&pointer_dir).map_err(io_error(&pointer_dir))?;
    write_atomic(&pointer, target.as_os_str().to_string_lossy().as_bytes())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), MoveError> {
    crate::atomic::write(path, bytes).map_err(io_error(path))
}

/// What deleting the old folder after a move left behind.
#[derive(Debug, PartialEq, Eq)]
pub struct Finished {
    pub old: PathBuf,
    /// Files in the old folder that have no copy here, kept.
    pub kept: usize,
}

/// After a move, deletes from the old folder each file that has a copy of the same size here,
/// and the old database and lock, then the folders left empty. Anything else stays. `None`
/// when this folder was not just moved here.
pub fn finish(folder: &DataFolder) -> Option<Finished> {
    let note = folder.root().join(MOVED_FROM);
    let text = fs::read_to_string(&note).ok()?;
    let old = PathBuf::from(text.trim());
    let root = folder.root();
    // Only a folder that still holds the app's database is the old data folder: anything
    // else the note names is left alone. The database goes last, so a deletion cut short
    // leaves at most empty folders behind.
    if !old.is_absolute()
        || old.as_os_str().eq_ignore_ascii_case(root.as_os_str())
        || !old.join("app.sqlite3").is_file()
    {
        let _ = fs::remove_file(&note);
        return None;
    }
    let mut kept = 0;
    if let Ok(files) = survey(&old) {
        for file in files {
            let copy = fs::metadata(root.join(&file.path)).map(|m| m.len());
            let rewritten = file.path.as_os_str().eq_ignore_ascii_case(REWRITTEN);
            if copy.is_ok_and(|len| len == file.size || rewritten) {
                let _ = fs::remove_file(old.join(&file.path));
            } else {
                kept += 1;
            }
        }
        for name in NOT_COPIED.iter().filter(|n| **n != "app.sqlite3") {
            let _ = fs::remove_file(old.join(name));
        }
        let _ = fs::remove_file(old.join("app.sqlite3"));
        remove_empty(&old, 0);
    } else if old.exists() {
        kept += 1;
    }
    let _ = fs::remove_file(&note);
    Some(Finished { old, kept })
}

fn remove_empty(dir: &Path, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|k| k.is_dir()) {
                remove_empty(&entry.path(), depth + 1);
            }
        }
    }
    // Fails, as it should, while anything is left in it.
    let _ = fs::remove_dir(dir);
}

#[cfg(test)]
mod tests;
