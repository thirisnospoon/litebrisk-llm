//! Requests to the app's own child processes on the loopback address (ADR 0002). This is not
//! network access in the sense of ADR 0007: nothing leaves the computer, so Work offline and
//! the host list do not apply. The address is always 127.0.0.1; callers only pick the port.

use std::future::Future;
use std::time::Duration;

use reqwest::{StatusCode, header};

use crate::{Cancel, Net};

/// A streamed line longer than this is not one the runtime sends.
const MAX_LINE: usize = 1024 * 1024;
/// How much of an error answer is kept for the message.
const MAX_ERROR_BODY: usize = 4096;

/// A JSON request to `http://127.0.0.1:<port><path>`, authorized by `bearer`.
#[derive(Debug, Clone)]
pub struct LocalPost {
    pub port: u16,
    pub path: &'static str,
    pub bearer: String,
    pub body: Vec<u8>,
    /// The request fails if no data arrives for this long.
    pub idle: Duration,
}

#[derive(Debug, thiserror::Error)]
pub enum LocalError {
    #[error("{0}")]
    Unavailable(String),
    #[error("the runtime is not answering")]
    Unreachable,
    #[error("the runtime answered {status}: {body}")]
    Status { status: u16, body: String },
    #[error("the runtime sent nothing for {} seconds", .0.as_secs())]
    Stalled(Duration),
    #[error("the runtime sent a line longer than 1 MB")]
    LineTooLong,
    #[error("the connection to the runtime broke: {0}")]
    Broken(String),
    #[error("cancelled")]
    Cancelled,
}

impl Net {
    /// The status of `GET http://127.0.0.1:<port><path>`, or an error if nothing answers
    /// within `timeout`.
    pub fn local_status(
        &self,
        port: u16,
        path: &'static str,
        timeout: Duration,
    ) -> impl Future<Output = Result<u16, LocalError>> + use<> {
        let started = self.started().map(|s| (s.runtime.clone(), s.local.clone()));
        async move {
            let (runtime, client) = started.map_err(LocalError::Unavailable)?;
            let request = client
                .get(format!("http://127.0.0.1:{port}{path}"))
                .timeout(timeout);
            let (reply, answer) = futures_channel::oneshot::channel();
            runtime.spawn(async move {
                let result = request
                    .send()
                    .await
                    .map(|r| r.status().as_u16())
                    .map_err(|_| LocalError::Unreachable);
                let _ = reply.send(result);
            });
            answer
                .await
                .map_err(|_| LocalError::Unavailable("the network thread stopped".into()))?
        }
    }

    /// Sends `post` and hands each line of the answer to `on_line`, which returns `false` to
    /// stop reading. Cancelling closes the connection, which is how the runtime learns to
    /// stop.
    pub fn local_stream<L>(
        &self,
        post: LocalPost,
        mut on_line: L,
        cancel: &Cancel,
    ) -> impl Future<Output = Result<(), LocalError>> + use<L>
    where
        L: FnMut(&[u8]) -> bool + Send + 'static,
    {
        let LocalPost {
            port,
            path,
            bearer,
            body,
            idle,
        } = post;
        let started = self.started().map(|s| (s.runtime.clone(), s.local.clone()));
        let mut cancelled = cancel.0.subscribe();
        async move {
            let (runtime, client) = started.map_err(LocalError::Unavailable)?;
            let (reply, answer) = futures_channel::oneshot::channel();
            runtime.spawn(async move {
                let work = async {
                    let mut response = tokio::time::timeout(
                        idle,
                        client
                            .post(format!("http://127.0.0.1:{port}{path}"))
                            .bearer_auth(bearer)
                            .header(header::CONTENT_TYPE, "application/json")
                            .body(body)
                            .send(),
                    )
                    .await
                    .map_err(|_| LocalError::Stalled(idle))?
                    .map_err(|_| LocalError::Unreachable)?;
                    let status = response.status();
                    if status != StatusCode::OK {
                        let text = response.text().await.unwrap_or_default();
                        let body = truncate(&text, MAX_ERROR_BODY).to_owned();
                        return Err(LocalError::Status {
                            status: status.as_u16(),
                            body,
                        });
                    }
                    let mut pending = Vec::new();
                    loop {
                        let chunk = tokio::time::timeout(idle, response.chunk())
                            .await
                            .map_err(|_| LocalError::Stalled(idle))?
                            .map_err(|e| LocalError::Broken(e.to_string()))?;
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
                            return Err(LocalError::LineTooLong);
                        }
                    }
                    if !pending.is_empty() {
                        on_line(&pending);
                    }
                    Ok(())
                };
                let result = tokio::select! {
                    result = work => result,
                    _ = cancelled.wait_for(|c| *c) => Err(LocalError::Cancelled),
                };
                let _ = reply.send(result);
            });
            answer
                .await
                .map_err(|_| LocalError::Unavailable("the network thread stopped".into()))?
        }
    }
}

/// At most `max` bytes of `text`, cut at a character boundary.
fn truncate(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests;
