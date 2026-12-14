//! Requests to servers the user added (ADR 0016): the one place where a chat leaves the
//! computer. Only the URL the user typed is reached; redirects are not followed, and Work
//! offline refuses before connecting.

use std::future::Future;
use std::net::IpAddr;
use std::time::Duration;

use reqwest::{StatusCode, Url, header};

use crate::lines::{LineError, read_lines, truncate};
use crate::{Cancel, Net};

/// How much of an error answer is kept for the message.
const MAX_ERROR_BODY: usize = 4096;

#[derive(Debug, thiserror::Error)]
pub enum RemoteError {
    #[error("Work offline is on")]
    Offline,
    #[error("{0}")]
    Unavailable(String),
    #[error("the server could not be reached: {0}")]
    Unreachable(String),
    #[error("the server answered {status}: {body}")]
    Status { status: u16, body: String },
    #[error("the server sent nothing for {} seconds", .0.as_secs())]
    Stalled(Duration),
    #[error("the server sent a line longer than 1 MB")]
    LineTooLong,
    #[error("the server's answer is larger than expected")]
    TooLarge,
    #[error("the connection to the server broke: {0}")]
    Broken(String),
    #[error("cancelled")]
    Cancelled,
}

impl RemoteError {
    /// Whether the server refused the key.
    pub fn is_unauthorized(&self) -> bool {
        matches!(
            self,
            RemoteError::Status {
                status: 401 | 403,
                ..
            }
        )
    }
}

/// The base URL of an OpenAI-compatible server as the user typed it, checked: `https`
/// anywhere, plain `http` only to this computer or the local network by IP address or
/// `localhost`. A trailing slash is dropped, so `<base>/models` is the model list.
pub fn remote_base(text: &str) -> Result<Url, &'static str> {
    let mut url = Url::parse(text.trim()).map_err(|_| "That is not a web address.")?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Put the key in the Key field, not in the address.");
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("The address cannot have a ? or # part.");
    }
    let host = url.host_str().ok_or("The address has no host.")?;
    match url.scheme() {
        "https" => {}
        "http" if is_local(host) => {}
        "http" => {
            return Err(
                "Plain http is only for this computer or the local network by IP \
                        address. Use https for other servers.",
            );
        }
        _ => return Err("The address must start with https:// or http://."),
    }
    let path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&path);
    Ok(url)
}

/// `localhost`, or an IP address that is on this computer or a private network.
impl crate::Started {
    fn remote_client(&self, base: &Url) -> reqwest::Client {
        if base.host_str().is_some_and(is_local) {
            self.remote_lan.clone()
        } else {
            self.remote.clone()
        }
    }
}

fn is_local(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    match bare.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => {
            let first = ip.segments()[0];
            ip.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
        Err(_) => false,
    }
}

/// `<base>/<path>`, keeping the base's own path.
fn endpoint(base: &Url, path: &str) -> Url {
    let mut url = base.clone();
    let joined = format!("{}/{path}", base.path().trim_end_matches('/'));
    url.set_path(&joined);
    url
}

impl Net {
    /// `GET <base>/<path>` with the key, the answer whole, at most `max` bytes.
    pub fn remote_get(
        &self,
        base: &Url,
        path: &'static str,
        key: Option<String>,
        max: usize,
        timeout: Duration,
    ) -> impl Future<Output = Result<Vec<u8>, RemoteError>> + use<> {
        let url = endpoint(base, path);
        let offline = self.is_offline();
        let started = self
            .started()
            .map(|s| (s.runtime.clone(), s.remote_client(base)));
        async move {
            if offline {
                return Err(RemoteError::Offline);
            }
            let (runtime, client) = started.map_err(RemoteError::Unavailable)?;
            let (reply, answer) = futures_channel::oneshot::channel();
            runtime.spawn(async move {
                let work = async {
                    let mut request = client.get(url).timeout(timeout);
                    if let Some(key) = key {
                        request = request.bearer_auth(key);
                    }
                    let mut response = request
                        .send()
                        .await
                        .map_err(|e| RemoteError::Unreachable(reason(&e)))?;
                    check_status(&mut response).await?;
                    let mut body = Vec::new();
                    while let Some(chunk) = response
                        .chunk()
                        .await
                        .map_err(|e| RemoteError::Broken(reason(&e)))?
                    {
                        if body.len() + chunk.len() > max {
                            return Err(RemoteError::TooLarge);
                        }
                        body.extend_from_slice(&chunk);
                    }
                    Ok(body)
                };
                let _ = reply.send(work.await);
            });
            answer
                .await
                .map_err(|_| RemoteError::Unavailable("the network thread stopped".into()))?
        }
    }

