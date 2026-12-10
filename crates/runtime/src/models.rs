//! Models the app offers to download, pinned like the runtime (ADR 0008).

use std::future::Future;
use std::io;
use std::path::PathBuf;

use domain::fit::{Device, DeviceUsage, Estimate, Placement, Usage};
use net::{Cancel, Download, DownloadError, Net, Progress};

use crate::Layout;
use crate::package::hex;

/// A model file the app can download: the file at one commit of a Hugging Face repository,
/// with the size and SHA-256 Hugging Face lists for it, carried by the app.
#[derive(Debug)]
pub struct Pick {
    pub name: &'static str,
    /// What it is good for, in a few plain words.
    pub about: &'static str,
    pub license: &'static str,
    pub author: &'static str,
    pub repo: &'static str,
    pub revision: &'static str,
    pub file: &'static str,
    pub size: u64,
    pub sha256: [u8; 32],
    /// What llama.cpp's planner says the file needs on the processor runtime at
    /// [`PICK_CONTEXT`] tokens, in MiB: weights, context, compute. Measured with
    /// `llama-fit-params` from the pinned runtime on the file's header in a sparse file of
    /// its full size, which is all the planner reads.
    usage_mib: [u64; 3],
}

/// The context the picks' estimates are for: the one a chat starts with.
pub const PICK_CONTEXT: u32 = 4096;

/// Three sizes of one family, so the choice is about speed against quality and nothing else.
pub static PICKS: [Pick; 3] = [
    Pick {
        name: "Qwen3 1.7B",
        about: "Fastest. Good for short questions and quick drafts.",
        license: "Apache-2.0",
        author: "Qwen",
        repo: "Qwen3-1.7B-GGUF",
        revision: "90862c4b9d2787eaed51d12237eafdfe7c5f6077",
        file: "Qwen3-1.7B-Q8_0.gguf",
        size: 1_834_426_016,
        sha256: hex("061b54daade076b5d3362dac252678d17da8c68f07560be70818cace6590cb1a"),
        usage_mib: [1743, 448, 324],
    },
    Pick {
        name: "Qwen3 4B",
        about: "Balanced. Writing, summaries and everyday questions.",
        license: "Apache-2.0",
        author: "Qwen",
        repo: "Qwen3-4B-GGUF",
        revision: "bc640142c66e1fdd12af0bd68f40445458f3869b",
        file: "Qwen3-4B-Q4_K_M.gguf",
        size: 2_497_280_256,
        sha256: hex("7485fe6f11af29433bc51cab58009521f205840f5b4ae3a32fa7f92e8534fdf5"),
        usage_mib: [692 + 1683, 576, 325],
    },
    Pick {
        name: "Qwen3 8B",
        about: "Best answers of the three, and the slowest.",
        license: "Apache-2.0",
        author: "Qwen",
        repo: "Qwen3-8B-GGUF",
        revision: "7c41481f57cb95916b40956ab2f0b139b296d974",
        file: "Qwen3-8B-Q4_K_M.gguf",
        size: 5_027_783_488,
        sha256: hex("d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785"),
        usage_mib: [1589 + 3199, 576, 340],
    },
];

const MIB: u64 = 1024 * 1024;

impl Pick {
    pub fn url(&self) -> String {
        format!(
            "https://huggingface.co/{}/{}/resolve/{}/{}",
            self.author, self.repo, self.revision, self.file
        )
    }

