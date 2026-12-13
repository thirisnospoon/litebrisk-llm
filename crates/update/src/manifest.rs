//! The signed update manifest (ADR 0011): what a release's zip and every file in it must
//! be, signed with an ed25519 key whose public half is compiled into the app.
//!
//! The file is JSON, `{ "signed": "<body>", "key": "<hex>", "signature": "<hex>" }`. The
//! signature covers [`CONTEXT`] followed by the UTF-8 bytes of `signed`, so the bytes are
//! checked before anything in them is parsed and no canonical JSON is needed. `key` only
//! says which key signed; the verifier tries each key it trusts. The body:
//!
//! ```json
//! { "format": 1, "product": "litebrisk-llm", "version": "0.2.0", "platform": "windows-x64",
//!   "notes": "Markdown",
//!   "zip": { "name": "litebrisk-llm-0.2.0-windows-x64.zip", "size": 4200000, "sha256": "<hex>" },
//!   "files": [ { "path": "litebrisk-llm-0.2.0-windows-x64/litebrisk-llm.exe", "size": 11000000, "sha256": "<hex>" } ] }
//! ```
//!
//! A key file, kept outside the repository, is the 32-byte seed as 64 hex digits.

use std::path::Path;

use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// What the signed bytes start with, so a signature made with this key for anything else
/// never passes as a manifest's.
pub const CONTEXT: &[u8] = b"litebrisk-llm-update-manifest-v1\n";
const FORMAT: u64 = 1;
pub const PRODUCT: &str = "litebrisk-llm";
/// A manifest lists a handful of files; anything near this is not one.
pub const MAX_BYTES: usize = 1024 * 1024;
/// The release notes shown before an update, in bytes.
const MAX_NOTES: usize = 64 * 1024;
/// More files than a release will have.
pub const MAX_FILES: usize = 64;

/// One file of the zip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Relative to the zip's root, `/` between folders.
    pub path: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

/// A manifest whose signature was verified, or one about to be signed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// `0.2.0`, no `v`.
    pub version: String,
    /// `windows-x64`.
    pub platform: String,
    /// The release notes, Markdown.
    pub notes: String,
    pub zip_name: String,
    pub zip_size: u64,
    pub zip_sha256: [u8; 32],
    pub files: Vec<FileEntry>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ManifestError {
    #[error("the update information is not valid")]
    Malformed,
    #[error("the update is not signed with a key this copy trusts")]
    BadSignature,
    #[error("this copy has no key to check updates with")]
    NoKeys,
    #[error("the update information is of a newer format; download the release by hand")]
    UnknownFormat,
    #[error("the update information is not for this program")]
    WrongProduct,
    #[error("the update information has a bad {0}")]
    Bad(&'static str),
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

/// 32 bytes written as 64 hex digits: a key or a SHA-256.
pub fn bytes32(text: &str) -> Option<[u8; 32]> {
    unhex(text)?.try_into().ok()
}

pub fn sha256_file(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher)?;
    Ok(hasher.finalize().into())
}

/// Whether `name` is a plain file or folder name: no separators, nothing Windows reads as
/// a device, a stream or a trailing dot.
pub fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && name != "."
        && name != ".."
        && !name.ends_with(['.', ' '])
        && !name.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
}

/// Whether `path` is relative, of plain names, `/` between them.
pub fn safe_path(path: &str) -> bool {
    !path.is_empty() && path.split('/').count() <= 8 && path.split('/').all(safe_name)
}

fn keypair(seed: &[u8; 32]) -> Result<Ed25519KeyPair, ManifestError> {
    Ed25519KeyPair::from_seed_unchecked(seed).map_err(|_| ManifestError::Malformed)
}

/// The public key of a secret seed, as hex.
pub fn public_key_of(seed: &[u8; 32]) -> String {
    keypair(seed).map_or_else(|_| String::new(), |pair| hex(pair.public_key().as_ref()))
}

