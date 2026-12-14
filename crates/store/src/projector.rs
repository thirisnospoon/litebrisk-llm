//! Finding the projector that lets a model read images: a file next to the model
//! (docs/adr/0014-images-in-chats.md).

use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};

/// A folder can hold anything; this many entries are looked at, no more.
const MAX_ENTRIES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projector {
    pub path: PathBuf,
    pub size: u64,
}

/// The projector for the model at `model`, if its folder has one that fits it. Reads
/// headers only; call it off the UI thread.
pub fn find_projector(model: &Path) -> Option<Projector> {
    let width = read_header(model)?.0.embedding_length();
    let folder = model.parent()?;
    let mut found: Vec<(u8, u64, String, Projector)> = Vec::new();
    for entry in fs::read_dir(folder).ok()?.take(MAX_ENTRIES) {
        let Ok(entry) = entry else {
            continue;
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !gguf::is_projector_name(name) {
            continue;
        }
        let path = entry.path();
        let Some((header, size)) = read_header(&path) else {
            continue;
        };
        let Some(projects_to) = header.vision_projector() else {
            continue;
        };
        if let (Some(width), Some(projects_to)) = (width, projects_to)
            && width != projects_to
        {
            continue;
        }
        found.push((
            gguf::projector_preference(name),
            size,
            name.to_owned(),
            Projector { path, size },
        ));
    }
    found
        .into_iter()
        .min_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)))
        .map(|(.., projector)| projector)
}

/// The header of a complete GGUF file, and the file's size.
fn read_header(path: &Path) -> Option<(gguf::Header, u64)> {
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let header = gguf::Header::read(BufReader::new(file)).ok()?;
    header.check_len(meta.len()).ok()?;
    Some((header, meta.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    enum V<'a> {
        S(&'a str),
        U(u32),
        B(bool),
    }

    fn gguf(metadata: &[(&str, V<'_>)]) -> Vec<u8> {
        let mut b = Vec::new();
        let s = |b: &mut Vec<u8>, s: &str| {
            b.extend((s.len() as u64).to_le_bytes());
            b.extend(s.as_bytes());
        };
        b.extend(b"GGUF");
        b.extend(3u32.to_le_bytes());
        b.extend(1u64.to_le_bytes());
        b.extend((metadata.len() as u64).to_le_bytes());
        for (key, value) in metadata {
            s(&mut b, key);
            match value {
                V::S(text) => {
                    b.extend(8u32.to_le_bytes());
                    s(&mut b, text);
                }
                V::U(n) => {
                    b.extend(4u32.to_le_bytes());
                    b.extend(n.to_le_bytes());
                }
                V::B(v) => {
                    b.extend(7u32.to_le_bytes());
                    b.push(u8::from(*v));
                }
            }
        }
        s(&mut b, "w");
        b.extend(1u32.to_le_bytes());
        b.extend(8u64.to_le_bytes());
        b.extend(0u32.to_le_bytes());
        b.extend(0u64.to_le_bytes());
        b.resize(b.len().next_multiple_of(32) + 32, 0);
        b
    }

    fn model(width: u32) -> Vec<u8> {
        gguf(&[
            ("general.architecture", V::S("llama")),
            ("llama.embedding_length", V::U(width)),
        ])
    }

    fn projector(width: u32) -> Vec<u8> {
        gguf(&[
            ("general.architecture", V::S("clip")),
            ("clip.has_vision_encoder", V::B(true)),
            ("clip.vision.projection_dim", V::U(width)),
        ])
    }

    #[test]
    fn the_projector_next_to_a_model_is_found_when_it_fits() {
        let dir = TestDir::new();
        let m = dir.path().join("model-Q4_K_M.gguf");
        fs::write(&m, model(576)).unwrap();
        assert_eq!(find_projector(&m), None);

        // Another model's projector does not fit this one.
        fs::write(dir.path().join("mmproj-other-F16.gguf"), projector(2048)).unwrap();
        assert_eq!(find_projector(&m), None);

        fs::write(dir.path().join("mmproj-Q8_0.gguf"), projector(576)).unwrap();
        fs::write(dir.path().join("mmproj-F16.gguf"), projector(576)).unwrap();
        let found = find_projector(&m).unwrap();
        assert_eq!(found.path, dir.path().join("mmproj-F16.gguf"));
        assert_eq!(found.size, fs::metadata(&found.path).unwrap().len());
    }

    #[test]
    fn files_that_only_look_like_projectors_are_passed_over() {
        let dir = TestDir::new();
        let m = dir.path().join("model.gguf");
        fs::write(&m, model(576)).unwrap();
        // A model named like a projector, a broken file, and a cut-off projector.
        fs::write(dir.path().join("mmproj-a.gguf"), model(576)).unwrap();
        fs::write(dir.path().join("mmproj-b.gguf"), b"GGUF junk").unwrap();
        let p = projector(576);
        fs::write(dir.path().join("mmproj-c.gguf"), &p[..p.len() - 1]).unwrap();
        assert_eq!(find_projector(&m), None);
        // A model that cannot be read has no projector.
        assert_eq!(find_projector(&dir.path().join("missing.gguf")), None);
    }
}
