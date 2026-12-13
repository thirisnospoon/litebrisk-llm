//! The release files (docs/adr/0011-installer-and-updates.md), in `dist/`:
//!
//! - `litebrisk-llm-<version>-windows-x64.zip`: the portable package, its files under one
//!   top folder, with the `portable` marker;
//! - `litebrisk-llm-<version>-setup.exe`: the setup with that zip appended;
//! - `litebrisk-llm-windows-x64.update.json`: the signed update manifest, when
//!   `LITEBRISK_LLM_UPDATE_KEY_FILE` names the key; without it the release cannot update
//!   copies in use, and the task says so;
//! - `SHA256SUMS`.
//!
//! `update-key new <file>` makes a signing key and prints the line for `PUBLIC_KEYS`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use update::manifest::{self, FileEntry, Manifest};

use crate::Failure;

const PRODUCT: &str = "litebrisk-llm";
const PLATFORM: &str = "windows-x64";
const KEY_VAR: &str = "LITEBRISK_LLM_UPDATE_KEY_FILE";
const PACKAGE_FILES: [&str; 4] = [
    "README.md",
    "LICENSE-MIT",
    "LICENSE-APACHE",
    "THIRD-PARTY-NOTICES.txt",
];
const PORTABLE_NOTE: &str = "This file keeps Litebrisk LLM portable: models, chats and \
settings are kept in the\r\n'Litebrisk LLM' folder next to litebrisk-llm.exe instead of \
%USERPROFILE%\\Litebrisk LLM.\r\nDelete this file to use %USERPROFILE%\\Litebrisk LLM.\r\n";

pub(crate) fn run(args: &[String]) -> Result<(), Failure> {
    let mut no_build = false;
    for arg in args {
        match arg.as_str() {
            "--no-build" => no_build = true,
            other => return Err(Failure::Usage(format!("dist: unknown argument `{other}`"))),
        }
    }
    let root = crate::root();
    let version = workspace_version(&root)?;
    if !no_build {
        build(&[
            "build",
            "--release",
            "--locked",
            "-p",
            PRODUCT,
            "-p",
            "setup",
        ])?;
    }
    let dist = root.join("dist");
    let release = root.join("target").join("release");
    let name = format!("{PRODUCT}-{version}-{PLATFORM}");
    let stage = dist.join(&name);
    if stage.exists() {
        std::fs::remove_dir_all(&stage).map_err(broken(&stage))?;
    }
    std::fs::create_dir_all(&stage).map_err(broken(&stage))?;
    copy(&release.join(format!("{PRODUCT}.exe")), &stage)?;
    for file in PACKAGE_FILES {
        copy(&root.join(file), &stage)?;
    }
    std::fs::write(stage.join("portable"), PORTABLE_NOTE).map_err(broken(&stage))?;

    let zip = dist.join(format!("{name}.zip"));
    let files = write_zip(&stage, &name, &zip)?;
    std::fs::remove_dir_all(&stage).map_err(broken(&stage))?;

    let setup = dist.join(format!("{PRODUCT}-{version}-setup.exe"));
    std::fs::copy(release.join(format!("{PRODUCT}-setup.exe")), &setup).map_err(broken(&setup))?;
    let xml = std::fs::read_to_string(root.join("crates/setup/setup.manifest"))
        .map_err(broken(&root.join("crates/setup/setup.manifest")))?;
    platform::install::set_manifest(&setup, &xml).map_err(broken(&setup))?;
    update::payload::append(&setup, &zip).map_err(broken(&setup))?;

    let mut outputs = vec![zip.clone(), setup];
    let manifest_file = dist.join(update::MANIFEST_NAME);
    let _ = std::fs::remove_file(&manifest_file);
    match std::env::var_os(KEY_VAR) {
        Some(key_file) => {
            let seed = read_key(Path::new(&key_file))?;
            let m = Manifest {
                version: version.clone(),
                platform: PLATFORM.into(),
                notes: notes(&root, &version),
                zip_name: format!("{name}.zip"),
                zip_size: std::fs::metadata(&zip).map_err(broken(&zip))?.len(),
                zip_sha256: manifest::sha256_file(&zip).map_err(broken(&zip))?,
                files,
            };
            let signed = m
                .sign(&seed)
                .map_err(|e| Failure::Broken(format!("cannot sign the manifest: {e}")))?;
            std::fs::write(&manifest_file, signed).map_err(broken(&manifest_file))?;
            outputs.push(manifest_file);
        }
        None => println!(
            "dist: {KEY_VAR} is not set, so no update manifest was made; copies in use will \
             not see this release"
        ),
    }

    let mut sums = String::new();
    for file in &outputs {
        let hash = manifest::sha256_file(file).map_err(broken(file))?;
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        sums.push_str(&format!("{}  {name}\n", manifest::hex(&hash)));
    }
    let sums_file = dist.join("SHA256SUMS");
    std::fs::write(&sums_file, sums).map_err(broken(&sums_file))?;
    outputs.push(sums_file);
    for file in outputs {
        let size = std::fs::metadata(&file).map_or(0, |m| m.len());
        println!("{:>9.1} MB  {}", size as f64 / 1_048_576.0, file.display());
    }
    Ok(())
}

