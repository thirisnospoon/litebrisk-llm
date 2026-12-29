//! Models the app offers to download, pinned like the runtime (ADR 0008).

use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use domain::fit::{
    Assessment, ContextChoice, Device, DeviceUsage, Estimate, MIN_CONTEXT, Memory, PROBES,
    Placement, Usage, assess, longest_context,
};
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
    /// The context the model was trained for, from its header.
    pub context_max: u32,
    /// What llama.cpp's planner says the file needs at the two [`PROBES`] context lengths,
    /// in MiB: weights, context, compute. Measured on the processor (everything in one
    /// place, repacked weights included) with `llama-fit-params` from the pinned runtime,
    /// on the file's header in a sparse file of its full size, which is all the planner
    /// reads.
    usage_mib: [[u64; 3]; 2],
}

/// From small and quick to large and slow. Each is the quantization its publisher
/// recommends for general use; Q8_0 where the model is small enough that the difference in
/// size does not matter.
pub static PICKS: [Pick; 9] = [
    Pick {
        name: "Qwen3 0.6B",
        about: "Smallest and quickest. Simple questions and short replies.",
        license: "Apache-2.0",
        author: "Qwen",
        repo: "Qwen3-0.6B-GGUF",
        revision: "23749fefcc72300e3a2ad315e1317431b06b590a",
        file: "Qwen3-0.6B-Q8_0.gguf",
        size: 639_446_688,
        sha256: hex("9465e63a22add5354d9bb4b99e90117043c7124007664907259bd16d043bb031"),
        context_max: 40_960,
        usage_mib: [[604, 448, 312], [604, 896, 316]],
    },
    Pick {
        name: "Qwen3 1.7B",
        about: "Fast. Short questions and quick drafts.",
        license: "Apache-2.0",
        author: "Qwen",
        repo: "Qwen3-1.7B-GGUF",
        revision: "90862c4b9d2787eaed51d12237eafdfe7c5f6077",
        file: "Qwen3-1.7B-Q8_0.gguf",
        size: 1_834_426_016,
        sha256: hex("061b54daade076b5d3362dac252678d17da8c68f07560be70818cace6590cb1a"),
        context_max: 40_960,
        usage_mib: [[1743, 448, 324], [1743, 896, 328]],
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
        context_max: 40_960,
        usage_mib: [[2375, 576, 325], [2375, 1152, 329]],
    },
    Pick {
        name: "Phi-4 mini",
        about: "Compact model from Microsoft. Reasoning, math and long documents.",
        license: "MIT",
        author: "bartowski",
        repo: "microsoft_Phi-4-mini-instruct-GGUF",
        revision: "7ff82c2aaa4dde30121698a973765f39be5288c0",
        file: "microsoft_Phi-4-mini-instruct-Q4_K_M.gguf",
        size: 2_491_874_688,
        sha256: hex("01999f17c39cc3074afae5e9c539bc82d45f2dd7faa3917c66cbef76fce8c0c2"),
        context_max: 131_072,
        usage_mib: [[2368, 512, 424], [2368, 1024, 428]],
    },
    Pick {
        name: "Qwen3 8B",
        about: "Better answers than the small ones, and slower.",
        license: "Apache-2.0",
        author: "Qwen",
        repo: "Qwen3-8B-GGUF",
        revision: "7c41481f57cb95916b40956ab2f0b139b296d974",
        file: "Qwen3-8B-Q4_K_M.gguf",
        size: 5_027_783_488,
        sha256: hex("d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785"),
        context_max: 40_960,
        usage_mib: [[4788, 576, 340], [4788, 1152, 352]],
    },
    Pick {
        name: "Qwen3 14B",
        about: "Strong all-rounder. Slow without a graphics card.",
        license: "Apache-2.0",
        author: "Qwen",
        repo: "Qwen3-14B-GGUF",
        revision: "530227a7d994db8eca5ab5ced2fb692b614357fd",
        file: "Qwen3-14B-Q4_K_M.gguf",
        size: 9_001_752_960,
        sha256: hex("500a8806e85ee9c83f3ae08420295592451379b4f8cf2d0f41c15dffeb6b81f0"),
        context_max: 40_960,
        usage_mib: [[8579, 640, 350], [8579, 1280, 354]],
    },
    Pick {
        name: "gpt-oss 20B",
        about: "OpenAI's open model. Large, but only a small part of it works per word, so it is fast.",
        license: "Apache-2.0",
        author: "ggml-org",
        repo: "gpt-oss-20b-GGUF",
        revision: "41e8a94d15d62070b36cf4553a0250717ecf46b8",
        file: "gpt-oss-20b-MXFP4.gguf",
        size: 12_109_566_624,
        sha256: hex("27cd6c432c7672cb812a92f611cf3ba7bbc35928262bb1e1253ff4ee6ae35901"),
        context_max: 131_072,
        usage_mib: [[11536, 114, 425], [11536, 210, 429]],
    },
    Pick {
        name: "Qwen3 30B-A3B",
        about: "The knowledge of a 30B model at nearly the speed of a 3B one. Needs the memory of the 30B.",
        license: "Apache-2.0",
        author: "Qwen",
        repo: "Qwen3-30B-A3B-GGUF",
        revision: "e4d4bafdfb96a411a163846265362aceb0b9c63a",
        file: "Qwen3-30B-A3B-Q4_K_M.gguf",
        size: 18_556_685_824,
        sha256: hex("0d003f6662faee786ed5da3e31b29c978de5ae5d275c8794c606a7f3c01aa8f5"),
        context_max: 40_960,
        usage_mib: [[17690, 384, 320], [17690, 768, 324]],
    },
    Pick {
        name: "Qwen3 32B",
        about: "Largest. The best answers here, and the slowest.",
        license: "Apache-2.0",
        author: "Qwen",
        repo: "Qwen3-32B-GGUF",
        revision: "938a7432affaec9157f883a87164e2646ae17555",
        file: "Qwen3-32B-Q4_K_M.gguf",
        size: 19_762_149_024,
        sha256: hex("efd971561896866f0e910cce52761ca77b1b138090c7f15fe284676d57d1f689"),
        context_max: 40_960,
        usage_mib: [[18840, 1024, 350], [18840, 2048, 354]],
    },
];