    /// `POST <base>/<path>` with a JSON body and the key; each line of the answer goes to
    /// `on_line`, which returns `false` to stop. Cancelling closes the connection.
    #[expect(
        clippy::too_many_arguments,
        reason = "each is a separate part of the request; a struct would only rename them"
    )]
    pub fn remote_stream<L>(
        &self,
        base: &Url,
        path: &'static str,
        key: Option<String>,
        body: Vec<u8>,
        idle: Duration,
        mut on_line: L,
        cancel: &Cancel,
    ) -> impl Future<Output = Result<(), RemoteError>> + use<L>
    where
        L: FnMut(&[u8]) -> bool + Send + 'static,
    {
        let url = endpoint(base, path);
        let offline = self.is_offline();
        let started = self
            .started()
            .map(|s| (s.runtime.clone(), s.remote_client(base)));
        let mut cancelled = cancel.0.subscribe();
        async move {
            if offline {
                return Err(RemoteError::Offline);
            }
            let (runtime, client) = started.map_err(RemoteError::Unavailable)?;
            let (reply, answer) = futures_channel::oneshot::channel();
            runtime.spawn(async move {
                let work = async {
                    let mut request = client
                        .post(url)
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(body);
                    if let Some(key) = key {
                        request = request.bearer_auth(key);
                    }
                    let mut response = tokio::time::timeout(idle, request.send())
                        .await
                        .map_err(|_| RemoteError::Stalled(idle))?
                        .map_err(|e| RemoteError::Unreachable(reason(&e)))?;
                    check_status(&mut response).await?;
                    read_lines(&mut response, idle, &mut on_line)
                        .await
                        .map_err(|e| match e {
                            LineError::Stalled => RemoteError::Stalled(idle),
                            LineError::TooLong => RemoteError::LineTooLong,
                            LineError::Broken(e) => RemoteError::Broken(e),
                        })
                };
                let result = tokio::select! {
                    result = work => result,
                    _ = cancelled.wait_for(|c| *c) => Err(RemoteError::Cancelled),
                };
                let _ = reply.send(result);
            });
            answer
                .await
                .map_err(|_| RemoteError::Unavailable("the network thread stopped".into()))?
        }
    }
}

/// How long the body of an error answer may take.
const ERROR_BODY_TIME: std::time::Duration = std::time::Duration::from_secs(10);

async fn check_status(response: &mut reqwest::Response) -> Result<(), RemoteError> {
    let status = response.status();
    if status == StatusCode::OK {
        return Ok(());
    }
    // Only the start of the message, and only what comes in time: a server may send a
    // whole page, or the headers and then nothing.
    let mut body = Vec::new();
    let _ = tokio::time::timeout(ERROR_BODY_TIME, async {
        while let Ok(Some(chunk)) = response.chunk().await {
            body.extend_from_slice(&chunk);
            if body.len() >= MAX_ERROR_BODY {
                break;
            }
        }
    })
    .await;
    let text = String::from_utf8_lossy(&body);
    Err(RemoteError::Status {
        status: status.as_u16(),
        body: truncate(text.trim(), MAX_ERROR_BODY).to_owned(),
    })
}

/// What went wrong, without the URL: reqwest puts it in its messages.
fn reason(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "it did not answer in time".into()
    } else if error.is_connect() {
        "the connection was refused or the host was not found".into()
    } else if error.is_redirect() {
        "it answered with a redirect, which is not followed".into()
    } else if error.is_status() {
        "it answered with an error".into()
    } else {
        "the request failed".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_anywhere_and_plain_http_only_nearby_by_address() {
        for ok in [
            "https://api.example.com/v1",
            "https://api.example.com/v1/",
            "http://127.0.0.1:8080/v1",
            "http://localhost:1234/v1",
            "http://192.168.1.20:8080/v1",
            "http://10.0.0.5/v1",
            "http://172.20.0.1/v1",
            "http://[::1]:8080/v1",
            "http://[fd12::1]/v1",
        ] {
            assert!(remote_base(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://api.example.com/v1",
            "http://8.8.8.8/v1",
            "http://172.32.0.1/v1",
            "http://my-box.local/v1",
            "ftp://127.0.0.1/v1",
            "https://user:pass@api.example.com/v1",
            "https://api.example.com/v1?key=1",
            "api.example.com",
            "",
        ] {
            assert!(remote_base(bad).is_err(), "{bad}");
        }
        assert_eq!(
            remote_base(" https://api.example.com/v1/ ")
                .unwrap()
                .as_str(),
            "https://api.example.com/v1"
        );
    }

    #[test]
    fn endpoints_keep_the_base_path() {
        let base = remote_base("https://api.example.com/openai/v1").unwrap();
        assert_eq!(
            endpoint(&base, "chat/completions").as_str(),
            "https://api.example.com/openai/v1/chat/completions"
        );
        let root = remote_base("http://127.0.0.1:8080").unwrap();
        assert_eq!(
            endpoint(&root, "models").as_str(),
            "http://127.0.0.1:8080/models"
        );
    }

    #[test]
    fn work_offline_refuses_before_connecting() {
        let net = Net::new("test", crate::Hosts::APP);
        net.set_offline(true);
        let base = remote_base("https://api.example.com/v1").unwrap();
        let result = futures_executor_block_on(net.remote_get(
            &base,
            "models",
            None,
            1024,
            Duration::from_secs(1),
        ));
        assert!(matches!(result, Err(RemoteError::Offline)));
    }

    fn futures_executor_block_on<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }
}
