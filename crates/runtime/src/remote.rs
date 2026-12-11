//! What a model file needs before it is downloaded (ADR 0010). The planner reads only the
//! header and the tensor list, so the start of the file, in a sparse file of its full
//! length, gives the same numbers as the whole file.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use crate::planner::{Plan, PlanError, Target, plan};

/// The cache folder's cap (ADR 0005), all of it for headers, which are all it holds.
const CACHE_CAP: u64 = 50 * 1024 * 1024;

/// Plans `head`, the start of a model file of `size` bytes, as [`plan`] plans a whole one.
/// The sparse copy goes in `scratch` and is deleted after, whatever happens. Blocks for
/// seconds; call it off the UI thread.
pub fn plan_header(
    runtime: &Path,
    scratch: &Path,
    head: &[u8],
    size: u64,
    target: Target,
) -> Result<Plan, PlanError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    fs::create_dir_all(scratch).map_err(PlanError::Scratch)?;
    let file = scratch.join(format!(
        "plan-{}-{}.gguf",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    platform::disk::create_sparse(&file, head, size).map_err(PlanError::Scratch)?;
    let planned = plan(runtime, &file, target);
    let _ = fs::remove_file(&file);
    planned
}

/// Headers of files on Hugging Face, by the file's SHA-256, so looking at the same file
/// again needs no network. The oldest go first once the cache passes its cap.
#[derive(Debug, Clone)]
pub struct HeaderCache {
    dir: PathBuf,
}

impl HeaderCache {
    pub fn new(cache: &Path) -> Self {
        Self {
            dir: cache.join("headers"),
        }
    }

    fn file(&self, sha256: &[u8; 32]) -> PathBuf {
        let hex: String = sha256.iter().map(|b| format!("{b:02x}")).collect();
        self.dir.join(format!("{hex}.head"))
    }

    /// The header kept for the file, if any. Kept bytes are read again by the bounded
    /// reader like fetched ones, so a damaged entry is only a wrong guess, never trusted.
    pub fn get(&self, sha256: &[u8; 32]) -> Option<Vec<u8>> {
        let path = self.file(sha256);
        let bytes = fs::read(&path).ok()?;
        // Used now: the last to go.
        if let Ok(file) = fs::File::options().write(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(bytes)
    }

    /// Keeps `head` for the file, then trims the cache to its cap. A failure only means the
    /// header is fetched again next time.
    pub fn put(&self, sha256: &[u8; 32], head: &[u8]) -> io::Result<()> {
        if head.len() as u64 > CACHE_CAP / 2 {
            return Ok(());
        }
        fs::create_dir_all(&self.dir)?;
        let path = self.file(sha256);
        let temp = path.with_extension("tmp");
        fs::write(&temp, head)?;
        fs::rename(&temp, &path)?;
        self.trim(CACHE_CAP)
    }

    fn trim(&self, cap: u64) -> io::Result<()> {
        let mut entries: Vec<(SystemTime, u64, PathBuf)> = fs::read_dir(&self.dir)?
            .filter_map(Result::ok)
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                meta.is_file().then(|| {
                    (
                        meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                        meta.len(),
                        e.path(),
                    )
                })
            })
            .collect();
        let mut total: u64 = entries.iter().map(|e| e.1).sum();
        entries.sort();
        for (_, len, path) in entries {
            if total <= cap {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total -= len;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unpack::tests::Dir;

    #[test]
    fn headers_are_kept_and_the_oldest_go_past_the_cap() {
        let dir = Dir::new("headers");
        let cache = HeaderCache::new(&dir.0);
        let (a, b, c) = ([1u8; 32], [2u8; 32], [3u8; 32]);
        assert_eq!(cache.get(&a), None);
        cache.put(&a, b"GGUF a").unwrap();
        assert_eq!(cache.get(&a).as_deref(), Some(&b"GGUF a"[..]));
        let past = SystemTime::now() - std::time::Duration::from_secs(60);
        fs::File::options()
            .write(true)
            .open(cache.file(&a))
            .unwrap()
            .set_modified(past)
            .unwrap();
        cache.put(&b, b"GGUF bb").unwrap();
        cache.put(&c, b"GGUF ccc").unwrap();
        // Room for the two newest only.
        cache.trim(16).unwrap();
        assert_eq!(cache.get(&a), None);
        assert!(cache.get(&b).is_some() && cache.get(&c).is_some());
    }
}