const MIB: u64 = 1024 * 1024;

/// A model file at one commit of a Hugging Face repository, with the size and SHA-256
/// Hugging Face lists for it: everything a download is pinned to (ADR 0008, ADR 0010).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Source {
    pub author: String,
    pub repo: String,
    pub revision: String,
    /// The path inside the repository, `/`-separated.
    pub path: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

impl Source {
    pub fn url(&self) -> String {
        format!(
            "https://huggingface.co/{}/{}/resolve/{}/{}",
            self.author, self.repo, self.revision, self.path
        )
    }

    /// The parts of the path under `models\`, if each is a plain name. Names come from
    /// Hugging Face, which is checked before this, so this only refuses what slipped past.
    fn segments(&self) -> Option<Vec<&str>> {
        let ok = |part: &str| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part.len() <= 255
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        };
        let parts: Vec<&str> = [self.author.as_str(), self.repo.as_str()]
            .into_iter()
            .chain(self.path.split('/'))
            .collect();
        (parts.iter().all(|p| ok(p)) && self.path.to_ascii_lowercase().ends_with(".gguf"))
            .then_some(parts)
    }
}

impl Pick {
    pub fn url(&self) -> String {
        self.source().url()
    }

    pub fn source(&self) -> Source {
        Source {
            author: self.author.to_owned(),
            repo: self.repo.to_owned(),
            revision: self.revision.to_owned(),
            path: self.file.to_owned(),
            size: self.size,
            sha256: self.sha256,
        }
    }

