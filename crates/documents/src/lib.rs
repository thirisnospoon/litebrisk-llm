//! Documents attached to chats (docs/adr/0024-documents-in-chats.md): what kind of file it
//! is, by its content, and the text in it.
//!
//! [`read`] runs parsers on a file from anywhere, so the app calls it only through
//! [`read_apart`], in a process that may crash, stall or run out of memory.
//!
//! [`write_docx`] goes the other way: it makes a Word file of a chat.

mod apart;
mod docx;
mod pdf;
mod word;

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub use apart::{CHILD_ARG, READ_TIMEOUT, child_main, read_apart};
pub use word::{Section, Text, write_docx};

/// The largest file that is read.
pub const MAX_FILE: u64 = 50_000_000;
/// The most text a document may have, in bytes of UTF-8.
pub const MAX_TEXT: usize = 4_000_000;

/// What was read from a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub text: String,
    /// How many pages it has, for a file that knows.
    pub pages: Option<u32>,
    /// Pages that are only a picture, so none of what they say is in `text`.
    pub pages_without_text: u32,
}

/// Why a file has no text to give.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("not a text, PDF or Word file")]
    Unsupported,
    #[error("an old or password-protected Office file")]
    OldOffice,
    #[error("protected with a password")]
    Password,
    #[error("the file is empty")]
    Empty,
    #[error("its pages are pictures, with no text in them")]
    Scanned,
    #[error("more than {} MB of text", MAX_TEXT / 1_000_000)]
    TooLong,
    #[error("the file is damaged")]
    Damaged,
}

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("{0}")]
    File(io::Error),
    #[error("larger than {} MB", MAX_FILE / 1_000_000)]
    TooLarge,
    #[error("{0}")]
    Refused(Refusal),
    #[error("the reader could not be started: {0}")]
    Start(io::Error),
    #[error("reading took too long")]
    TimedOut,
    /// It crashed or ran out of its memory.
    #[error("the reader stopped")]
    Stopped,
    #[error("cancelled")]
    Cancelled,
}

/// The bytes of the file at `path`, if it is not too large.
pub fn read_file(path: &Path) -> Result<Vec<u8>, ReadError> {
    let file = File::open(path).map_err(ReadError::File)?;
    let size = file.metadata().map_err(ReadError::File)?.len();
    if size > MAX_FILE {
        return Err(ReadError::TooLarge);
    }
    let mut bytes = Vec::with_capacity(size as usize);
    // The file may grow while it is read.
    file.take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(ReadError::File)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(ReadError::TooLarge);
    }
    Ok(bytes)
}

/// The text of the file `bytes` is.
fn read(bytes: &[u8]) -> Result<Document, Refusal> {
    const OLD_OFFICE: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    let document = if bytes.starts_with(b"%PDF-") {
        pdf::read(bytes)?
    } else if bytes.starts_with(b"PK\x03\x04") {
        plain(docx::read(bytes)?)
    } else if bytes.starts_with(OLD_OFFICE) {
        return Err(Refusal::OldOffice);
    } else {
        plain(
            decode(bytes)
                .ok_or(Refusal::Unsupported)?
                .replace("\r\n", "\n"),
        )
    };
    if document.text.len() > MAX_TEXT {
        return Err(Refusal::TooLong);
    }
    if document.text.trim().is_empty() {
        return Err(Refusal::Empty);
    }
    Ok(document)
}

fn plain(text: String) -> Document {
    Document {
        text,
        pages: None,
        pages_without_text: 0,
    }
}

/// UTF-8, or UTF-16 that says so. A NUL character means a binary file.
fn decode(bytes: &[u8]) -> Option<String> {
    let utf16 = |bytes: &[u8], unit: fn([u8; 2]) -> u16| {
        let (pairs, rest) = bytes.as_chunks::<2>();
        if !rest.is_empty() {
            return None;
        }
        char::decode_utf16(pairs.iter().map(|pair| unit(*pair)))
            .collect::<Result<String, _>>()
            .ok()
    };
    let text = match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes)?,
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes)?,
        [0xEF, 0xBB, 0xBF, rest @ ..] => std::str::from_utf8(rest).ok()?.to_owned(),
        _ => std::str::from_utf8(bytes).ok()?.to_owned(),
    };
    (!text.contains('\0')).then_some(text)
}

/// `text` without the characters a parser may leave that mean nothing in a chat, spaces at
/// the ends of lines and runs of empty lines: they cost context and say nothing.
fn tidy(text: &str) -> String {
    let mut tidied = String::with_capacity(text.len());
    let mut empty = 0;
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            empty += 1;
            continue;
        }
        if !tidied.is_empty() {
            tidied.push_str(if empty > 0 { "\n\n" } else { "\n" });
        }
        empty = 0;
        tidied.extend(line.chars().filter(|c| *c == '\t' || !c.is_control()));
    }
    tidied
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_known_by_its_content() {
        let text = "fn main() {}\n// \u{456}\n";
        assert_eq!(read(text.as_bytes()).unwrap().text, text);
        let marked = ["\u{feff}", text].concat();
        assert_eq!(read(marked.as_bytes()).unwrap().text, text);

        let le: Vec<u8> = marked.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(read(&le).unwrap().text, text);
        let be: Vec<u8> = marked.encode_utf16().flat_map(u16::to_be_bytes).collect();
        assert_eq!(read(&be).unwrap().text, text);
        assert_eq!(read(b"a\r\nb").unwrap().text, "a\nb");
        assert_eq!(read(&le[..le.len() - 1]), Err(Refusal::Unsupported));
        // Half of a pair.
        assert_eq!(read(&[0xFF, 0xFE, 0x00, 0xD8]), Err(Refusal::Unsupported));
    }

    #[test]
    fn other_files_are_refused_with_a_reason() {
        assert_eq!(read(b"MZ\x90\0\x03\0"), Err(Refusal::Unsupported));
        assert_eq!(read(b"plain\0text"), Err(Refusal::Unsupported));
        // Russian in Windows-1251.
        assert_eq!(read(b"\xCF\xF0\xE8\xE2\xE5\xF2"), Err(Refusal::Unsupported));
        assert_eq!(
            read(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1rest"),
            Err(Refusal::OldOffice)
        );
        assert_eq!(read(b""), Err(Refusal::Empty));
        assert_eq!(read(b" \r\n"), Err(Refusal::Empty));
        assert_eq!(read(b"%PDF-1.7\nnothing"), Err(Refusal::Damaged));
        assert_eq!(read(b"PK\x03\x04nothing"), Err(Refusal::Damaged));
    }

    #[test]
    fn the_text_has_a_limit() {
        assert!(read(&vec![b'a'; MAX_TEXT]).is_ok());
        assert_eq!(read(&vec![b'a'; MAX_TEXT + 1]), Err(Refusal::TooLong));
    }

    #[test]
    fn empty_lines_and_control_characters_are_dropped() {
        assert_eq!(
            tidy("\n\n A  \r\nb\u{0}\tc\u{7}\n \n\n\nd\n\n"),
            " A\nb\tc\n\nd"
        );
        assert_eq!(tidy(" \n\n"), "");
    }

    #[test]
    fn a_file_that_is_missing_or_too_large_is_an_error() {
        let dir = std::env::temp_dir().join(format!("documents-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(matches!(
            read_file(&dir.join("missing.txt")),
            Err(ReadError::File(_))
        ));
        assert!(matches!(read_file(&dir), Err(ReadError::File(_))));
        let large = dir.join("large.txt");
        File::create(&large).unwrap().set_len(MAX_FILE + 1).unwrap();
        assert!(matches!(read_file(&large), Err(ReadError::TooLarge)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
