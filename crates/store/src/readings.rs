//! Saved readings: the runtime's cache of a long chat, kept as files (ADR 0019).

use std::fs;
use std::io;
use std::path::Path;
use std::time::SystemTime;

/// What the folder may hold; the oldest files go first.
pub const READINGS_CAP: u64 = 2 << 30;

/// The file a chat's reading on a model is saved as.
pub fn reading_file(chat_id: i64, model_id: i64) -> String {
    format!("c{chat_id}-m{model_id}.bin")
}

/// The chat and model a file of [`reading_file`] is for; `None` for any other name.
pub fn reading_of(file_name: &str) -> Option<(i64, i64)> {
    let rest = file_name.strip_prefix('c')?.strip_suffix(".bin")?;
    let (chat, model) = rest.split_once("-m")?;
    let number = |s: &str| -> Option<i64> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse().ok()
    };
    Some((number(chat)?, number(model)?))
}

#[derive(Debug)]
struct Reading {
    path: std::path::PathBuf,
    chat: i64,
    model: i64,
    size: u64,
    modified: SystemTime,
}

/// The app's files in `dir`; others are not the app's and are never touched.
fn readings(dir: &Path) -> io::Result<Vec<Reading>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some((chat, model)) = name.to_str().and_then(reading_of) else {
            continue;
        };
        let meta = entry.metadata()?;
        if !meta.is_file() {
            continue;
        }
        found.push(Reading {
            path: entry.path(),
            chat,
            model,
            size: meta.len(),
            modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        });
    }
    Ok(found)
}

/// How much the saved readings take.
pub fn readings_size(dir: &Path) -> io::Result<u64> {
    Ok(readings(dir)?.iter().map(|r| r.size).sum())
}

/// Deletes the readings `unwanted` says yes to: `(chat id, model id)`. Returns how many.
/// One that cannot be deleted, such as a file the runtime is writing, does not stop the
/// others; the first such error is returned after them.
pub fn remove_readings(dir: &Path, unwanted: impl Fn(i64, i64) -> bool) -> io::Result<usize> {
    let mut removed = 0;
    let mut failed = None;
    for reading in readings(dir)? {
        if unwanted(reading.chat, reading.model) {
            match remove(&reading.path) {
                Ok(()) => removed += 1,
                Err(e) => {
                    failed.get_or_insert(e);
                }
            }
        }
    }
    failed.map_or(Ok(removed), Err)
}

/// Whether a reading at `path` was written after `since` (seconds since 1970): ids are
/// reused, so a file older than its chat or model belongs to one deleted before.
pub fn reading_is_current(path: &Path, since: i64) -> bool {
    let Ok(modified) = fs::metadata(path).and_then(|m| m.modified()) else {
        return false;
    };
    let secs = modified
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    secs > since
}

/// Deletes the oldest readings until the rest take at most `cap`.
pub fn trim_readings(dir: &Path, cap: u64) -> io::Result<()> {
    let mut all = readings(dir)?;
    all.sort_by_key(|r| std::cmp::Reverse(r.modified));
    let mut total = 0u64;
    for reading in all {
        total = total.saturating_add(reading.size);
        if total > cap {
            remove(&reading.path)?;
        }
    }
    Ok(())
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;
    use std::time::Duration;

    #[test]
    fn file_names_carry_only_the_ids() {
        assert_eq!(reading_file(14, 2), "c14-m2.bin");
        assert_eq!(reading_of("c14-m2.bin"), Some((14, 2)));
        for other in [
            "c14-m2.bin.tmp",
            "c-m2.bin",
            "c14-m.bin",
            "c1a-m2.bin",
            "x14-m2.bin",
            "c14-m-2.bin",
            "c+1-m2.bin",
            "c99999999999999999999-m1.bin",
        ] {
            assert_eq!(reading_of(other), None, "{other}");
        }
    }

    fn write(dir: &Path, name: &str, size: usize, age_secs: u64) {
        let path = dir.join(name);
        fs::write(&path, vec![0u8; size]).unwrap();
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age_secs))
            .unwrap();
    }

    #[test]
    fn the_oldest_go_first_and_other_files_stay() {
        let dir = TestDir::new();
        write(dir.path(), "c1-m1.bin", 100, 30);
        write(dir.path(), "c2-m1.bin", 100, 20);
        write(dir.path(), "c3-m1.bin", 100, 10);
        write(dir.path(), "notes.txt", 1000, 40);
        assert_eq!(readings_size(dir.path()).unwrap(), 300);
        trim_readings(dir.path(), 250).unwrap();
        assert!(!dir.path().join("c1-m1.bin").exists());
        assert!(dir.path().join("c2-m1.bin").exists());
        assert!(dir.path().join("notes.txt").exists());
        trim_readings(dir.path(), 50).unwrap();
        assert_eq!(readings_size(dir.path()).unwrap(), 0);
    }

    #[test]
    fn readings_go_with_their_chat_or_model() {
        let dir = TestDir::new();
        for name in ["c1-m1.bin", "c1-m2.bin", "c2-m1.bin", "c2-m2.bin"] {
            write(dir.path(), name, 10, 0);
        }
        assert_eq!(remove_readings(dir.path(), |chat, _| chat == 1).unwrap(), 2);
        assert_eq!(
            remove_readings(dir.path(), |_, model| model == 2).unwrap(),
            1
        );
        assert!(dir.path().join("c2-m1.bin").exists());
        let missing = dir.path().join("none");
        assert_eq!(remove_readings(&missing, |_, _| true).unwrap(), 0);
        assert_eq!(readings_size(&missing).unwrap(), 0);
    }

    #[test]
    fn a_reading_older_than_its_chat_is_not_current() {
        let dir = TestDir::new();
        write(dir.path(), "c1-m1.bin", 10, 120);
        let path = dir.path().join("c1-m1.bin");
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        assert!(reading_is_current(&path, now - 600));
        assert!(!reading_is_current(&path, now - 60));
        assert!(!reading_is_current(&dir.path().join("none.bin"), 0));
    }
}