    /// The planner's numbers for this file before it is downloaded, at the longest context
    /// up to what `choice` asks for that fits `memory`, and the verdict for them. Where the
    /// model would sit is not known before it is loaded, so a graphics card with memory of
    /// its own simply adds room.
    pub fn assess(&self, memory: Memory, choice: ContextChoice) -> (Estimate, Assessment) {
        let unplaced = Memory {
            limit: memory.room(),
            discrete_gpu: None,
            ..memory
        };
        let wanted = choice.wanted(Some(self.context_max));
        let at = |i: usize| -> Usage {
            let [weights, context, compute] = self.usage_mib[i].map(|m| m * MIB);
            Usage {
                weights,
                context,
                compute,
            }
        };
        let (u0, u1) = (at(0), at(1));
        let points = [(PROBES[0], u0.total()), (PROBES[1], u1.total())];
        let context = longest_context(points, unplaced.limit, wanted)
            .unwrap_or_else(|| MIN_CONTEXT.min(wanted));
        let line = |a: u64, b: u64| -> u64 {
            let per_token = b.saturating_sub(a) as f64 / f64::from(PROBES[1] - PROBES[0]);
            let at = a as f64 + per_token * (f64::from(context) - f64::from(PROBES[0]));
            at.max(0.0) as u64
        };
        let estimate = Estimate {
            context,
            wanted,
            placement: Placement::Whole,
            devices: vec![DeviceUsage {
                device: Device::Host,
                usage: Usage {
                    weights: u0.weights,
                    context: line(u0.context, u1.context),
                    compute: line(u0.compute, u1.compute),
                },
            }],
        };
        let assessment = assess(&estimate, unplaced);
        (estimate, assessment)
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
    #[error("the file's name cannot be used as a file name here")]
    BadName,
}

impl Layout {
    /// Where a downloaded model lives: `models\<author>\<repo>\<path>` (ADR 0005), or
    /// `None` for a name that cannot be a path there.
    pub fn model_file(&self, source: &Source) -> Option<PathBuf> {
        let mut path = self.models.clone();
        path.extend(source.segments()?);
        Some(path)
    }

    /// Whether the whole of `source` is in `models\`.
    pub fn model_here(&self, source: &Source) -> bool {
        self.model_file(source)
            .is_some_and(|file| is_whole(&file, source))
    }

    /// Bytes of `source` that are here already: all of it, or what an unfinished download
    /// left.
    pub fn model_downloaded(&self, source: &Source) -> u64 {
        if self.model_here(source) {
            return source.size;
        }
        self.model_part(source)
            .and_then(|part| std::fs::metadata(part).ok())
            .map_or(0, |m| m.len().min(source.size))
    }

    /// Whether the drive has room for what is still to arrive of all of `files` together. A
    /// file named more than once, such as a projector two models share, is counted once.
    pub fn check_room(&self, files: &[Source]) -> Result<(), ModelDownloadError> {
        std::fs::create_dir_all(&self.downloads).map_err(ModelDownloadError::Disk)?;
        let free = platform::disk::free_space(&self.downloads).map_err(ModelDownloadError::Disk)?;
        let needed = self.left_to_download(files);
        if free < needed {
            return Err(ModelDownloadError::NoSpace { needed, free });
        }
        Ok(())
    }

    fn left_to_download(&self, files: &[Source]) -> u64 {
        let mut seen = std::collections::HashSet::new();
        files
            .iter()
            .filter(|f| seen.insert(self.model_file(f)))
            .map(|f| f.size - self.model_downloaded(f))
            // The sizes come from Hugging Face.
            .fold(0, u64::saturating_add)
    }

    /// Deletes what an unfinished download of `source` left. Call it only while no
    /// download of it runs.
    pub fn discard_partial(&self, source: &Source) -> io::Result<()> {
        self.model_part(source).map_or(Ok(()), |part| remove(&part))
    }

    /// Deletes `source` whether it is whole or not. Call it only for a model that is not in
    /// the list, while no download of it runs.
    pub fn discard_download(&self, source: &Source) -> io::Result<()> {
        self.discard_partial(source)?;
        let Some(file) = self.model_file(source) else {
            return Ok(());
        };
        remove(&file)?;
        self.drop_empty_folders(&file);
        Ok(())
    }

    /// Deletes the folders inside `models\` that `file` was the last thing in.
    pub fn drop_empty_folders(&self, file: &Path) {
        let canonical = self.models.canonicalize().ok();
        let roots = [Some(self.models.as_path()), canonical.as_deref()];
        let Some(root) = roots.into_iter().flatten().find(|r| file.starts_with(r)) else {
            return;
        };
        for folder in file.ancestors().skip(1).take_while(|f| *f != root) {
            // Windows refuses to delete a folder with anything in it.
            if std::fs::remove_dir(folder).is_err() {
                return;
            }
        }
    }

