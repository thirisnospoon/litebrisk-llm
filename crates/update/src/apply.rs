//! Putting a release's files in place: unpacking the zip into a staging folder next to the
//! install, checking it, and swapping its files in. Removing them again for the
//! uninstaller.
//!
//! A running executable cannot be overwritten on Windows, but it can be renamed: every
//! replaced file is renamed to `<name>` + [`OLD_SUFFIX`] and the new one takes its place.
//! The next start deletes the old ones ([`clean_old`]).

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::manifest::{FileEntry, Manifest, safe_path};

/// What replaced files are renamed to until the next start.
pub const OLD_SUFFIX: &str = ".litebrisk-llm-old";
/// The list of files an install put in its folder, which the uninstaller removes.
pub const RECORD: &str = ".litebrisk-llm-files";
/// Held while files are swapped, so two copies never install at once.
const LOCK: &str = ".litebrisk-llm-update.lock";
/// Per-process staging folders start with this.
const STAGING: &str = ".litebrisk-llm-staging-";
/// The marker of a portable copy (ADR 0005): an installed copy never gets one.
const PORTABLE: &str = "portable";
/// The executable every package has.
pub const EXE: &str = "litebrisk-llm.exe";
/// Room for the app, its texts and growth; the release is about 12 MB.
const MAX_UNPACKED: u64 = 512 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ApplyError {
    #[error("another copy of the app is installing an update")]
    Busy,
    #[error("the package cannot be read: {0}")]
    Unreadable(String),
    #[error("the package is not what was signed: {0}")]
    NotSigned(String),
    #[error("the package has no {EXE}")]
    NoProgram,
    #[error("cannot write to {path}: {error}")]
    Disk { path: PathBuf, error: io::Error },
}

fn disk(path: &Path) -> impl FnOnce(io::Error) -> ApplyError + '_ {
    move |error| ApplyError::Disk {
        path: path.to_path_buf(),
        error,
    }
}

/// Installs the zip into `dir` and returns how many files were replaced or added. With a
/// verified `manifest`, only when the zip holds exactly its files; without one (the setup,
/// whose zip is part of itself) the zip is still unpacked within limits.
pub fn install(zip: &Path, dir: &Path, manifest: Option<&Manifest>) -> Result<usize, ApplyError> {
    fs::create_dir_all(dir).map_err(disk(dir))?;
    let _lock = Lock::take(dir)?;
    let staging = Staging::new(dir)?;
    let unpacked = unpack(zip, &staging.0)?;
    if let Some(m) = manifest {
        check_against(&unpacked, &m.files)?;
    }
    let root = package_root(&staging.0, &unpacked)?;
    let mut files: Vec<PathBuf> = unpacked
        .iter()
        .filter_map(|f| {
            Path::new(&f.path)
                .strip_prefix(&root)
                .ok()
                .map(Path::to_path_buf)
        })
        .collect();
    // An installed copy stays installed: the zip's portable marker is not copied in.
    if !dir.join(PORTABLE).exists() {
        files.retain(|f| f != Path::new(PORTABLE));
    }
    let previous = recorded(dir);
    let count = swap(&staging.0.join(&root), &files, dir)?;
    record(dir, &files, &previous);
    Ok(count)
}