/// A new secret seed from the system's random source.
pub fn new_seed() -> std::io::Result<[u8; 32]> {
    let mut seed = [0u8; 32];
    platform::secret::random(&mut seed)?;
    Ok(seed)
}

impl Manifest {
    fn body(&self) -> String {
        let files: Vec<Value> = self
            .files
            .iter()
            .map(|f| json!({ "path": f.path, "size": f.size, "sha256": hex(&f.sha256) }))
            .collect();
        json!({
            "format": FORMAT,
            "product": PRODUCT,
            "version": self.version,
            "platform": self.platform,
            "notes": self.notes,
            "zip": { "name": self.zip_name, "size": self.zip_size, "sha256": hex(&self.zip_sha256) },
            "files": files,
        })
        .to_string()
    }

    /// The manifest file, signed with `seed`.
    pub fn sign(&self, seed: &[u8; 32]) -> Result<String, ManifestError> {
        let pair = keypair(seed)?;
        let body = self.body();
        let mut message = CONTEXT.to_vec();
        message.extend_from_slice(body.as_bytes());
        let signature = pair.sign(&message);
        let file = json!({
            "signed": body,
            "key": hex(pair.public_key().as_ref()),
            "signature": hex(signature.as_ref()),
        });
        Ok(format!("{file:#}\n"))
    }

    /// The manifest in `file`, if its signature verifies with one of `keys`. Nothing in the
    /// body is read before that.
    pub fn verify(file: &[u8], keys: &[[u8; 32]]) -> Result<Self, ManifestError> {
        if keys.is_empty() {
            return Err(ManifestError::NoKeys);
        }
        if file.len() > MAX_BYTES {
            return Err(ManifestError::Malformed);
        }
        let outer: Value = serde_json::from_slice(file).map_err(|_| ManifestError::Malformed)?;
        let body = outer.get("signed").and_then(Value::as_str);
        let signature = outer
            .get("signature")
            .and_then(Value::as_str)
            .and_then(unhex);
        let (Some(body), Some(signature)) = (body, signature) else {
            return Err(ManifestError::Malformed);
        };
        let mut message = CONTEXT.to_vec();
        message.extend_from_slice(body.as_bytes());
        let trusted = keys.iter().any(|key| {
            UnparsedPublicKey::new(&ED25519, key)
                .verify(&message, &signature)
                .is_ok()
        });
        if !trusted {
            return Err(ManifestError::BadSignature);
        }
        Self::parse(body)
    }

