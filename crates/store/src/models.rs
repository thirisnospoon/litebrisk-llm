//! Model files: what the list knows about each, and reading that from a file the user picks.

use std::fs;
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::settings::RunOn;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ownership {
    /// A file the user keeps elsewhere. The app never moves or deletes it.
    Imported,
    /// A file the app downloaded into `models\`.
    Managed,
}

impl Ownership {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Ownership::Imported => "imported",
            Ownership::Managed => "managed",
        }
    }

    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s {
            "imported" => Some(Ownership::Imported),
            "managed" => Some(Ownership::Managed),
            _ => None,
        }
    }
}

/// What a model's chat template lets the app set about its thinking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Thinking {
    /// Nothing: the model does not think, or thinks without a way to change it.
    None,
    /// Thinking on or off (Qwen3: `enable_thinking`).
    Switch,
    /// Low, medium or high effort (gpt-oss: `reasoning_effort`).
    Levels,
}

impl Thinking {
    /// Read from the chat template: what the template reads is what the runtime can set.
    pub fn from_template(template: &str) -> Self {
        if template.contains("reasoning_effort") {
            Thinking::Levels
        } else if template.contains("enable_thinking") {
            Thinking::Switch
        } else {
            Thinking::None
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Thinking::None => "none",
            Thinking::Switch => "switch",
            Thinking::Levels => "levels",
        }
    }

    pub(crate) fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "none" => Thinking::None,
            "switch" => Thinking::Switch,
            "levels" => Thinking::Levels,
            _ => return None,
        })
    }
}

/// A model file as the list records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewModel {
    pub path: String,
    pub ownership: Ownership,
    pub size_bytes: u64,
    /// The file's last write time when it was added, in Unix seconds.
    pub modified_at: i64,
    /// Where tensor data starts in the file.
    pub header_bytes: u64,
    pub name: String,
    pub architecture: Option<String>,
    pub size_label: Option<String>,
    pub file_type: Option<String>,
    pub context_length: Option<u64>,
    /// `None` for a model listed before the app read this from headers.
    pub thinking: Option<Thinking>,
    /// What names its tokenizer (ADR 0020): `None` for a model listed before the app read
    /// it, empty when the header does not name one.
    pub vocab: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub id: i64,
    pub new: NewModel,
    pub added_at: i64,
    /// A name the user gave it.
    pub label: Option<String>,
    pub overrides: Overrides,
}

/// What a model runs with when it differs from the app's settings; `None` follows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Overrides {
    /// The context length; `Some(None)` is Automatic, as in the settings.
    pub context_tokens: Option<Option<u32>>,
    pub run_on: Option<RunOn>,
    /// The user turned its helper model off (ADR 0020).
    pub helper_off: bool,
}

impl Overrides {
    pub fn is_empty(self) -> bool {
        self == Self::default()
    }
}

/// The longest name the user may give a model, in characters.
pub const MAX_LABEL: usize = 64;

impl Model {
    /// The user's name for it, or the file's own.
    pub fn display_name(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.new.name)
    }
}

/// A name as the user typed it, made fit to keep: one line, trimmed, at most
/// [`MAX_LABEL`] characters. `None` when nothing is left or it is the model's own name.
pub(crate) fn clean_label(text: &str, own: &str) -> Option<String> {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed: String = line.trim().chars().take(MAX_LABEL).collect();
    let trimmed = trimmed.trim_end();
    (!trimmed.is_empty() && trimmed != own).then(|| trimmed.to_owned())
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("{} was not found", .0.display())]
    NotFound(PathBuf),
    #[error("{} is a folder, not a model file", .0.display())]
    NotAFile(PathBuf),
    #[error("the path {} contains characters that cannot be stored; rename the file or its folder", .0.display())]
    PathNotUnicode(PathBuf),
    #[error("cannot read {}: {error}", path.display())]
    Unreadable { path: PathBuf, error: io::Error },
    #[error(
        "{} is missing. This model is split into several files, and all of them have to be in \
         one folder",
        .0.display()
    )]
    PartMissing(PathBuf),
    #[error("{} cannot be used: {error}", path.display())]
    NotAModel { path: PathBuf, error: gguf::Error },
}

/// The size of the model at `path`, with all its parts, or an error if one is missing.
pub fn model_size(path: &Path) -> io::Result<u64> {
    let mut size = 0;
    for file in gguf::model_files(path) {
        let meta = fs::metadata(file)?;
        if !meta.is_file() {
            return Err(io::ErrorKind::NotFound.into());
        }
        size += meta.len();
    }
    Ok(size)
}