    fn model_part(&self, source: &Source) -> Option<PathBuf> {
        Some(
            self.downloads
                .join(format!("{}.part", source.segments()?.join("--"))),
        )
    }
}

fn is_whole(file: &Path, source: &Source) -> bool {
    std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() == source.size)
}

fn remove(file: &Path) -> io::Result<()> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Downloads and checks `files` one after another, moves each into `models\`, and returns
/// the path of the last. `progress` counts them all together. An interrupted download
/// resumes next time.
pub fn download_model<P>(
    net: &Net,
    layout: &Layout,
    files: Vec<Source>,
    progress: P,
    cancel: &Cancel,
) -> impl Future<Output = Result<PathBuf, ModelDownloadError>> + use<P>
where
    P: Fn(Progress) + Send + Sync + 'static,
{
    let files = files.into_iter().map(|f| (f.url(), f)).collect();
    fetch_all(net, layout, files, progress, cancel)
}

fn fetch_all<P>(
    net: &Net,
    layout: &Layout,
    files: Vec<(String, Source)>,
    progress: P,
    cancel: &Cancel,
) -> impl Future<Output = Result<PathBuf, ModelDownloadError>> + use<P>
where
    P: Fn(Progress) + Send + Sync + 'static,
{
    let net = net.clone();
    let layout = layout.clone();
    let cancel = cancel.clone();
    let progress = Arc::new(progress);
    async move {
        // Room for all of them, or a large model would fail at its last part.
        let sources: Vec<Source> = files.iter().map(|(_, f)| f.clone()).collect();
        layout.check_room(&sources)?;
        let total = files.iter().map(|(_, f)| f.size).sum();
        let mut before = 0;
        let mut last = Err(ModelDownloadError::BadName);
        for (url, source) in files {
            let size = source.size;
            let progress = progress.clone();
            let report = move |p: Progress| {
                progress(Progress {
                    done: before + p.done,
                    total,
                });
            };
            last = Ok(fetch(&net, &layout, source, url, report, &cancel).await?);
            before += size;
        }
        last
    }
}

fn fetch<P>(
    net: &Net,
    layout: &Layout,
    source: Source,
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
        let (Some(target), Some(part)) = (layout.model_file(&source), layout.model_part(&source))
        else {
            return Err(ModelDownloadError::BadName);
        };
        if is_whole(&target, &source) {
            return Ok(target);
        }
        net.download(
            Download {
                url,
                size: source.size,
                sha256: source.sha256,
                part: part.clone(),
            },
            progress,
            &cancel,
        )
        .await?;
        // Made only now: a folder that stays empty for the whole download would be taken away
        // with the last model next to it.
        let folder = target
            .parent()
            .ok_or_else(|| ModelDownloadError::Disk(io::Error::other("no models folder")))?;
        std::fs::create_dir_all(folder).map_err(ModelDownloadError::Disk)?;
        // `downloads\` is on the same volume as `models\`, so this is a rename.
        std::fs::rename(&part, &target).map_err(ModelDownloadError::Disk)?;
        Ok(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::fit::{Reason, Verdict};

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
            let (e, _) = pick.assess(LAPTOP, ContextChoice::Auto);
            // The weights take about the file's size.
            let w = e.host().weights;
            assert!(
                w > pick.size * 9 / 10 && w < pick.size * 11 / 10,
                "{}",
                pick.name
            );
        }
    }

    const GIB: u64 = 1 << 30;
    /// The reference laptop: 28 GB, an integrated graphics card, the default limit.
    const LAPTOP: Memory = Memory {
        total: 28 * GIB,
        available: 20 * GIB,
        limit: 21 * GIB,
        discrete_gpu: None,
    };

    #[test]
    fn picks_get_the_longest_context_that_fits() {
        let pick = |name: &str| PICKS.iter().find(|p| p.name == name).unwrap();
        let (small, a) = pick("Qwen3 0.6B").assess(LAPTOP, ContextChoice::Auto);
        assert_eq!((small.context, a.verdict), (32_768, Verdict::RunsWell));
        // The largest fits the limit only with a shorter context.
        let (large, a) = pick("Qwen3 32B").assess(LAPTOP, ContextChoice::Auto);
        assert!(large.context < 32_768 && large.context >= 8192, "{large:?}");
        assert_eq!(a.verdict, Verdict::RunsWell);
        assert!(large.total() <= LAPTOP.limit, "{large:?}");
        // A fixed choice past the model's own maximum stops there.
        let (fixed, _) = pick("Qwen3 4B").assess(LAPTOP, ContextChoice::Tokens(131_072));
        assert_eq!(fixed.context, 40_960);
    }

    #[test]
    fn a_small_computer_gets_honest_verdicts() {
        let small = Memory {
            total: 8 * GIB,
            available: 5 * GIB,
            limit: 4 * GIB,
            discrete_gpu: None,
        };
        let verdict = |name: &str| {
            let p = PICKS.iter().find(|p| p.name == name).unwrap();
            p.assess(small, ContextChoice::Auto).1
        };
        assert_eq!(verdict("Qwen3 1.7B").verdict, Verdict::RunsWell);
        assert!(matches!(
            verdict("Qwen3 8B").reason,
            Reason::OverLimit { .. }
        ));
        assert!(matches!(
            verdict("Qwen3 32B").reason,
            Reason::TooLarge { .. }
        ));
        // A graphics card with memory of its own makes room.
        let gaming = Memory {
            discrete_gpu: Some(12 * GIB),
            ..small
        };
        let p = PICKS.iter().find(|p| p.name == "Qwen3 8B").unwrap();
        assert_eq!(
            p.assess(gaming, ContextChoice::Auto).1.verdict,
            Verdict::RunsWell
        );
    }

    #[test]
    fn a_pick_lands_under_its_author_and_repo() {
        let layout = Layout {
            runtimes: PathBuf::from(r"D:\L\runtimes"),
            downloads: PathBuf::from(r"D:\L\downloads"),
            models: PathBuf::from(r"D:\L\models"),
        };
        let pick = PICKS.iter().find(|p| p.name == "Qwen3 4B").unwrap();
        assert_eq!(
            layout.model_file(&pick.source()),
            Some(PathBuf::from(
                r"D:\L\models\Qwen\Qwen3-4B-GGUF\Qwen3-4B-Q4_K_M.gguf"
            ))
        );
        let part = layout.model_part(&pick.source()).unwrap();
        assert!(part.starts_with(r"D:\L\downloads"));
        // A file in a folder of its repository keeps the folder.
        let nested = Source {
            path: "Q4/model.gguf".into(),
            ..pick.source()
        };
        assert_eq!(
            layout.model_file(&nested),
            Some(PathBuf::from(
                r"D:\L\models\Qwen\Qwen3-4B-GGUF\Q4\model.gguf"
            ))
        );
        // Names that would leave models\ are refused.
        for path in [
            "../x.gguf",
            "a/../../x.gguf",
            "x.bin",
            "a\\b.gguf",
            "C:x.gguf",
            "",
        ] {
            let bad = Source {
                path: path.into(),
                ..pick.source()
            };
            assert_eq!(layout.model_file(&bad), None, "{path}");
            assert_eq!(layout.model_part(&bad), None, "{path}");
        }
        let bad_author = Source {
            author: "..".into(),
            ..pick.source()
        };
        assert_eq!(layout.model_file(&bad_author), None);
    }

    #[test]
    fn a_queue_needs_room_for_all_of_it_and_counts_a_shared_file_once() {
        use crate::unpack::tests::Dir;

        let dir = Dir::new("queue-room");
        let layout = Layout {
            runtimes: dir.0.join("runtimes"),
            downloads: dir.0.join("downloads"),
            models: dir.0.join("models"),
        };
        let file = |path: &str, size: u64| Source {
            path: path.into(),
            size,
            ..PICKS[0].source()
        };
        let (a, b, shared) = (
            file("a.gguf", 100),
            file("b.gguf", 200),
            file("mmproj.gguf", 10),
        );
        let all = [shared.clone(), a.clone(), shared, b];
        assert_eq!(layout.left_to_download(&all), 310);
        layout.check_room(&all).unwrap();
        // What is here already needs no more room.
        std::fs::write(layout.model_part(&a).unwrap(), [0; 60]).unwrap();
        assert_eq!(layout.left_to_download(&all), 250);

        // Each would fit an empty drive of this size alone; sizes that overflow are refused.
        let free = platform::disk::free_space(&layout.downloads).unwrap();
        let halves = [file("c.gguf", free / 3 * 2), file("d.gguf", free / 3 * 2)];
        layout.check_room(&halves[..1]).unwrap();
        for files in [
            halves.as_slice(),
            &[file("e.gguf", u64::MAX), file("f.gguf", u64::MAX)],
        ] {
            assert!(matches!(
                layout.check_room(files),
                Err(ModelDownloadError::NoSpace { needed, free }) if needed > free
            ));
        }
    }

    #[test]
    fn downloads_checks_and_moves_a_model_into_place() {
        use sha2::Digest;

        use crate::tests::{block_on, serve};
        use crate::unpack::tests::Dir;

        let dir = Dir::new("model");
        let bytes = b"GGUF and then the weights".to_vec();
        let source = Source {
            author: "a".into(),
            repo: "r".into(),
            revision: "0".into(),
            path: "m.gguf".into(),
            size: bytes.len() as u64,
            sha256: sha2::Sha256::digest(&bytes).into(),
        };
        let layout = Layout {
            runtimes: dir.0.join("runtimes"),
            downloads: dir.0.join("downloads"),
            models: dir.0.join("models"),
        };
        let net = Net::new("test", net::Hosts::LOCAL_TEST);
        let url = serve(bytes.clone());
        let get = |files: Vec<(String, Source)>| {
            let done = Arc::new(std::sync::Mutex::new(Vec::new()));
            let seen = done.clone();
            let report = move |p: Progress| seen.lock().unwrap().push((p.done, p.total));
            let result = block_on(fetch_all(&net, &layout, files, report, &Cancel::new()));
            (result, Arc::try_unwrap(done).unwrap().into_inner().unwrap())
        };
        let path = get(vec![(url.clone(), source.clone())]).0.unwrap();
        assert_eq!(path, dir.0.join(r"models\a\r\m.gguf"));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let part = layout.model_part(&source).unwrap();
        assert!(!part.exists(), "no part file is left");
        assert!(layout.model_here(&source));
        // A second request finds the file in place and does not fetch it again.
        let nowhere = "http://127.0.0.1:9/x".to_owned();
        let again = get(vec![(nowhere.clone(), source.clone())]).0;
        assert_eq!(again.unwrap(), path);

        // Bytes that are not the pinned file are refused and nothing reaches models\.
        let wrong = Source {
            path: "w.gguf".into(),
            sha256: [0; 32],
            ..source.clone()
        };
        let (result, _) = get(vec![(url.clone(), wrong)]);
        assert!(
            matches!(
                result,
                Err(ModelDownloadError::Download(DownloadError::Damaged))
            ),
            "{result:?}"
        );
        assert!(!dir.0.join(r"models\a\r\w.gguf").exists());

        // Parts count as one download, the ones here already included, and the last is the
        // one to load.
        let named = |path: &str| Source {
            path: path.into(),
            ..source.clone()
        };
        let first = named("p-00001-of-00002.gguf");
        let (result, seen) = get(vec![(nowhere, source.clone()), (url, first.clone())]);
        assert_eq!(result.unwrap(), layout.model_file(&first).unwrap());
        let size = bytes.len() as u64;
        assert_eq!(seen.last(), Some(&(2 * size, 2 * size)));
        layout.discard_download(&first).unwrap();
        assert_eq!(layout.model_downloaded(&first), 0);
        layout.discard_partial(&source).unwrap();
        assert!(layout.model_here(&source));

        // The last file takes its empty folders with it, and nothing outside `models\`.
        layout.discard_download(&source).unwrap();
        assert!(!layout.models.join("a").exists());
        assert!(layout.models.exists());
        let outside = dir.0.join("outside");
        std::fs::create_dir(&outside).unwrap();
        layout.drop_empty_folders(&outside.join("m.gguf"));
        assert!(outside.exists());
    }
}