struct Lock(#[expect(dead_code, reason = "held for its lock until dropped")] File);

impl Lock {
    fn take(dir: &Path) -> Result<Self, ApplyError> {
        let path = dir.join(LOCK);
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(disk(&path))?;
        match file.try_lock() {
            Ok(()) => Ok(Self(file)),
            Err(fs::TryLockError::WouldBlock) => Err(ApplyError::Busy),
            Err(fs::TryLockError::Error(error)) => Err(ApplyError::Disk { path, error }),
        }
    }
}

/// A folder of this process only next to the install, so renames stay on one volume.
struct Staging(PathBuf);

impl Staging {
    fn new(dir: &Path) -> Result<Self, ApplyError> {
        let mut random = [0u8; 6];
        platform::secret::random(&mut random).map_err(disk(dir))?;
        let path = dir.join(format!(
            "{STAGING}{}-{}",
            std::process::id(),
            crate::manifest::hex(&random)
        ));
        // create_dir, not create_dir_all: the folder must be a new one.
        fs::create_dir(&path).map_err(disk(&path))?;
        Ok(Self(path))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Unpacks every file of `zip` into `dest` within the limits, returning what it wrote.
fn unpack(zip: &Path, dest: &Path) -> Result<Vec<FileEntry>, ApplyError> {
    let file = File::open(zip).map_err(disk(zip))?;
    let mut archive = zip::ZipArchive::new(io::BufReader::new(file))
        .map_err(|e| ApplyError::Unreadable(e.to_string()))?;
    if archive.len() > crate::manifest::MAX_FILES * 2 {
        return Err(ApplyError::Unreadable("it has too many entries".into()));
    }
    let mut written = Vec::new();
    let mut total = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| ApplyError::Unreadable(e.to_string()))?;
        if entry.is_dir() {
            continue;
        }
        let name = std::str::from_utf8(entry.name_raw())
            .ok()
            .filter(|n| safe_path(n))
            .ok_or_else(|| ApplyError::Unreadable("an entry has an unsafe name".into()))?
            .to_owned();
        if entry.is_symlink() || !entry.is_file() {
            return Err(ApplyError::Unreadable(
                "an entry is not a plain file".into(),
            ));
        }
        if written
            .iter()
            .any(|f: &FileEntry| f.path.eq_ignore_ascii_case(&name))
        {
            return Err(ApplyError::Unreadable("a file appears twice".into()));
        }
        let target = dest.join(&name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(disk(parent))?;
        }
        let mut out = File::create(&target).map_err(disk(&target))?;
        let mut hasher = Sha256::new();
        let mut size = 0u64;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| ApplyError::Unreadable(e.to_string()))?;
            if n == 0 {
                break;
            }
            size += n as u64;
            total += n as u64;
            if total > MAX_UNPACKED {
                return Err(ApplyError::Unreadable("it unpacks to too much".into()));
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(disk(&target))?;
        }
        out.sync_all().map_err(disk(&target))?;
        written.push(FileEntry {
            path: name,
            size,
            sha256: hasher.finalize().into(),
        });
    }
    Ok(written)
}

/// The unpacked files must be exactly the signed ones, byte for byte.
fn check_against(unpacked: &[FileEntry], signed: &[FileEntry]) -> Result<(), ApplyError> {
    if unpacked.len() != signed.len() {
        return Err(ApplyError::NotSigned(format!(
            "it has {} files, the manifest {}",
            unpacked.len(),
            signed.len()
        )));
    }
    for want in signed {
        let got = unpacked.iter().find(|f| f.path == want.path);
        if got != Some(want) {
            return Err(ApplyError::NotSigned(format!("{} differs", want.path)));
        }
    }
    Ok(())
}

/// The folder in the zip that holds the program: the zip's root or its one top folder.
fn package_root(staging: &Path, files: &[FileEntry]) -> Result<PathBuf, ApplyError> {
    if files.iter().any(|f| f.path == EXE) {
        return Ok(PathBuf::new());
    }
    let tops: BTreeSet<&str> = files
        .iter()
        .filter_map(|f| f.path.split('/').next())
        .collect();
    match tops.into_iter().collect::<Vec<_>>().as_slice() {
        [top] if staging.join(top).join(EXE).is_file() => Ok(PathBuf::from(top)),
        _ => Err(ApplyError::NoProgram),
    }
}

fn old_name(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(OLD_SUFFIX);
    PathBuf::from(name)
}

/// Moves `path` aside to its old name, or a numbered one when an older copy cannot be
/// removed because a process still runs from it.
fn retire(path: &Path) -> io::Result<PathBuf> {
    let mut old = old_name(path);
    let mut n = 1;
    while old.exists() && fs::remove_file(&old).is_err() {
        let mut name = path.as_os_str().to_os_string();
        name.push(format!(".{n}{OLD_SUFFIX}"));
        old = PathBuf::from(name);
        n += 1;
        if n > 100 {
            return Err(io::Error::other("too many old copies"));
        }
    }
    fs::rename(path, &old)?;
    Ok(old)
}

