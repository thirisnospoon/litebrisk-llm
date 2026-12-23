//! Names from Hugging Face become parts of URLs and of paths under `models\`, so each is
//! checked against a strict pattern first (ADR 0010).

use std::fmt;

const PART_MAX: usize = 96;
const PATH_MAX: usize = 1024;

/// `author/name`, each part made of letters, digits, `.`, `_` and `-`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepoId {
    author: String,
    name: String,
}

impl RepoId {
    pub fn parse(id: &str) -> Option<Self> {
        let (author, name) = id.split_once('/')?;
        (part_ok(author) && part_ok(name)).then(|| Self {
            author: author.to_owned(),
            name: name.to_owned(),
        })
    }

    pub fn author(&self) -> &str {
        &self.author
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Display for RepoId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.author, self.name)
    }
}

fn part_ok(part: &str) -> bool {
    !part.is_empty()
        && part.len() <= PART_MAX
        && part != "."
        && part != ".."
        && part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// A path inside a repository that may become a URL and a file name: segments as in
/// [`RepoId`], ending in `.gguf`.
pub(crate) fn file_path_ok(path: &str) -> bool {
    path.len() <= PATH_MAX
        && path.to_ascii_lowercase().ends_with(".gguf")
        && path.split('/').all(part_ok)
}

/// The last segment of a checked path.
pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `name-00001-of-00003.gguf`: one part of a model split into files.
pub(crate) fn is_split(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".gguf") else {
        return false;
    };
    let bytes = stem.as_bytes();
    // "-NNNNN-of-NNNNN" is 15 bytes.
    bytes.len() > 15 && {
        let tail = &bytes[bytes.len() - 15..];
        tail[0] == b'-'
            && tail[1..6].iter().all(u8::is_ascii_digit)
            && &tail[6..10] == b"-of-"
            && tail[10..].iter().all(u8::is_ascii_digit)
    }
}

/// The quantization named in a file name, such as `Q4_K_M` in `Qwen3-8B-Q4_K_M.gguf`.
pub fn quant(name: &str) -> Option<&str> {
    let stem = name
        .strip_suffix(".gguf")
        .or_else(|| name.strip_suffix(".GGUF"))?;
    let last = stem.rsplit(['-', '.']).next()?;
    let upper = last.to_ascii_uppercase();
    let known = ["Q", "IQ", "F16", "F32", "BF16", "MXFP4", "TQ"]
        .iter()
        .any(|p| upper.starts_with(p));
    let shaped = last.len() <= 12
        && last.bytes().any(|b| b.is_ascii_digit())
        && last.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    (known && shaped).then_some(last)
}

/// What a quantization means for the person choosing a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Rough,
    Balanced,
    High,
    Full,
}

impl Quality {
    pub fn name(self) -> &'static str {
        match self {
            Quality::Rough => "Rough",
            Quality::Balanced => "Balanced",
            Quality::High => "High quality",
            Quality::Full => "Full quality",
        }
    }

    pub fn means(self) -> &'static str {
        match self {
            Quality::Rough => "takes the least memory, but answers are noticeably worse",
            Quality::Balanced => "much smaller than the original and almost as good",
            Quality::High => "closer to the original, slower and larger",
            Quality::Full => "as good as the original, the slowest and largest",
        }
    }
}

/// The quality `quant` (as [`quant`] finds it) stands for, by the bits it keeps per weight.
pub fn quality(quant: &str) -> Option<Quality> {
    let bits: u32 = quant
        .trim_start_matches(|c: char| !c.is_ascii_digit())
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()?;
    match bits {
        1..=3 => Some(Quality::Rough),
        4 => Some(Quality::Balanced),
        5..=7 => Some(Quality::High),
        8..=32 => Some(Quality::Full),
        _ => None,
    }
}

/// The parameter count a repository's name gives, such as 27 billion for
/// `Qwen3.8-27B-GGUF` or 360 million for `SmolLM2-360M-GGUF`: a number standing alone between
/// separators and followed by `B` or `M`. The first one counts, so `35B-A3B` is the total,
/// not the active share. Version numbers (`Qwen3`) and quantizations (`Q4_K_M`) are not
/// sizes.
pub fn params_in_name(name: &str) -> Option<u64> {
    let bytes = name.as_bytes();
    let separator = |b: u8| matches!(b, b'-' | b'_' | b'.' | b' ');
    let mut start = 0;
    while start < bytes.len() {
        let starts_token = start == 0 || separator(bytes[start - 1]);
        if !starts_token || !bytes[start].is_ascii_digit() {
            start += 1;
            continue;
        }
        let mut end = start;
        while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
            end += 1;
        }
        let unit = bytes.get(end).map(u8::to_ascii_uppercase);
        let ends_token = bytes.get(end + 1).is_none_or(|b| separator(*b));
        let scale = match unit {
            Some(b'B') => 1e9,
            Some(b'M') => 1e6,
            _ => 0.0,
        };
        if scale > 0.0 && ends_token {
            let number: f64 = name.get(start..end)?.parse().ok()?;
            let count = number * scale;
            // Nothing called a model is smaller than ten million or larger than ten trillion.
            if (1e7..=1e13).contains(&count) {
                return Some(count as u64);
            }
        }
        start = end.max(start + 1);
    }
    None
}

/// A SHA-256 as 64 hex digits.
pub(crate) fn sha256(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, pair) in bytes.as_chunks::<2>().0.iter().enumerate() {
        let digit = |b: u8| (b as char).to_digit(16);
        out[i] = u8::try_from(digit(pair[0])? * 16 + digit(pair[1])?).ok()?;
    }
    Some(out)
}

/// Text for a URL query: letters, digits and `-._~` as they are, everything else as
/// `%XX` bytes of its UTF-8.
pub(crate) fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
