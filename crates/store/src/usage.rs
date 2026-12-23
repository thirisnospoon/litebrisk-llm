//! What the parts of the data folder take on disk, for the Storage page.

use std::fs;
use std::io;
use std::path::Path;

use crate::DataFolder;

/// Deeper than anything the app writes.
const MAX_DEPTH: usize = 16;

/// Bytes per part of the data folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub models: u64,
    pub downloads: u64,
    pub runtimes: u64,
    pub images: u64,
    pub readings: u64,
    pub cache: u64,
    /// The database, the settings and whatever else is in the folder.
    pub rest: u64,
}

impl Usage {
    pub fn total(&self) -> u64 {
        self.models
            + self.downloads
            + self.runtimes
            + self.images
            + self.readings
            + self.cache
            + self.rest
    }
}

/// Measures the folder. Links are not followed, and a file that goes while this runs counts
/// as nothing: downloads and readings come and go on their own.
pub fn usage(folder: &DataFolder) -> io::Result<Usage> {
    let mut usage = Usage::default();
    for entry in fs::read_dir(folder.root())? {
        let entry = entry?;
        let path = entry.path();
        let size = size_of(&entry, 0);
        let part = if path == folder.models_dir() {
            &mut usage.models
        } else if path == folder.downloads_dir() {
            &mut usage.downloads
        } else if path == folder.runtimes_dir() {
            &mut usage.runtimes
        } else if path == folder.images_dir() {
            &mut usage.images
        } else if path == folder.readings_dir() {
            &mut usage.readings
        } else if path == folder.cache_dir() {
            &mut usage.cache
        } else {
            &mut usage.rest
        };
        *part += size;
    }
    Ok(usage)
}

fn size_of(entry: &fs::DirEntry, depth: usize) -> u64 {
    match entry.file_type() {
        Ok(kind) if kind.is_dir() && depth < MAX_DEPTH => size_in(&entry.path(), depth + 1),
        // Asked of the file: the folder's own record of it is out of date while a download is
        // written to it.
        Ok(kind) if kind.is_file() => fs::metadata(entry.path()).map_or(0, |m| m.len()),
        _ => 0,
    }
}

fn size_in(dir: &Path, depth: usize) -> u64 {
    fs::read_dir(dir).map_or(0, |entries| {
        entries.flatten().map(|e| size_of(&e, depth)).sum()
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::Environment;
    use crate::test_dir::TestDir;

    #[test]
    fn each_part_is_counted_once_and_the_rest_together() {
        let dir = TestDir::new();
        let folder = DataFolder::resolve(&Environment {
            override_dir: Some(dir.path().to_path_buf()),
            ..Environment::default()
        })
        .unwrap();
        let write = |path: std::path::PathBuf, size: usize| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![0; size]).unwrap();
        };
        write(folder.models_dir().join("author/repo/m.gguf"), 1000);
        write(folder.downloads_dir().join("m.part"), 0);
        let mut open = fs::File::options()
            .append(true)
            .open(folder.downloads_dir().join("m.part"))
            .unwrap();
        open.write_all(&[0; 200]).unwrap();
        write(folder.runtimes_dir().join("b1/llama.dll"), 30);
        write(folder.images_dir().join("a.jpg"), 4);
        write(folder.readings_dir().join("c1-m1.bin"), 5);
        write(folder.cache_dir().join("deep/er/h"), 6);
        write(folder.database_file(), 70);
        write(folder.settings_file(), 8);
        let usage = usage(&folder).unwrap();
        assert_eq!(
            usage,
            Usage {
                models: 1000,
                downloads: 200,
                runtimes: 30,
                images: 4,
                readings: 5,
                cache: 6,
                rest: 78,
            }
        );
        assert_eq!(usage.total(), 1323);
    }
}