/// `update-key new <file>`: a new key in `file`, which must not exist yet.
pub(crate) fn key(args: &[String]) -> Result<(), Failure> {
    let [verb, file] = args else {
        return Err(Failure::Usage("usage: update-key new <file>".into()));
    };
    if verb != "new" {
        return Err(Failure::Usage(format!(
            "update-key: unknown command `{verb}`"
        )));
    }
    let path = Path::new(file);
    let seed = manifest::new_seed().map_err(broken(path))?;
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(broken(path))?;
    out.write_all(format!("{}\n", manifest::hex(&seed)).as_bytes())
        .and_then(|()| out.sync_all())
        .map_err(broken(path))?;
    println!(
        "Wrote the key to {}. Keep it secret and back it up: without it no update can be \
         signed for copies in use.\nAdd its public half to PUBLIC_KEYS in \
         crates/update/src/lib.rs:\n    \"{}\",",
        path.display(),
        manifest::public_key_of(&seed)
    );
    Ok(())
}

fn read_key(path: &Path) -> Result<[u8; 32], Failure> {
    let text = std::fs::read_to_string(path).map_err(broken(path))?;
    manifest::bytes32(&text).ok_or_else(|| {
        Failure::Broken(format!(
            "{} does not hold a key (64 hex digits)",
            path.display()
        ))
    })
}

/// The changelog's section for `version`, for the update notice.
fn notes(root: &Path, version: &str) -> String {
    let text = std::fs::read_to_string(root.join("CHANGELOG.md")).unwrap_or_default();
    section(&text, version)
}

fn section(changelog: &str, version: &str) -> String {
    let mut lines = changelog.lines().skip_while(|l| {
        !(l.starts_with("## ")
            && l.trim_start_matches("## ")
                .trim_start_matches('[')
                .starts_with(version))
    });
    if lines.next().is_none() {
        return String::new();
    }
    lines
        .take_while(|l| !l.starts_with("## "))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

fn workspace_version(root: &Path) -> Result<String, Failure> {
    let toml = std::fs::read_to_string(root.join("Cargo.toml")).map_err(broken(root))?;
    toml.lines()
        .skip_while(|l| l.trim() != "[workspace.package]")
        .find_map(|l| {
            let v = l.strip_prefix("version")?.trim_start().strip_prefix('=')?;
            Some(v.trim().trim_matches('"').to_owned())
        })
        .ok_or_else(|| Failure::Broken("no version in [workspace.package]".into()))
}

fn build(args: &[&str]) -> Result<(), Failure> {
    let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(args)
        .status()
        .map_err(|e| Failure::Broken(format!("cannot run cargo: {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(Failure::Broken(format!("cargo {} failed", args.join(" "))))
    }
}

fn copy(file: &Path, into: &Path) -> Result<(), Failure> {
    let name = file.file_name().unwrap_or_default();
    std::fs::copy(file, into.join(name))
        .map(|_| ())
        .map_err(broken(file))
}

fn broken(path: &Path) -> impl FnOnce(std::io::Error) -> Failure + '_ {
    move |e| Failure::Broken(format!("{}: {e}", path.display()))
}

/// Zips the files of `dir` (one level, as the package is) under `top/`, returning what the
/// manifest signs for each.
fn write_zip(dir: &Path, top: &str, zip: &Path) -> Result<Vec<FileEntry>, Failure> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(broken(dir))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    paths.sort();
    let out = std::fs::File::create(zip).map_err(broken(zip))?;
    let mut writer = zip::ZipWriter::new(out);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(9));
    let mut entries = Vec::new();
    for path in paths {
        let name = format!(
            "{top}/{}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        let bytes = std::fs::read(&path).map_err(broken(&path))?;
        writer
            .start_file(name.as_str(), options)
            .and_then(|()| writer.write_all(&bytes).map_err(Into::into))
            .map_err(|e| Failure::Broken(format!("{name}: {e}")))?;
        entries.push(FileEntry {
            path: name,
            size: bytes.len() as u64,
            sha256: manifest::sha256_file(&path).map_err(broken(&path))?,
        });
    }
    writer
        .finish()
        .map_err(|e| Failure::Broken(format!("{}: {e}", zip.display())))?;
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_changelog_section_of_a_version_is_its_notes() {
        let log = "# Changelog\n\n## Unreleased\n\n- Next.\n\n## [0.2.0] - 2026-12-01\n\n### Added\n\n- A.\n\n## 0.1.0\n\n- Old.\n";
        assert_eq!(section(log, "0.2.0"), "### Added\n\n- A.");
        assert_eq!(section(log, "0.1.0"), "- Old.");
        assert_eq!(section(log, "0.3.0"), "");
    }
}