    /// The planner's estimate for this file, made before it is downloaded.
    pub fn estimate(&self) -> Estimate {
        let [weights, context, compute] = self.usage_mib.map(|m| m * MIB);
        Estimate {
            context: PICK_CONTEXT,
            placement: Placement::Whole,
            devices: vec![DeviceUsage {
                device: Device::Host,
                usage: Usage {
                    weights,
                    context,
                    compute,
                },
            }],
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ModelDownloadError {
    #[error(
        "not enough free space: the model needs {needed} MB and the drive has {free} MB free",
        needed = .needed / 1_000_000,
        free = .free / 1_000_000
    )]
    NoSpace { needed: u64, free: u64 },
    #[error("the download failed: {0}")]
    Download(#[from] DownloadError),
    #[error("cannot write to the data folder: {0}")]
    Disk(io::Error),
}

impl Layout {
    /// Where a downloaded pick lives: `models\<author>\<repo>\<file>` (ADR 0005).
    pub fn model_file(&self, pick: &Pick) -> PathBuf {
        self.models
            .join(pick.author)
            .join(pick.repo)
            .join(pick.file)
    }

    /// Bytes an earlier, unfinished download of `pick` left.
    pub fn model_downloaded(&self, pick: &Pick) -> u64 {
        std::fs::metadata(self.model_part(pick)).map_or(0, |m| m.len().min(pick.size))
    }

    fn model_part(&self, pick: &Pick) -> PathBuf {
        self.downloads.join(format!(
            "{}--{}--{}.part",
            pick.author, pick.repo, pick.file
        ))
    }
}

/// Downloads and checks `pick`, then moves it into `models\`, returning its path. An
/// interrupted download resumes next time.
pub fn download_model<P>(
    net: &Net,
    layout: &Layout,
    pick: &'static Pick,
    progress: P,
    cancel: &Cancel,
) -> impl Future<Output = Result<PathBuf, ModelDownloadError>> + use<P>
where
    P: Fn(Progress) + Send + Sync + 'static,
{
    fetch(net, layout, pick, pick.url(), progress, cancel)
}

fn fetch<P>(
    net: &Net,
    layout: &Layout,
    pick: &'static Pick,
    url: String,
    progress: P,
    cancel: &Cancel,
) -> impl Future<Output = Result<PathBuf, ModelDownloadError>> + use<P>
where
    P: Fn(Progress) + Send + Sync + 'static,
{
    let net = net.clone();
    let layout = layout.clone();
    let cancel = cancel.clone();
    async move {
        let target = layout.model_file(pick);
        if std::fs::metadata(&target).is_ok_and(|m| m.is_file() && m.len() == pick.size) {
            return Ok(target);
        }
        let folder = target
            .parent()
            .ok_or_else(|| ModelDownloadError::Disk(io::Error::other("no models folder")))?;
        for dir in [folder, layout.downloads.as_path()] {
            std::fs::create_dir_all(dir).map_err(ModelDownloadError::Disk)?;
        }
        let needed = pick.size - layout.model_downloaded(pick);
        let free =
            platform::disk::free_space(&layout.downloads).map_err(ModelDownloadError::Disk)?;
        if free < needed {
            return Err(ModelDownloadError::NoSpace { needed, free });
        }
        let part = layout.model_part(pick);
        net.download(
            Download {
                url,
                size: pick.size,
                sha256: pick.sha256,
                part: part.clone(),
            },
            progress,
            &cancel,
        )
        .await?;
        // `downloads\` is on the same volume as `models\`, so this is a rename.
        std::fs::rename(&part, &target).map_err(ModelDownloadError::Disk)?;
        Ok(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_point_at_pinned_files_on_hugging_face() {
        for pick in &PICKS {
            let url = pick.url();
            assert!(url.starts_with("https://huggingface.co/"), "{url}");
            assert!(
                url.contains(pick.revision) && pick.revision.len() == 40,
                "{url}"
            );
            assert!(pick.file.ends_with(".gguf"));
            let e = pick.estimate();
            // The weights take about the file's size.
            let w = e.host().weights;
            assert!(
                w > pick.size * 9 / 10 && w < pick.size * 11 / 10,
                "{}",
                pick.name
            );
        }
    }

    #[test]
    fn a_pick_lands_under_its_author_and_repo() {
        let layout = Layout {
            runtimes: PathBuf::from(r"D:\L\runtimes"),
            downloads: PathBuf::from(r"D:\L\downloads"),
            models: PathBuf::from(r"D:\L\models"),
        };
        let pick = &PICKS[1];
        assert_eq!(
            layout.model_file(pick),
            PathBuf::from(r"D:\L\models\Qwen\Qwen3-4B-GGUF\Qwen3-4B-Q4_K_M.gguf")
        );
        assert!(layout.model_part(pick).starts_with(r"D:\L\downloads"));
    }

    #[test]
    fn downloads_checks_and_moves_a_model_into_place() {
        use sha2::Digest;

        use crate::tests::{block_on, serve};
        use crate::unpack::tests::Dir;

        let dir = Dir::new("model");
        let bytes = b"GGUF and then the weights".to_vec();
        let pick: &'static Pick = Box::leak(Box::new(Pick {
            name: "Test",
            about: "",
            license: "MIT",
            author: "a",
            repo: "r",
            revision: "0",
            file: "m.gguf",
            size: bytes.len() as u64,
            sha256: sha2::Sha256::digest(&bytes).into(),
            usage_mib: [0, 0, 0],
        }));
        let layout = Layout {
            runtimes: dir.0.join("runtimes"),
            downloads: dir.0.join("downloads"),
            models: dir.0.join("models"),
        };
        let net = Net::new("test", net::Hosts::LOCAL_TEST);
        let url = serve(bytes.clone());
        let path = block_on(fetch(
            &net,
            &layout,
            pick,
            url.clone(),
            |_| {},
            &Cancel::new(),
        ))
        .unwrap();
        assert_eq!(path, dir.0.join(r"models\a\r\m.gguf"));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(layout.model_downloaded(pick), 0, "no part file is left");
        // A second request finds the file in place and does not fetch it again.
        let again = block_on(fetch(
            &net,
            &layout,
            pick,
            "http://127.0.0.1:9/x".into(),
            |_| {},
            &Cancel::new(),
        ));
        assert_eq!(again.unwrap(), path);

        // Bytes that are not the pinned file are refused and nothing reaches models\.
        let wrong: &'static Pick = Box::leak(Box::new(Pick {
            file: "w.gguf",
            sha256: [0; 32],
            ..*pick
        }));
        let result = block_on(fetch(&net, &layout, wrong, url, |_| {}, &Cancel::new()));
        assert!(
            matches!(
                result,
                Err(ModelDownloadError::Download(DownloadError::Damaged))
            ),
            "{result:?}"
        );
        assert!(!dir.0.join(r"models\a\r\w.gguf").exists());
    }
}