/// Reads what the list needs from a GGUF file the user picked, without changing it. Any part
/// of a model split into several stands for the whole; the list keeps the first.
///
/// Reads only the header (at most [`gguf::MAX_HEADER_BYTES`]) and checks that the file is
/// long enough to hold the tensors it describes, so a partial download is caught here
/// rather than when the model loads.
pub fn inspect(path: &Path) -> Result<NewModel, ImportError> {
    let path = match fs::canonicalize(path) {
        Ok(p) => plain_path(p),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(ImportError::NotFound(path.to_path_buf()));
        }
        Err(error) => {
            return Err(ImportError::Unreadable {
                path: path.to_path_buf(),
                error,
            });
        }
    };
    let mut files = gguf::model_files(&path).into_iter();
    let path = files.next().unwrap_or(path);
    let (header, meta) = read_header(&path)?;
    let mut size_bytes = meta.len();
    for part in files {
        size_bytes += read_header(&part)?.1.len();
    }

    let modified_at = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let name = header.name().map(str::to_owned).unwrap_or_else(|| {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        match gguf::Part::parse(&file) {
            Some(part) => part.stem.to_owned(),
            None => path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    });
    let Some(path_text) = path.to_str().map(str::to_owned) else {
        return Err(ImportError::PathNotUnicode(path));
    };
    Ok(NewModel {
        path: path_text,
        ownership: Ownership::Imported,
        size_bytes,
        modified_at,
        header_bytes: header.data_offset,
        name,
        architecture: header.architecture().map(str::to_owned),
        size_label: header.size_label(),
        file_type: header
            .file_type()
            .and_then(gguf::FileType::label)
            .map(str::to_owned),
        context_length: header.context_length(),
        thinking: Some(
            header
                .string("tokenizer.chat_template")
                .map_or(Thinking::None, Thinking::from_template),
        ),
        vocab: Some(header.vocab().unwrap_or_default()),
    })
}

/// The header of one file, checked against the file's length.
fn read_header(path: &Path) -> Result<(gguf::Header, fs::Metadata), ImportError> {
    let unreadable = |error: io::Error| {
        let path = path.to_path_buf();
        let missing = error.kind() == io::ErrorKind::NotFound;
        // The picked file was there a moment ago; one that is not is another part.
        if missing {
            ImportError::PartMissing(path)
        } else {
            ImportError::Unreadable { path, error }
        }
    };
    // Windows refuses to open a folder as a file, so ask first to say what is wrong.
    if fs::metadata(path).map_err(unreadable)?.is_dir() {
        return Err(ImportError::NotAFile(path.to_path_buf()));
    }
    let file = fs::File::open(path).map_err(unreadable)?;
    let meta = file.metadata().map_err(unreadable)?;
    let not_a_model = |error| ImportError::NotAModel {
        path: path.to_path_buf(),
        error,
    };
    let header = gguf::Header::read(BufReader::new(file)).map_err(not_a_model)?;
    header.check_len(meta.len()).map_err(not_a_model)?;
    Ok((header, meta))
}

