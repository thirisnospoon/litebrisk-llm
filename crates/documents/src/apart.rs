//! Reading in a process of its own: the app starts its own executable with [`CHILD_ARG`],
//! sends it the file through stdin and reads the text from its stdout.
//!
//! The answer is one line, `text <pages or -> <pages without text>` or `refused <why>`, and
//! after the first of them the text.

use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use platform::job::Job;

use crate::{Document, MAX_FILE, MAX_TEXT, ReadError, Refusal, read};

/// The argument that makes the app's executable read one document and exit.
pub const CHILD_ARG: &str = "--read-document";
/// How long a file may take.
pub const READ_TIMEOUT: Duration = Duration::from_secs(30);

const MEMORY_LIMIT: usize = 1 << 30;
const MAX_HEADER: usize = 64;
/// How often a reading that goes on checks whether it is still wanted.
const CHECK_EVERY: Duration = Duration::from_millis(50);

const REFUSALS: [(Refusal, &str); 7] = [
    (Refusal::Unsupported, "unsupported"),
    (Refusal::OldOffice, "old-office"),
    (Refusal::Password, "password"),
    (Refusal::Empty, "empty"),
    (Refusal::Scanned, "scanned"),
    (Refusal::TooLong, "too-long"),
    (Refusal::Damaged, "damaged"),
];

/// What the executable does when it was started with [`CHILD_ARG`]. Returns its exit code.
pub fn child_main() -> i32 {
    // The default ends in an abort, which Windows may report with the memory, and so with the
    // document, inside.
    std::panic::set_hook(Box::new(|_| std::process::exit(2)));
    let mut bytes = Vec::new();
    if io::stdin()
        .lock()
        .take(MAX_FILE)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return 1;
    }
    let answer = read(&bytes);
    let mut out = io::stdout().lock();
    let written = out
        .write_all(header(&answer).as_bytes())
        .and_then(|()| match &answer {
            Ok(document) => out.write_all(document.text.as_bytes()),
            Err(_) => Ok(()),
        })
        .and_then(|()| out.flush());
    i32::from(written.is_err())
}

fn header(answer: &Result<Document, Refusal>) -> String {
    match answer {
        Ok(document) => {
            let pages = document.pages.map_or("-".to_owned(), |n| n.to_string());
            format!("text {pages} {}\n", document.pages_without_text)
        }
        Err(refusal) => {
            let code = REFUSALS
                .iter()
                .find(|(r, _)| r == refusal)
                .map_or("", |(_, code)| code);
            format!("refused {code}\n")
        }
    }
}

/// What the child said, or `None` when it is not an answer.
fn parse(answer: &[u8]) -> Option<Result<Document, Refusal>> {
    let end = answer.iter().take(MAX_HEADER).position(|b| *b == b'\n')?;
    let header = std::str::from_utf8(&answer[..end]).ok()?;
    let mut words = header.split(' ');
    match (words.next()?, words.next()?, words.next()) {
        ("text", pages, Some(without_text)) => {
            let text = std::str::from_utf8(&answer[end + 1..]).ok()?;
            if text.len() > MAX_TEXT {
                return Some(Err(Refusal::TooLong));
            }
            Some(Ok(Document {
                text: text.to_owned(),
                pages: match pages {
                    "-" => None,
                    n => Some(n.parse().ok()?),
                },
                pages_without_text: without_text.parse().ok()?,
            }))
        }
        ("refused", code, None) => REFUSALS
            .iter()
            .find(|(_, c)| *c == code)
            .map(|(refusal, _)| Err(*refusal)),
        _ => None,
    }
}

/// Reads the file `bytes` is in a new process of `exe`, the app's own executable. Blocks until
/// it is done, `timeout` passes or `cancelled` says so; the process ends with the call.
pub fn read_apart(
    exe: &Path,
    bytes: Vec<u8>,
    timeout: Duration,
    cancelled: impl Fn() -> bool,
) -> Result<Document, ReadError> {
    let mut command = Command::new(exe);
    command
        .arg(CHILD_ARG)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // Windows itself needs this one to load system libraries; nothing else is passed on.
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", root);
    }
    let job = Job::limited(MEMORY_LIMIT).map_err(ReadError::Start)?;
    let mut child = job.spawn(&mut command).map_err(ReadError::Start)?;
    let no_pipe = || ReadError::Start(io::Error::other("no pipe to the reader"));
    let mut stdin = child.stdin.take().ok_or_else(no_pipe)?;
    let stdout = child.stdout.take().ok_or_else(no_pipe)?;
    // Both threads end when the job does: the pipes close with the process.
    std::thread::Builder::new()
        .name("document-in".into())
        .spawn(move || {
            // A child that stopped reading has said why, or its exit code does.
            let _ = stdin.write_all(&bytes);
        })
        .map_err(ReadError::Start)?;
    let (done, finished) = mpsc::channel();
    std::thread::Builder::new()
        .name("document-out".into())
        .spawn(move || {
            let mut answer = Vec::new();
            let read = stdout
                .take((MAX_HEADER + MAX_TEXT + 1) as u64)
                .read_to_end(&mut answer);
            // The pipe is closed here, so a child that says more than allowed ends too.
            let status = child.wait();
            let _ = done.send(read.and(status).map(|status| (status.success(), answer)));
        })
        .map_err(ReadError::Start)?;
    let deadline = Instant::now() + timeout;
    let answer = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match finished.recv_timeout(left.min(CHECK_EVERY)) {
            Ok(answer) => break answer,
            Err(RecvTimeoutError::Disconnected) => return Err(ReadError::Stopped),
            Err(RecvTimeoutError::Timeout) if cancelled() => return Err(ReadError::Cancelled),
            Err(RecvTimeoutError::Timeout) if left.is_zero() => return Err(ReadError::TimedOut),
            Err(RecvTimeoutError::Timeout) => {}
        }
    };
    match answer {
        Ok((true, answer)) => parse(&answer)
            .ok_or(ReadError::Stopped)?
            .map_err(ReadError::Refused),
        _ => Err(ReadError::Stopped),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(answer: &Result<Document, Refusal>) -> Option<Result<Document, Refusal>> {
        let mut bytes = header(answer).into_bytes();
        if let Ok(document) = answer {
            bytes.extend(document.text.as_bytes());
        }
        parse(&bytes)
    }

    #[test]
    fn answers_survive_the_pipe() {
        for pages in [None, Some(12)] {
            let document = Document {
                text: "refused x\n\u{457}\n".into(),
                pages,
                pages_without_text: 3,
            };
            assert_eq!(sent(&Ok(document.clone())), Some(Ok(document)));
        }
        for (refusal, _) in REFUSALS {
            assert_eq!(sent(&Err(refusal)), Some(Err(refusal)));
        }
    }

    #[test]
    fn anything_else_is_not_an_answer() {
        for bytes in [
            &b""[..],
            b"text - 0",
            b"text x 0\nabc",
            b"text - 0\n\xFF",
            b"refused \n",
            b"refused because\n",
            b"thread panicked\n",
        ] {
            assert_eq!(parse(bytes), None, "{bytes:?}");
        }
        let mut long = b"text - 0\n".to_vec();
        long.resize(long.len() + MAX_TEXT + 1, b'a');
        assert_eq!(parse(&long), Some(Err(Refusal::TooLong)));
    }
}
