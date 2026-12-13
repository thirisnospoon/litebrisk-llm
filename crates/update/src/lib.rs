//! Installing and updating the app (docs/adr/0011-installer-and-updates.md).
//!
//! - [`latest`] reads the signed manifest of the latest release from GitHub and says whether
//!   it is newer than the running copy.
//! - [`download`] fetches its zip as a pinned download, and [`apply::install`] puts it in
//!   place, checked against the manifest file by file.
//! - The setup uses [`payload`] for the zip it carries and [`apply`] for the rest.

pub mod apply;
pub mod manifest;
pub mod payload;

use std::future::Future;
use std::path::{Path, PathBuf};

use net::{Cancel, Download, DownloadError, Fetch, FetchError, Net, Progress};

pub use apply::{ApplyError, Removed};
pub use manifest::{Manifest, ManifestError};

/// How the app is named to Windows.
pub const PRODUCT: platform::install::Product = platform::install::Product {
    name: "Litebrisk LLM",
    exe: apply::EXE,
    publisher: "Litebrisk",
    url: REPOSITORY,
};

/// The running version.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// The packages this build installs.
pub const PLATFORM: &str = "windows-x64";
const REPOSITORY: &str = "https://github.com/thirisnospoon/litebrisk-llm";
/// Every release, for people who update by hand.
pub const RELEASES_PAGE: &str = "https://github.com/thirisnospoon/litebrisk-llm/releases";
/// The manifest's name in every release.
pub const MANIFEST_NAME: &str = "litebrisk-llm-windows-x64.update.json";

/// The ed25519 public keys whose signature on a manifest lets an update install, as hex.
/// More than one allows a rotation: sign with a new key once every copy in use has it.
/// `cargo xtask update-key new <file>` makes a key and prints its line.
pub const PUBLIC_KEYS: &[&str] =
    &["6eff1d95512795228e4a31992f9dcc271a13225184fb3a3c9449bd9cbd8a611a"];

/// The keys a manifest may be signed with. Debug builds also take
/// `LITEBRISK_LLM_UPDATE_TEST_KEY`, for tests against a feed of their own.
pub fn trusted_keys() -> Vec<[u8; 32]> {
    let mut keys: Vec<[u8; 32]> = PUBLIC_KEYS
        .iter()
        .filter_map(|k| manifest::bytes32(k))
        .collect();
    if cfg!(debug_assertions)
        && let Some(key) = std::env::var("LITEBRISK_LLM_UPDATE_TEST_KEY")
            .ok()
            .and_then(|k| manifest::bytes32(&k))
    {
        keys.push(key);
    }
    keys
}

/// Where releases come from: GitHub, or in debug builds `LITEBRISK_LLM_UPDATE_FEED`, a
/// folder URL holding the manifest and the zip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feed {
    base: String,
}

impl Feed {
    pub fn github() -> Self {
        Self {
            base: format!("{REPOSITORY}/releases"),
        }
    }

    /// The feed this build asks: GitHub unless a debug build was pointed elsewhere.
    pub fn current() -> Self {
        Self::test_override().unwrap_or_else(Self::github)
    }

    /// The feed a debug build was pointed at, if any. Release builds never read it.
    pub fn test_override() -> Option<Self> {
        if !cfg!(debug_assertions) {
            return None;
        }
        std::env::var("LITEBRISK_LLM_UPDATE_FEED")
            .ok()
            .filter(|v| !v.is_empty())
            .map(|base| Self {
                base: base.trim_end_matches('/').to_owned(),
            })
    }

    fn is_github(&self) -> bool {
        *self == Self::github()
    }

    fn manifest_url(&self) -> String {
        if self.is_github() {
            format!("{}/latest/download/{MANIFEST_NAME}", self.base)
        } else {
            format!("{}/{MANIFEST_NAME}", self.base)
        }
    }

