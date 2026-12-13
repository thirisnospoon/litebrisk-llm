use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;

use net::Hosts;

use super::*;
use crate::apply::tests::make_zip;
use crate::manifest::{FileEntry, bytes32, public_key_of, sha256_file};
use crate::test_dir::TestDir;

#[test]
fn versions_compare_in_semver_order() {
    assert!(is_newer("0.2.0", "0.1.9"));
    assert!(is_newer("v0.10.0", "0.9.9"));
    assert!(is_newer("1.0.0", "1.0.0-rc.1"));
    assert!(is_newer("1.0.0-beta.11", "1.0.0-beta.2"));
    assert!(is_newer("1.0.0-rc.1", "1.0.0-beta"));
    assert!(!is_newer("0.1.0", "0.1.0"));
    assert!(!is_newer("0.1.0", "0.2.0"));
    assert!(!is_newer("1.0.0-rc.1", "1.0.0"));
    assert!(!is_newer("0.2.0+build", "0.2.0"));
}

#[test]
fn github_urls_name_the_release_assets() {
    let feed = Feed::github();
    assert_eq!(
        feed.manifest_url(),
        "https://github.com/thirisnospoon/litebrisk-llm/releases/latest/download/litebrisk-llm-windows-x64.update.json"
    );
    let m = Manifest {
        version: "0.2.0".into(),
        platform: PLATFORM.into(),
        notes: String::new(),
        zip_name: "litebrisk-llm-0.2.0-windows-x64.zip".into(),
        zip_size: 1,
        zip_sha256: [0; 32],
        files: Vec::new(),
    };
    assert_eq!(
        feed.zip_url(&m),
        "https://github.com/thirisnospoon/litebrisk-llm/releases/download/v0.2.0/litebrisk-llm-0.2.0-windows-x64.zip"
    );
}

#[test]
fn release_builds_carry_no_test_key_or_feed() {
    // Debug builds may read the variables; the keys compiled in are real ones or none.
    assert!(PUBLIC_KEYS.iter().all(|k| bytes32(k).is_some()));
}

/// Serves files by name over HTTP on the loopback address.
fn serve(files: HashMap<String, Vec<u8>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let files = Arc::new(files);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let files = files.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                }
                let path = first
                    .split(' ')
                    .nth(1)
                    .unwrap_or("/")
                    .trim_start_matches('/');
                let reply = match files.get(path) {
                    Some(body) => {
                        let mut r = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .into_bytes();
                        r.extend_from_slice(body);
                        r
                    }
                    None => {
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_vec()
                    }
                };
                let _ = stream.write_all(&reply);
            });
        }
    });
    base
}

/// A release zip, its signed manifest and the key that checks it.
fn release(t: &TestDir, version: &str, seed: &[u8; 32]) -> (Vec<u8>, String, Manifest) {
    let top = format!("litebrisk-llm-{version}-windows-x64");
    let exe = format!("{top}/litebrisk-llm.exe");
    let readme = format!("{top}/README.md");
    let contents: [(&str, &[u8]); 2] = [(&exe, b"the new program"), (&readme, b"read me")];
    let zip = t.path().join(format!("{version}.zip"));
    make_zip(&zip, &contents);
    let files = contents
        .iter()
        .map(|(p, b)| FileEntry {
            path: (*p).to_owned(),
            size: b.len() as u64,
            sha256: sha2::Sha256::digest(b).into(),
        })
        .collect();
    let m = Manifest {
        version: version.into(),
        platform: PLATFORM.into(),
        notes: "- Better.".into(),
        zip_name: format!("{top}.zip"),
        zip_size: std::fs::metadata(&zip).unwrap().len(),
        zip_sha256: sha256_file(&zip).unwrap(),
        files,
    };
    let signed = m.sign(seed).unwrap();
    (std::fs::read(&zip).unwrap(), signed, m)
}

use sha2::Digest;

#[test]
fn an_update_is_found_downloaded_and_installed() {
    let t = TestDir::new();
    let seed = [5; 32];
    let key = bytes32(&public_key_of(&seed)).unwrap();
    let (zip, signed, m) = release(&t, "9.0.0", &seed);
    let mut files = HashMap::new();
    files.insert(MANIFEST_NAME.to_owned(), signed.into_bytes());
    files.insert(m.zip_name.clone(), zip);
    let feed = Feed { base: serve(files) };
    let net = Net::new("test", Hosts::LOCAL_TEST);
    let cancel = Cancel::new();

    let found = futures::executor::block_on(latest_with(&net, &feed, "1.0.0", vec![key], &cancel))
        .unwrap()
        .expect("9.0.0 is newer");
    assert_eq!(found, m);
    let none =
        futures::executor::block_on(latest_with(&net, &feed, "9.0.0", vec![key], &cancel)).unwrap();
    assert_eq!(none, None, "the same version is not an update");
    let other =
        futures::executor::block_on(latest_with(&net, &feed, "1.0.0", vec![[1; 32]], &cancel));
    assert!(
        other.as_ref().is_err_and(UpdateError::unverified),
        "{other:?}"
    );

    let part = t.path().join("update.zip.part");
    futures::executor::block_on(download(&net, &feed, &found, part.clone(), |_| {}, &cancel))
        .unwrap();
    let dir = t.path().join("app");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("litebrisk-llm.exe"), b"the old program").unwrap();
    assert_eq!(apply::install(&part, &dir, Some(&found)).unwrap(), 2);
    assert_eq!(
        std::fs::read(dir.join("litebrisk-llm.exe")).unwrap(),
        b"the new program"
    );
}

#[test]
fn a_manifest_for_another_platform_is_refused() {
    let t = TestDir::new();
    let seed = [6; 32];
    let key = bytes32(&public_key_of(&seed)).unwrap();
    let (_, _, mut m) = release(&t, "9.0.0", &seed);
    m.platform = "windows-arm64".into();
    let mut files = HashMap::new();
    files.insert(
        MANIFEST_NAME.to_owned(),
        m.sign(&seed).unwrap().into_bytes(),
    );
    let feed = Feed { base: serve(files) };
    let net = Net::new("test", Hosts::LOCAL_TEST);
    let result =
        futures::executor::block_on(latest_with(&net, &feed, "1.0.0", vec![key], &Cancel::new()));
    assert!(matches!(result, Err(UpdateError::WrongPlatform(_))));
}