/// Moves `files` (relative to `from`) into `dir`. On a failure the files already moved are
/// put back, so the install is either the old one or the new one.
fn swap(from: &Path, files: &[PathBuf], dir: &Path) -> Result<usize, ApplyError> {
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    for rel in files {
        let target = dir.join(rel);
        let step = (|| -> io::Result<Option<PathBuf>> {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let old = if target.exists() {
                Some(retire(&target)?)
            } else {
                None
            };
            if let Err(e) = fs::rename(from.join(rel), &target) {
                if let Some(old) = &old {
                    let _ = fs::rename(old, &target);
                }
                return Err(e);
            }
            Ok(old)
        })();
        match step {
            Ok(old) => done.push((target, old)),
            Err(error) => {
                for (target, old) in done.iter().rev() {
                    let _ = fs::remove_file(target);
                    if let Some(old) = old {
                        let _ = fs::rename(old, target);
                    }
                }
                return Err(ApplyError::Disk {
                    path: target,
                    error,
                });
            }
        }
    }
    Ok(done.len())
}

/// Records `files` for the uninstaller, and removes the files of the `previous` package
/// that this one no longer has, such as the license texts of an earlier license. A file
/// that cannot be removed stays recorded, so the uninstaller still takes it.
fn record(dir: &Path, files: &[PathBuf], previous: &BTreeSet<String>) {
    let mut names: BTreeSet<String> = files
        .iter()
        .map(|f| f.to_string_lossy().replace('\\', "/"))
        .collect();
    let gone: Vec<String> = previous.difference(&names).cloned().collect();
    for name in gone {
        let path = dir.join(&name);
        if path.is_file() && fs::remove_file(&path).is_err() {
            names.insert(name);
        }
    }
    let text: String = names.into_iter().map(|n| n + "\n").collect();
    let _ = fs::write(dir.join(RECORD), text);
}

/// The files the record lists, each a safe relative path.
fn recorded(dir: &Path) -> BTreeSet<String> {
    let text = fs::read_to_string(dir.join(RECORD)).unwrap_or_default();
    text.lines()
        .map(str::trim)
        .filter(|l| safe_path(l))
        .take(1000)
        .map(str::to_owned)
        .collect()
}

/// Removes old copies left by an update and staging folders of one that stopped half way,
/// unless another copy is installing right now. Only the top of `dir` is looked at: a
/// portable copy keeps its data folder there, which may hold many large files.
pub fn clean_old(dir: &Path) {
    let Ok(_lock) = Lock::take(dir) else {
        return;
    };
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if name.starts_with(STAGING) && path.is_dir() {
            let _ = fs::remove_dir_all(&path);
        } else if name.ends_with(OLD_SUFFIX) && path.is_file() {
            let _ = fs::remove_file(&path);
        }
    }
}

/// What [`uninstall`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Removed {
    /// Files that were in use and go at the next restart.
    pub at_restart: usize,
    /// Files in use that Windows would not schedule for removal.
    pub left: usize,
    /// Things in the folder the install did not put there, which stay.
    pub kept: usize,
}