    /// Where the zip of `m` is. Its name was checked to be a plain file name.
    pub fn zip_url(&self, m: &Manifest) -> String {
        if self.is_github() {
            format!("{}/download/v{}/{}", self.base, m.version, m.zip_name)
        } else {
            format!("{}/{}", self.base, m.zip_name)
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("{0}")]
    Fetch(#[from] FetchError),
    #[error("{0}")]
    Download(#[from] DownloadError),
    #[error("{0}")]
    Manifest(#[from] ManifestError),
    #[error("the update is for {0}, not for this computer")]
    WrongPlatform(String),
    #[error("{0}")]
    Apply(#[from] ApplyError),
}

impl UpdateError {
    /// Whether the user should get the release page: the update could not be verified.
    pub fn unverified(&self) -> bool {
        matches!(
            self,
            UpdateError::Manifest(_)
                | UpdateError::WrongPlatform(_)
                | UpdateError::Apply(ApplyError::NotSigned(_))
                | UpdateError::Download(DownloadError::Damaged)
        )
    }
}

/// The latest release's manifest, verified, when it is newer than `current`; `None` when
/// this copy is up to date.
pub fn latest(
    net: &Net,
    feed: &Feed,
    current: &str,
    cancel: &Cancel,
) -> impl Future<Output = Result<Option<Manifest>, UpdateError>> + use<> {
    latest_with(net, feed, current, trusted_keys(), cancel)
}

fn latest_with(
    net: &Net,
    feed: &Feed,
    current: &str,
    keys: Vec<[u8; 32]>,
    cancel: &Cancel,
) -> impl Future<Output = Result<Option<Manifest>, UpdateError>> + use<> {
    let fetch = net.fetch(
        Fetch {
            url: feed.manifest_url(),
            max_bytes: manifest::MAX_BYTES,
            first_bytes: None,
        },
        cancel,
    );
    let current = current.to_owned();
    async move {
        let bytes = fetch.await?;
        let m = Manifest::verify(&bytes, &keys)?;
        if m.platform != PLATFORM {
            return Err(UpdateError::WrongPlatform(m.platform));
        }
        Ok(is_newer(&m.version, &current).then_some(m))
    }
}

/// Downloads the zip of `m` to `part`, pinned to the manifest's size and SHA-256. A stopped
/// download resumes from `part`.
pub fn download<P>(
    net: &Net,
    feed: &Feed,
    m: &Manifest,
    part: PathBuf,
    progress: P,
    cancel: &Cancel,
) -> impl Future<Output = Result<(), UpdateError>> + use<P>
where
    P: Fn(Progress) + Send + Sync + 'static,
{
    let work = net.download(
        Download {
            url: feed.zip_url(m),
            size: m.zip_size,
            sha256: m.zip_sha256,
            part,
        },
        progress,
        cancel,
    );
    async move { work.await.map_err(UpdateError::from) }
}

/// The folder this copy can update in place: its own, when it is a portable copy or the
/// registered install. A build from source has neither.
pub fn updatable_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    (dir.join("portable").is_file() || platform::install::is_installed_exe(&PRODUCT))
        .then(|| dir.to_path_buf())
}

/// After an update of the registered install, Apps & features shows the new version.
pub fn registered(dir: &Path, version: &str) {
    if platform::install::installed(&PRODUCT)
        .is_some_and(|i| platform::install::same_dir(&i.dir, dir))
    {
        let _ = platform::install::set_version(&PRODUCT, version);
    }
}

/// The numeric parts of a version and its pre-release identifiers; build metadata dropped.
fn parts(v: &str) -> (Vec<u64>, Option<Vec<&str>>) {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let v = v.split_once('+').map_or(v, |(v, _)| v);
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, Some(p.split('.').collect())),
        None => (v, None),
    };
    (
        core.split('.')
            .map(|p| p.trim().parse().unwrap_or(0))
            .collect(),
        pre,
    )
}

/// SemVer's order of pre-release identifiers.
fn pre_cmp(a: &[&str], b: &[&str]) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    for (x, y) in a.iter().zip(b) {
        let o = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => x.cmp(y),
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    a.len().cmp(&b.len())
}

/// Whether `candidate` comes after `current` in SemVer's order.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    use std::cmp::Ordering;
    let (mut a, a_pre) = parts(candidate);
    let (mut b, b_pre) = parts(current);
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    match a.cmp(&b) {
        Ordering::Equal => match (a_pre, b_pre) {
            (None, Some(_)) => true,
            (Some(a), Some(b)) => pre_cmp(&a, &b) == Ordering::Greater,
            _ => false,
        },
        o => o == Ordering::Greater,
    }
}

#[cfg(test)]
pub(crate) mod test_dir {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fresh directory under the system temp folder, removed when dropped.
    pub(crate) struct TestDir(PathBuf);

    impl TestDir {
        pub(crate) fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join("litebrisk-update-tests")
                .join(format!("{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        pub(crate) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests;