/// `canonicalize` returns `\\?\C:\...`; people know the path as `C:\...`. UNC paths keep
/// the prefix, since dropping it would change what they point to.
fn plain_path(path: PathBuf) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path;
    };
    match text.strip_prefix(r"\\?\") {
        Some(rest)
            if rest.len() >= 3
                && rest.as_bytes()[0].is_ascii_alphabetic()
                && rest[1..].starts_with(":\\")
                && rest.len() < 260 =>
        {
            PathBuf::from(rest)
        }
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    /// A tiny valid GGUF file: one F32 tensor of 8 weights.
    fn gguf_bytes(name: Option<&str>) -> Vec<u8> {
        let mut b = Vec::new();
        let s = |b: &mut Vec<u8>, s: &str| {
            b.extend((s.len() as u64).to_le_bytes());
            b.extend(s.as_bytes());
        };
        b.extend(b"GGUF");
        b.extend(3u32.to_le_bytes());
        b.extend(1u64.to_le_bytes());
        b.extend((1 + u64::from(name.is_some())).to_le_bytes());
        s(&mut b, "general.architecture");
        b.extend(8u32.to_le_bytes());
        s(&mut b, "llama");
        if let Some(name) = name {
            s(&mut b, "general.name");
            b.extend(8u32.to_le_bytes());
            s(&mut b, name);
        }
        s(&mut b, "w");
        b.extend(1u32.to_le_bytes());
        b.extend(8u64.to_le_bytes());
        b.extend(0u32.to_le_bytes());
        b.extend(0u64.to_le_bytes());
        b.resize(b.len().next_multiple_of(32) + 32, 0);
        b
    }

    #[test]
    fn reads_a_model_file() {
        let dir = TestDir::new();
        let path = dir.path().join("Tiny Model.gguf");
        let bytes = gguf_bytes(Some("Tiny"));
        fs::write(&path, &bytes).unwrap();
        let m = inspect(&path).unwrap();
        assert_eq!(m.name, "Tiny");
        assert_eq!(m.architecture.as_deref(), Some("llama"));
        assert_eq!(m.ownership, Ownership::Imported);
        assert_eq!(m.size_bytes, bytes.len() as u64);
        assert_eq!(m.header_bytes, bytes.len() as u64 - 32);
        assert!(!m.path.starts_with(r"\\?\"), "{}", m.path);
        assert!(Path::new(&m.path).is_absolute());
        assert!(m.modified_at > 1_700_000_000);
        assert_eq!(m.vocab.as_deref(), Some(""), "the file names no tokenizer");
    }

    #[test]
    fn the_chat_template_says_what_thinking_can_be_set() {
        // Excerpts of the real templates.
        let qwen3 = "{%- if enable_thinking is defined and enable_thinking is false %}";
        let gpt_oss = "{%- if reasoning_effort is defined %}Reasoning: {{ reasoning_effort }}";
        assert_eq!(Thinking::from_template(qwen3), Thinking::Switch);
        assert_eq!(Thinking::from_template(gpt_oss), Thinking::Levels);
        assert_eq!(
            Thinking::from_template("{{ messages[0].content }}"),
            Thinking::None
        );
        // A file without a template has nothing to set.
        let dir = TestDir::new();
        let path = dir.path().join("plain.gguf");
        fs::write(&path, gguf_bytes(None)).unwrap();
        assert_eq!(inspect(&path).unwrap().thinking, Some(Thinking::None));
    }

    #[test]
    fn a_model_without_a_name_is_named_after_its_file() {
        let dir = TestDir::new();
        let path = dir.path().join("mystery-7b.gguf");
        fs::write(&path, gguf_bytes(None)).unwrap();
        assert_eq!(inspect(&path).unwrap().name, "mystery-7b");
    }

    #[test]
    fn any_part_stands_for_the_whole_model() {
        let dir = TestDir::new();
        let part = |n: u32| dir.path().join(gguf::part_name("big-Q4_K_M", n, 2));
        let bytes = gguf_bytes(None);
        fs::write(part(2), &bytes).unwrap();
        let missing = inspect(&part(2));
        assert!(
            matches!(&missing, Err(ImportError::PartMissing(p)) if p.ends_with("big-Q4_K_M-00001-of-00002.gguf")),
            "{missing:?}"
        );
        assert!(model_size(&part(1)).is_err());
        fs::write(part(1), &bytes).unwrap();
        let m = inspect(&part(2)).unwrap();
        assert!(
            m.path.ends_with("big-Q4_K_M-00001-of-00002.gguf"),
            "{}",
            m.path
        );
        assert_eq!(m.name, "big-Q4_K_M");
        assert_eq!(m.size_bytes, 2 * bytes.len() as u64);
        assert_eq!(model_size(Path::new(&m.path)).unwrap(), m.size_bytes);
        // A part that is cut short is refused like a whole file.
        fs::write(part(2), &bytes[..bytes.len() - 1]).unwrap();
        assert!(matches!(
            inspect(&part(1)),
            Err(ImportError::NotAModel { .. })
        ));
    }

    #[test]
    fn a_partial_file_is_refused() {
        let dir = TestDir::new();
        let path = dir.path().join("partial.gguf");
        let bytes = gguf_bytes(Some("Tiny"));
        fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
        assert!(matches!(
            inspect(&path),
            Err(ImportError::NotAModel {
                error: gguf::Error::Incomplete { .. },
                ..
            })
        ));
    }

    #[test]
    fn other_files_are_refused_with_a_reason() {
        let dir = TestDir::new();
        let text = dir.path().join("notes.gguf");
        fs::write(&text, "hello").unwrap();
        assert!(matches!(inspect(&text), Err(ImportError::NotAModel { .. })));
        assert!(matches!(
            inspect(&dir.path().join("missing.gguf")),
            Err(ImportError::NotFound(_))
        ));
        assert!(matches!(inspect(dir.path()), Err(ImportError::NotAFile(_))));
    }

    /// Imports a real model file into a fresh database:
    /// `LITEBRISK_TEST_GGUF=<path> cargo test -p store -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a model file"]
    fn imports_a_real_model() {
        let path = std::env::var_os("LITEBRISK_TEST_GGUF").expect("LITEBRISK_TEST_GGUF");
        let dir = TestDir::new();
        let db = crate::Db::open(&dir.path().join("app.sqlite3")).unwrap();
        let new = inspect(Path::new(&path)).unwrap();
        println!("{new:?}");
        assert!(
            new.vocab
                .as_deref()
                .is_some_and(|v| v.starts_with("gpt2/qwen2/151936/"))
        );
        let added = crate::test_dir::block_on(db.add_model(new)).unwrap();
        assert!(matches!(added, crate::Added::New(_)));
    }

    #[test]
    fn verbatim_prefixes_are_dropped_from_drive_paths_only() {
        assert_eq!(
            plain_path(r"\\?\C:\m\a.gguf".into()),
            PathBuf::from(r"C:\m\a.gguf")
        );
        assert_eq!(
            plain_path(r"\\?\UNC\server\share\a.gguf".into()),
            PathBuf::from(r"\\?\UNC\server\share\a.gguf")
        );
        let long = format!(r"\\?\C:\{}", "a".repeat(300));
        assert_eq!(plain_path(long.clone().into()), PathBuf::from(long));
    }
}
