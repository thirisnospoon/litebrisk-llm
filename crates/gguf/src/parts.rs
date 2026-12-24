//! Models split into several files (docs/adr/0025-models-in-parts-and-search-that-fits.md):
//! `name-00001-of-00003.gguf` and its siblings, as llama.cpp names and looks for them.

use std::path::{Path, PathBuf};

/// More parts than this is not a model anyone can run; the count comes from a file name.
pub const MAX_PARTS: u32 = 100;
const EXTENSION: &str = ".gguf";
const OF: &str = "-of-";
const DIGITS: usize = 5;

/// One file of a model split into several.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Part<'a> {
    /// The name the parts share.
    pub stem: &'a str,
    /// From 1 to `of`.
    pub number: u32,
    pub of: u32,
}

impl<'a> Part<'a> {
    /// The part `name` is, or `None` for a file that is a whole model.
    pub fn parse(name: &'a str) -> Option<Self> {
        let (rest, of) = number_at_end(name.strip_suffix(EXTENSION)?)?;
        let (rest, number) = number_at_end(rest.strip_suffix(OF)?)?;
        let stem = rest.strip_suffix('-').filter(|s| !s.is_empty())?;
        (number >= 1 && number <= of && of <= MAX_PARTS).then_some(Self { stem, number, of })
    }

    /// The names of all the parts, the first one first.
    pub fn names(self) -> impl Iterator<Item = String> + use<'a> {
        (1..=self.of).map(move |n| part_name(self.stem, n, self.of))
    }
}

pub fn part_name(stem: &str, number: u32, of: u32) -> String {
    format!("{stem}-{number:05}{OF}{of:05}{EXTENSION}")
}

fn number_at_end(text: &str) -> Option<(&str, u32)> {
    let (rest, digits) = text.split_at_checked(text.len().checked_sub(DIGITS)?)?;
    digits
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| Some((rest, digits.parse().ok()?)))?
}

/// Every file of the model `path` belongs to, the first part first; `path` alone when the
/// model is one file.
pub fn model_files(path: &Path) -> Vec<PathBuf> {
    match path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(Part::parse)
    {
        Some(part) => part.names().map(|n| path.with_file_name(n)).collect(),
        None => vec![path.to_path_buf()],
    }
}

/// Whether `path`, inside a repository, names a file that does nothing alone: a helper for
/// speculative decoding, or an adapter (LoRA) that changes another model.
pub fn is_addon_name(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let mut segments = lower.rsplit('/');
    let name = segments.next().unwrap_or_default();
    let mut words = name.split(['-', '_', '.']);
    let helper = |word: &str| word.starts_with("dflash") || word == "eagle3";
    ["mtp-", "draft-"].iter().any(|p| name.starts_with(p))
        || words.clone().any(helper)
        // A model with an adapter merged into it is whole.
        || (words.any(|w| w == "lora") && !name.contains("merge"))
        || segments.any(|folder| matches!(folder, "mtp" | "draft" | "lora"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_names_the_others() {
        let part = Part::parse("m-Q4_K_M-00002-of-00003.gguf").unwrap();
        assert_eq!((part.stem, part.number, part.of), ("m-Q4_K_M", 2, 3));
        let names: Vec<_> = part.names().collect();
        assert_eq!(names[0], "m-Q4_K_M-00001-of-00003.gguf");
        assert_eq!(names[2], "m-Q4_K_M-00003-of-00003.gguf");
        assert_eq!(
            model_files(Path::new(r"C:\m\a-00002-of-00002.gguf")),
            [
                Path::new(r"C:\m\a-00001-of-00002.gguf"),
                Path::new(r"C:\m\a-00002-of-00002.gguf")
            ]
        );
        assert_eq!(
            model_files(Path::new("whole.gguf")),
            [Path::new("whole.gguf")]
        );
    }

    #[test]
    fn other_names_are_not_parts() {
        for name in [
            "m.gguf",
            "-00001-of-00002.gguf",
            "m-00000-of-00002.gguf",
            "m-00003-of-00002.gguf",
            "m-00001-of-99999.gguf",
            "m-0001-of-0002.gguf",
            "m-00001-of-00002.bin",
            "m00001-of-00002.gguf",
            "ё0001-of-00002.gguf",
            "of-00002.gguf",
        ] {
            assert_eq!(Part::parse(name), None, "{name}");
        }
    }

    #[test]
    fn addons_are_told_from_models() {
        for addon in [
            "MTP/mtp-Qwen4-35B-A3B-Q8_0.gguf",
            "MTP/anything.gguf",
            "dflash-Qwen4-35B-A3B-Q4_K_M.gguf",
            "Ternary-Bonsai-2-9B-DFlash2-Q8_0.gguf",
            "Qwen4-35B-A3B-Uncensored-Repair-LoRA.gguf",
        ] {
            assert!(is_addon_name(addon), "{addon}");
        }
        for model in [
            "Qwen3.6-35B-A3B-MTP-Q4_K_M.gguf",
            "Q4/overdraft-7B.gguf",
            "soc-lora-merged-Q8_0.gguf",
            "Flora-7B-Q4_K_M.gguf",
        ] {
            assert!(!is_addon_name(model), "{model}");
        }
    }
}
