//! Reading a streamed answer line by line, with limits.

use std::time::Duration;

/// A streamed line longer than this is not one a chat server sends.
pub(crate) const MAX_LINE: usize = 1024 * 1024;

pub(crate) enum LineError {
    Stalled,
    TooLong,
    Broken(String),
}

/// Hands each line of `response` to `on_line`, without its line ending, until the answer
/// ends or `on_line` returns `false`. Fails if nothing arrives for `idle`.
pub(crate) async fn read_lines(
    response: &mut reqwest::Response,
    idle: Duration,
    on_line: &mut impl FnMut(&[u8]) -> bool,
) -> Result<(), LineError> {
    let mut pending = Vec::new();
    loop {
        let chunk = tokio::time::timeout(idle, response.chunk())
            .await
            .map_err(|_| LineError::Stalled)?
            .map_err(|e| LineError::Broken(e.without_url().to_string()))?;
        let Some(chunk) = chunk else { break };
        pending.extend_from_slice(&chunk);
        while let Some(end) = pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            let line = line.strip_suffix(b"\n").unwrap_or(&line);
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if !on_line(line) {
                return Ok(());
            }
        }
        if pending.len() > MAX_LINE {
            return Err(LineError::TooLong);
        }
    }
    if !pending.is_empty() {
        on_line(&pending);
    }
    Ok(())
}

/// At most `max` bytes of `text`, cut at a character boundary.
pub(crate) fn truncate(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}
