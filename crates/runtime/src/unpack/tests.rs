use std::io::Write;

use super::*;
use crate::Backend;

pub(crate) const TEST_ARCHIVE: Archive = Archive {
    url: "http://127.0.0.1/test.zip",
    size: 0,
    sha256: [0; 32],
    files: &["llama-server.exe", "ggml.dll"],
};

pub(crate) const TEST: Package = Package {
    build: "b1",
    backend: Backend::Cpu,
    archives: &[TEST_ARCHIVE],
    unpacked: 0,
};

const TWO: Package = Package {
    build: "b1",
    backend: Backend::Cuda,
    archives: &[
        TEST_ARCHIVE,
        Archive {
            url: "http://127.0.0.1/libs.zip",
            size: 0,
            sha256: [0; 32],
            files: &["cudart.dll"],
        },
    ],
    unpacked: 0,
};

pub(crate) struct Dir(pub(crate) PathBuf);

impl Dir {
    pub(crate) fn new(name: &str) -> Self {
        let path = std::env::temp_dir()
            .join("litebrisk-runtime-tests")
            .join(format!("{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A zip of `(name, bytes)` entries, stored or deflated.
pub(crate) fn zip_bytes(entries: &[(&str, &[u8])], deflate: bool) -> Vec<u8> {
    let mut out = io::Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(&mut out);
    let method = if deflate {
        zip::CompressionMethod::Deflated
    } else {
        zip::CompressionMethod::Stored
    };
    let options = zip::write::SimpleFileOptions::default().compression_method(method);
    for (name, bytes) in entries {
        zip.start_file(*name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    out.into_inner()
}

fn unpack_bytes(dir: &Dir, bytes: &[u8]) -> Result<PathBuf, UnpackError> {
    let archive = dir.0.join("a.zip");
    fs::write(&archive, bytes).unwrap();
    let runtimes = dir.0.join("runtimes");
    fs::create_dir_all(&runtimes).unwrap();
    unpack(&[archive], &TEST, &runtimes)
}

#[test]
fn a_package_of_two_archives_unpacks_into_one_folder() {
    let dir = Dir::new("two");
    let first = dir.0.join("a.zip");
    let second = dir.0.join("b.zip");
    fs::write(
        &first,
        zip_bytes(&[("llama-server.exe", b"s"), ("ggml.dll", b"g")], true),
    )
    .unwrap();
    fs::write(
        &second,
        zip_bytes(&[("cudart.dll", b"c"), ("extra.dll", b"x")], true),
    )
    .unwrap();
    let runtimes = dir.0.join("runtimes");
    fs::create_dir_all(&runtimes).unwrap();
    let target = unpack(&[first.clone(), second], &TWO, &runtimes).unwrap();
    assert_eq!(fs::read(target.join("cudart.dll")).unwrap(), b"c");
    assert_eq!(fs::read(target.join("ggml.dll")).unwrap(), b"g");
    assert!(!target.join("extra.dll").exists());

    // An archive missing, or the second one lacking its file, installs nothing.
    let dir = Dir::new("two-broken");
    let runtimes = dir.0.join("runtimes");
    fs::create_dir_all(&runtimes).unwrap();
    assert!(unpack(std::slice::from_ref(&first), &TWO, &runtimes).is_err());
    let empty = dir.0.join("c.zip");
    fs::write(&empty, zip_bytes(&[("other.dll", b"o")], true)).unwrap();
    assert!(matches!(
        unpack(&[first, empty], &TWO, &runtimes),
        Err(UnpackError::Missing("cudart.dll"))
    ));
    assert_eq!(runtimes_entries(&dir), Vec::<String>::new());
}

fn runtimes_entries(dir: &Dir) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir.0.join("runtimes"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn unpacks_only_the_listed_files() {
    let dir = Dir::new("listed");
    let zip = zip_bytes(
        &[
            ("llama-server.exe", b"server"),
            ("llama-cli.exe", b"not wanted"),
            ("ggml.dll", &[7; 5000]),
        ],
        true,
    );
    let target = unpack_bytes(&dir, &zip).unwrap();
    assert_eq!(target, dir.0.join("runtimes").join("b1-cpu"));
    assert_eq!(
        fs::read(target.join("llama-server.exe")).unwrap(),
        b"server"
    );
    assert_eq!(fs::read(target.join("ggml.dll")).unwrap(), [7; 5000]);
    assert!(!target.join("llama-cli.exe").exists());
    assert_eq!(runtimes_entries(&dir), ["b1-cpu"]);
}

#[test]
fn a_missing_file_leaves_nothing_behind() {
    let dir = Dir::new("missing");
    let zip = zip_bytes(&[("llama-server.exe", b"server")], false);
    assert!(matches!(
        unpack_bytes(&dir, &zip),
        Err(UnpackError::Missing("ggml.dll"))
    ));
    assert!(runtimes_entries(&dir).is_empty());
}

#[test]
fn names_with_paths_are_never_written() {
    let dir = Dir::new("paths");
    let zip = zip_bytes(
        &[
            ("../llama-server.exe", b"escape"),
            ("sub/ggml.dll", b"nested"),
            ("C:/ggml.dll", b"drive"),
        ],
        false,
    );
    assert!(matches!(
        unpack_bytes(&dir, &zip),
        Err(UnpackError::Missing(_))
    ));
    assert!(!dir.0.join("llama-server.exe").exists());
    assert!(runtimes_entries(&dir).is_empty());
}

#[test]
fn a_corrupt_file_is_refused() {
    let dir = Dir::new("crc");
    let mut zip = zip_bytes(
        &[("llama-server.exe", b"server bytes"), ("ggml.dll", b"g")],
        false,
    );
    let at = zip.windows(12).position(|w| w == b"server bytes").unwrap();
    zip[at] ^= 0x20;
    assert!(matches!(
        unpack_bytes(&dir, &zip),
        Err(UnpackError::Unexpected(_))
    ));
    assert!(runtimes_entries(&dir).is_empty());
}

#[test]
fn too_many_entries_are_refused() {
    let dir = Dir::new("many");
    let names: Vec<String> = (0..=MAX_ENTRIES).map(|i| format!("f{i}")).collect();
    let entries: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
    assert!(matches!(
        unpack_bytes(&dir, &zip_bytes(&entries, false)),
        Err(UnpackError::Unexpected(_))
    ));
}

#[test]
fn not_a_zip_is_refused() {
    let dir = Dir::new("junk");
    assert!(matches!(
        unpack_bytes(&dir, b"<html>rate limited</html>"),
        Err(UnpackError::Unreadable(_))
    ));
}

#[test]
fn leftovers_of_a_crashed_install_are_cleared() {
    let dir = Dir::new("leftovers");
    let runtimes = dir.0.join("runtimes");
    fs::create_dir_all(runtimes.join(".b1-cpu.999.tmp")).unwrap();
    fs::create_dir_all(runtimes.join("b0-cpu")).unwrap();
    let zip = zip_bytes(&[("llama-server.exe", b"s"), ("ggml.dll", b"g")], true);
    unpack_bytes(&dir, &zip).unwrap();
    assert_eq!(runtimes_entries(&dir), ["b0-cpu", "b1-cpu"]);
}

/// Unpacks the real archives:
/// `LITEBRISK_TEST_ARCHIVE_DIR=<folder with both zips> cargo test -p runtime -- --ignored`.
#[test]
#[ignore = "needs the llama.cpp archives"]
fn unpacks_the_real_archives() {
    let folder =
        std::env::var_os("LITEBRISK_TEST_ARCHIVE_DIR").expect("LITEBRISK_TEST_ARCHIVE_DIR");
    for package in [&crate::CPU, &crate::VULKAN, &crate::CUDA] {
        let dir = Dir::new(&format!("real-{}", package.backend));
        let archives: Vec<PathBuf> = package
            .archives
            .iter()
            .map(|a| Path::new(&folder).join(a.name()))
            .collect();
        if archives.iter().any(|a| !a.is_file()) {
            println!("skipping {}: archives not in the folder", package.backend);
            continue;
        }
        let target = unpack(&archives, package, &dir.0).unwrap();
        let total: u64 = package
            .files()
            .map(|f| fs::metadata(target.join(f)).unwrap().len())
            .sum();
        assert_eq!(total, package.unpacked, "{}", package.backend);
    }
}