    fn parse(body: &str) -> Result<Self, ManifestError> {
        let v: Value = serde_json::from_str(body).map_err(|_| ManifestError::Malformed)?;
        if v.get("format").and_then(Value::as_u64) != Some(FORMAT) {
            return Err(ManifestError::UnknownFormat);
        }
        if v.get("product").and_then(Value::as_str) != Some(PRODUCT) {
            return Err(ManifestError::WrongProduct);
        }
        let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_owned);
        let version = text(&v, "version")
            .filter(|s| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_graphic()))
            .ok_or(ManifestError::Bad("version"))?;
        let platform = text(&v, "platform")
            .filter(|s| !s.is_empty())
            .ok_or(ManifestError::Bad("platform"))?;
        let notes = text(&v, "notes").unwrap_or_default();
        if notes.len() > MAX_NOTES {
            return Err(ManifestError::Bad("notes"));
        }
        let zip = v.get("zip").ok_or(ManifestError::Bad("zip"))?;
        let zip_name = text(zip, "name")
            .filter(|n| safe_name(n) && n.ends_with(".zip"))
            .ok_or(ManifestError::Bad("zip name"))?;
        let zip_size = zip
            .get("size")
            .and_then(Value::as_u64)
            .filter(|s| *s > 0)
            .ok_or(ManifestError::Bad("zip size"))?;
        let zip_sha256 = text(zip, "sha256")
            .and_then(|h| bytes32(&h))
            .ok_or(ManifestError::Bad("zip checksum"))?;
        let list = v
            .get("files")
            .and_then(Value::as_array)
            .filter(|l| !l.is_empty() && l.len() <= MAX_FILES)
            .ok_or(ManifestError::Bad("file list"))?;
        let mut files = Vec::with_capacity(list.len());
        for entry in list {
            let path = text(entry, "path")
                .filter(|p| safe_path(p))
                .ok_or(ManifestError::Bad("file path"))?;
            if files
                .iter()
                .any(|f: &FileEntry| f.path.eq_ignore_ascii_case(&path))
            {
                return Err(ManifestError::Bad("file list"));
            }
            let size = entry
                .get("size")
                .and_then(Value::as_u64)
                .ok_or(ManifestError::Bad("file size"))?;
            let sha256 = text(entry, "sha256")
                .and_then(|h| bytes32(&h))
                .ok_or(ManifestError::Bad("file checksum"))?;
            files.push(FileEntry { path, size, sha256 });
        }
        Ok(Self {
            version,
            platform,
            notes,
            zip_name,
            zip_size,
            zip_sha256,
            files,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn sample(version: &str) -> Manifest {
        Manifest {
            version: version.into(),
            platform: "windows-x64".into(),
            notes: "- Faster.".into(),
            zip_name: format!("litebrisk-llm-{version}-windows-x64.zip"),
            zip_size: 10,
            zip_sha256: [1; 32],
            files: vec![FileEntry {
                path: format!("litebrisk-llm-{version}-windows-x64/litebrisk-llm.exe"),
                size: 5,
                sha256: [2; 32],
            }],
        }
    }

    fn key(seed: &[u8; 32]) -> [u8; 32] {
        bytes32(&public_key_of(seed)).unwrap()
    }

    #[test]
    fn a_signed_manifest_verifies_and_reads_back() {
        let seed = [7; 32];
        let file = sample("0.2.0").sign(&seed).unwrap();
        let back = Manifest::verify(file.as_bytes(), &[[9; 32], key(&seed)]).unwrap();
        assert_eq!(back, sample("0.2.0"));
    }

    #[test]
    fn any_change_or_another_key_fails() {
        let seed = [7; 32];
        let file = sample("0.2.0").sign(&seed).unwrap();
        assert_eq!(
            Manifest::verify(file.as_bytes(), &[key(&[8; 32])]),
            Err(ManifestError::BadSignature)
        );
        assert_eq!(
            Manifest::verify(file.as_bytes(), &[]),
            Err(ManifestError::NoKeys)
        );
        let tampered = file.replace("0.2.0", "0.9.0");
        assert_eq!(
            Manifest::verify(tampered.as_bytes(), &[key(&seed)]),
            Err(ManifestError::BadSignature)
        );
        assert_eq!(
            Manifest::verify(b"not json", &[key(&seed)]),
            Err(ManifestError::Malformed)
        );
    }

    #[test]
    fn a_signed_body_is_still_checked() {
        let seed = [7; 32];
        let mut bad = sample("0.2.0");
        bad.files[0].path = "../evil.exe".into();
        let file = bad.sign(&seed).unwrap();
        assert_eq!(
            Manifest::verify(file.as_bytes(), &[key(&seed)]),
            Err(ManifestError::Bad("file path"))
        );
        let mut bad = sample("0.2.0");
        bad.zip_name = r"..\x.zip".into();
        let file = bad.sign(&seed).unwrap();
        assert_eq!(
            Manifest::verify(file.as_bytes(), &[key(&seed)]),
            Err(ManifestError::Bad("zip name"))
        );
    }

    #[test]
    fn names_and_paths_are_plain() {
        for good in ["litebrisk-llm.exe", "README.md", "a b"] {
            assert!(safe_name(good), "{good}");
        }
        for bad in ["", ".", "..", "a/b", r"a\b", "c:", "con.", "x ", "a\u{0}"] {
            assert!(!safe_name(bad), "{bad:?}");
        }
        assert!(safe_path("top/litebrisk-llm.exe"));
        assert!(!safe_path("/top"));
        assert!(!safe_path("top//x"));
        assert!(!safe_path("top/../x"));
    }
}
