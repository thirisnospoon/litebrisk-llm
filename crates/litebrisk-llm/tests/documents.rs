//! The app's own executable reads documents when it is asked to (ADR 0024).

use std::path::Path;
use std::time::{Duration, Instant};

use documents::{MAX_TEXT, READ_TIMEOUT, ReadError, Refusal, read_apart};

const APP: &str = env!("CARGO_BIN_EXE_litebrisk-llm");

fn read(bytes: Vec<u8>) -> Result<documents::Document, ReadError> {
    read_apart(Path::new(APP), bytes, READ_TIMEOUT, || false)
}

#[test]
fn a_document_is_read_in_another_process() {
    let text = "Rent is 900 \u{20ac}.\n\u{456}\u{457}\n";
    assert_eq!(read(text.into()).unwrap().text, text);
    // More than a pipe holds at once.
    let long = "word ".repeat(MAX_TEXT / 5);
    assert_eq!(read(long.clone().into()).unwrap().text, long);
}

#[test]
fn a_refusal_comes_back_with_its_reason() {
    assert!(matches!(
        read(b"MZ\0\0".to_vec()),
        Err(ReadError::Refused(Refusal::Unsupported))
    ));
    assert!(matches!(
        read(vec![b'a'; MAX_TEXT + 1]),
        Err(ReadError::Refused(Refusal::TooLong))
    ));
}

/// XML nested deeper than any stack is.
#[test]
fn a_file_that_crashes_the_reader_is_only_not_read() {
    use std::io::Write as _;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file(
        "word/document.xml",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all("<a>".repeat(3_000_000).as_bytes()).unwrap();
    zip.write_all("</a>".repeat(3_000_000).as_bytes()).unwrap();
    let result = read(zip.finish().unwrap().into_inner());
    assert!(
        matches!(
            result,
            Err(ReadError::Stopped | ReadError::Refused(Refusal::Damaged))
        ),
        "{result:?}"
    );
}

#[test]
fn reading_ends_when_it_is_no_longer_wanted_or_takes_too_long() {
    let started = Instant::now();
    let bytes = || "word ".repeat(MAX_TEXT / 5).into_bytes();
    let stopped = read_apart(Path::new(APP), bytes(), Duration::ZERO, || true);
    assert!(matches!(stopped, Err(ReadError::Cancelled)));
    let late = read_apart(Path::new(APP), bytes(), Duration::ZERO, || false);
    assert!(matches!(late, Err(ReadError::TimedOut)));
    assert!(started.elapsed() < Duration::from_secs(10));
}