/// Removes what the install put in `dir` (its record, old copies, the uninstaller) and the
/// folder itself when nothing else is in it. Anything else stays.
pub fn uninstall(dir: &Path) -> Removed {
    let mut ours = recorded(dir);
    ours.extend(
        ["uninstall.exe", EXE, RECORD, LOCK]
            .iter()
            .map(|s| (*s).to_owned()),
    );
    let mut removed = Removed::default();
    let mut remove = |path: &Path| {
        let gone = if path.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        };
        if gone.is_err() && path.exists() {
            if platform::install::delete_on_reboot(path) {
                removed.at_restart += 1;
            } else {
                removed.left += 1;
            }
        }
    };
    for rel in &ours {
        let path = dir.join(rel);
        if path.is_file() {
            remove(&path);
        }
    }
    let mut kept = 0;
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if name.ends_with(OLD_SUFFIX) || (name.starts_with(STAGING) && path.is_dir()) {
            remove(&path);
        } else {
            kept += 1;
        }
    }
    // Empty folders the package made.
    for rel in &ours {
        let mut parent = Path::new(rel).parent();
        while let Some(p) = parent.filter(|p| !p.as_os_str().is_empty()) {
            let _ = fs::remove_dir(dir.join(p));
            parent = p.parent();
        }
    }
    removed.kept = fs::read_dir(dir)
        .map_or(0, |d| d.flatten().count())
        .min(kept);
    if removed.kept == 0 && fs::remove_dir(dir).is_err() && dir.exists() {
        platform::install::delete_on_reboot(dir);
    }
    removed
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    pub(crate) fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
        let file = File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in files {
            zip.start_file(*name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    fn entries(files: &[(&str, &[u8])]) -> Vec<FileEntry> {
        files
            .iter()
            .map(|(p, b)| FileEntry {
                path: (*p).into(),
                size: b.len() as u64,
                sha256: Sha256::digest(b).into(),
            })
            .collect()
    }

    const PACKAGE: &[(&str, &[u8])] = &[
        (
            "litebrisk-llm-1.0.0-windows-x64/litebrisk-llm.exe",
            b"new exe",
        ),
        ("litebrisk-llm-1.0.0-windows-x64/README.md", b"new readme"),
        ("litebrisk-llm-1.0.0-windows-x64/portable", b""),
    ];

    #[test]
    fn an_install_replaces_adds_and_keeps_the_rest() {
        let t = TestDir::new();
        let (zip, dir) = (t.path().join("p.zip"), t.path().join("app"));
        make_zip(&zip, PACKAGE);
        fs::create_dir_all(dir.join("Litebrisk LLM")).unwrap();
        fs::write(dir.join(EXE), b"old exe").unwrap();
        fs::write(dir.join("mine.txt"), b"user").unwrap();
        fs::write(dir.join("Litebrisk LLM").join("app.sqlite3"), b"data").unwrap();
        let mut signed = Manifest {
            version: "1.0.0".into(),
            platform: "windows-x64".into(),
            notes: String::new(),
            zip_name: "p.zip".into(),
            zip_size: 1,
            zip_sha256: [0; 32],
            files: entries(PACKAGE),
        };
        assert_eq!(
            install(&zip, &dir, Some(&signed)).unwrap(),
            2,
            "no portable marker"
        );
        assert_eq!(fs::read(dir.join(EXE)).unwrap(), b"new exe");
        assert_eq!(fs::read(old_name(&dir.join(EXE))).unwrap(), b"old exe");
        assert!(!dir.join("portable").exists());
        assert_eq!(fs::read(dir.join("mine.txt")).unwrap(), b"user");
        assert!(dir.join("Litebrisk LLM").join("app.sqlite3").is_file());

        clean_old(&dir);
        assert!(!old_name(&dir.join(EXE)).exists());
        assert!(
            fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .all(|e| !e.file_name().to_string_lossy().starts_with(STAGING))
        );

        // A file that differs from the signed one stops it before anything moves.
        signed.files[1].sha256 = [0; 32];
        fs::write(dir.join(EXE), b"current").unwrap();
        assert!(matches!(
            install(&zip, &dir, Some(&signed)),
            Err(ApplyError::NotSigned(_))
        ));
        assert_eq!(fs::read(dir.join(EXE)).unwrap(), b"current");
    }

    #[test]
    fn files_the_new_package_no_longer_has_are_removed() {
        let t = TestDir::new();
        let (zip, dir) = (t.path().join("p.zip"), t.path().join("app"));
        let old: &[(&str, &[u8])] = &[
            (
                "litebrisk-llm-0.2.0-windows-x64/litebrisk-llm.exe",
                b"old exe",
            ),
            ("litebrisk-llm-0.2.0-windows-x64/LICENSE-MIT", b"mit"),
        ];
        make_zip(&zip, old);
        install(&zip, &dir, None).unwrap();
        fs::write(dir.join("LICENSE-APACHE.mine"), b"user").unwrap();
        let new: &[(&str, &[u8])] = &[
            (
                "litebrisk-llm-0.3.0-windows-x64/litebrisk-llm.exe",
                b"new exe",
            ),
            ("litebrisk-llm-0.3.0-windows-x64/LICENSE", b"gpl"),
        ];
        make_zip(&zip, new);
        install(&zip, &dir, None).unwrap();
        assert!(!dir.join("LICENSE-MIT").exists());
        assert_eq!(fs::read(dir.join("LICENSE")).unwrap(), b"gpl");
        assert!(
            dir.join("LICENSE-APACHE.mine").exists(),
            "not the package's: kept"
        );
        assert_eq!(
            recorded(&dir),
            ["LICENSE".to_owned(), EXE.to_owned()].into_iter().collect()
        );
    }

    #[test]
    fn a_portable_copy_keeps_its_marker() {
        let t = TestDir::new();
        let (zip, dir) = (t.path().join("p.zip"), t.path().join("app"));
        make_zip(&zip, PACKAGE);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("portable"), b"").unwrap();
        assert_eq!(install(&zip, &dir, None).unwrap(), 3);
        assert!(dir.join("portable").is_file());
    }

    #[test]
    fn hostile_zips_are_refused() {
        let t = TestDir::new();
        let dir = t.path().join("app");
        for (name, files) in [
            ("slip.zip", &[("../evil.exe", &b"x"[..])][..]),
            ("abs.zip", &[("C:/evil.exe", &b"x"[..])][..]),
            ("noexe.zip", &[("top/readme.md", &b"x"[..])][..]),
        ] {
            let zip = t.path().join(name);
            make_zip(&zip, files);
            assert!(install(&zip, &dir, None).is_err(), "{name}");
        }
        assert!(!t.path().join("evil.exe").exists());
        fs::write(t.path().join("junk.zip"), b"not a zip").unwrap();
        assert!(matches!(
            install(&t.path().join("junk.zip"), &dir, None),
            Err(ApplyError::Unreadable(_))
        ));
    }

    #[test]
    fn a_failed_swap_puts_everything_back() {
        let t = TestDir::new();
        let (from, dir) = (t.path().join("new"), t.path().join("app"));
        fs::create_dir_all(&from).unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::write(from.join("a.txt"), b"new a").unwrap();
        fs::write(dir.join("a.txt"), b"old a").unwrap();
        // b.txt is listed but missing from the package: the second step fails.
        let files = [PathBuf::from("a.txt"), PathBuf::from("b.txt")];
        assert!(swap(&from, &files, &dir).is_err());
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"old a");
        assert!(!old_name(&dir.join("a.txt")).exists());
    }

    #[test]
    fn two_installs_never_run_at_once() {
        let t = TestDir::new();
        let _held = Lock::take(t.path()).unwrap();
        assert!(matches!(Lock::take(t.path()), Err(ApplyError::Busy)));
    }

    #[test]
    fn uninstall_removes_only_what_was_installed() {
        let t = TestDir::new();
        let (zip, dir) = (t.path().join("p.zip"), t.path().join("app"));
        make_zip(&zip, PACKAGE);
        install(&zip, &dir, None).unwrap();
        fs::write(dir.join("uninstall.exe"), b"u").unwrap();
        fs::write(old_name(&dir.join("README.md")), b"old").unwrap();
        fs::write(dir.join("notes.txt"), b"user").unwrap();
        let removed = uninstall(&dir);
        assert_eq!(
            removed,
            Removed {
                at_restart: 0,
                left: 0,
                kept: 1
            }
        );
        assert!(dir.join("notes.txt").is_file());
        assert!(!dir.join(EXE).exists() && !dir.join("README.md").exists());

        fs::remove_file(dir.join("notes.txt")).unwrap();
        install(&zip, &dir, None).unwrap();
        assert_eq!(uninstall(&dir), Removed::default());
        assert!(!dir.exists(), "an empty folder goes too");
    }
}
