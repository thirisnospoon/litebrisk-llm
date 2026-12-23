//! Requests to the app's own child processes on the loopback address (ADR 0002). This is not
//! network access in the sense of ADR 0007: nothing leaves the computer, so Work offline and
//! the host list do not apply. The address is always 127.0.0.1; callers only pick the port.

use std::future::Future;
use std::time::Duration;

use reqwest::{StatusCode, header};

use crate::lines::{LineError, read_lines, truncate};
use crate::{Cancel, Net};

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
    #[error("llama.cpp is not answering")]
    Unreachable,
    #[error("llama.cpp answered {status}: {body}")]
    Status { status: u16, body: String },
    #[error("llama.cpp sent nothing for {} seconds", .0.as_secs())]
    Stalled(Duration),
    #[error("llama.cpp sent a line longer than 1 MB")]
    LineTooLong,
    #[error("llama.cpp's answer is longer than {} MB", .0 / (1024 * 1024))]
    AnswerTooLong(usize),
    #[error("the connection to llama.cpp broke: {0}")]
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
        let idle = post.idle;
        self.local_post(post, cancel, move |mut response| async move {
            read_lines(&mut response, idle, &mut on_line)
                .await
                .map_err(|e| match e {
                    LineError::Stalled => LocalError::Stalled(idle),
                    LineError::TooLong => LocalError::LineTooLong,
                    LineError::Broken(e) => LocalError::Broken(e),
                })
        })
    }

    /// Sends `post` and returns the whole answer, at most `max` bytes of it: for answers
    /// that come as one piece of JSON, which may be one long line. Cancelling closes the
    /// connection.
    pub fn local_answer(
        &self,
        post: LocalPost,
        max: usize,
        cancel: &Cancel,
    ) -> impl Future<Output = Result<Vec<u8>, LocalError>> + use<> {
        let idle = post.idle;
        self.local_post(post, cancel, move |mut response| async move {
            let mut answer = Vec::new();
            while let Some(chunk) = tokio::time::timeout(idle, response.chunk())
                .await
                .map_err(|_| LocalError::Stalled(idle))?
                .map_err(|e| LocalError::Broken(e.without_url().to_string()))?
            {
                if answer.len() + chunk.len() > max {
                    return Err(LocalError::AnswerTooLong(max));
                }
                answer.extend_from_slice(&chunk);
            }
            Ok(answer)
        })
    }

    /// Sends `post` and gives an answer with status 200 to `read`.
    fn local_post<T, R, F>(
        &self,
        post: LocalPost,
        cancel: &Cancel,
        read: R,
    ) -> impl Future<Output = Result<T, LocalError>> + use<T, R, F>
    where
        T: Send + 'static,
        R: FnOnce(reqwest::Response) -> F + Send + 'static,
        F: Future<Output = Result<T, LocalError>> + Send,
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
                    let response = tokio::time::timeout(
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
                    read(response).await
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

#[cfg(test)]
mod tests;
