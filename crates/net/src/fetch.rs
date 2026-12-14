//! Small answers read whole into memory: API answers and the start of a file, each with a
//! cap on its size (ADR 0010).

use reqwest::{StatusCode, Url, header};

use crate::Net;
use crate::download::network_reason;

/// A request whose answer is read into memory.
#[derive(Debug, Clone)]
pub struct Fetch {
    pub url: String,
    /// An answer longer than this fails, unless `first_bytes` asks for less.
    pub max_bytes: usize,
    /// Only the first bytes of the answer, asked for with a range request. A server that
    /// sends the whole thing anyway is read up to this many bytes and cut off.
    pub first_bytes: Option<usize>,
}

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("Work offline is on")]
    Offline,
    #[error("requests to {0} are not allowed")]
    HostNotAllowed(String),
    #[error("cannot reach {host}: {reason}")]
    Network { host: String, reason: String },
    #[error("{host} answered {status}")]
    Http { host: String, status: u16 },
    #[error("{host} sent more than the {} KB the app reads", .max / 1024)]
    TooLarge { host: String, max: usize },
    #[error("the request was cancelled")]
    Cancelled,
    #[error("{0}")]
    Unavailable(String),
}

impl FetchError {
    /// The server says there is no such thing.
    pub fn is_not_found(&self) -> bool {
        matches!(self, FetchError::Http { status: 404, .. })
    }

    /// The server wants a sign-in, or refuses this one.
    pub fn is_refused(&self) -> bool {
        matches!(
            self,
            FetchError::Http {
                status: 401 | 403,
                ..
            }
        )
    }
}

pub(crate) async fn run(
    net: &Net,
    client: &reqwest::Client,
    fetch: Fetch,
) -> Result<Vec<u8>, FetchError> {
    if net.is_offline() {
        return Err(FetchError::Offline);
    }
    let url = Url::parse(&fetch.url).map_err(|_| FetchError::HostNotAllowed(fetch.url.clone()))?;
    let host = url.host_str().unwrap_or_default().to_owned();
    if !net.inner.hosts.may_start_at(&url) {
        return Err(FetchError::HostNotAllowed(host));
    }
    let limit = fetch
        .first_bytes
        .map_or(fetch.max_bytes, |n| n.min(fetch.max_bytes));
    let network = |e: reqwest::Error| FetchError::Network {
        host: host.clone(),
        reason: network_reason(&e),
    };
    let mut request = net.authorize(client.get(url.clone()), &url);
    if let Some(n) = fetch.first_bytes {
        request = request.header(header::RANGE, format!("bytes=0-{}", n.saturating_sub(1)));
    }
    let mut response = request.send().await.map_err(network)?;
    let status = response.status();
    if !(status.is_success() || status == StatusCode::PARTIAL_CONTENT) {
        return Err(FetchError::Http {
            host,
            status: status.as_u16(),
        });
    }
    let too_large = || FetchError::TooLarge {
        host: host.clone(),
        max: fetch.max_bytes,
    };
    let cut = fetch.first_bytes.is_some();
    if !cut
        && response
            .content_length()
            .is_some_and(|len| len > limit as u64)
    {
        return Err(too_large());
    }
    let mut body = Vec::with_capacity(
        response
            .content_length()
            .map_or(0, |len| usize::try_from(len).unwrap_or(limit).min(limit)),
    );
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        let room = limit - body.len();
        if chunk.len() > room {
            if cut {
                body.extend_from_slice(&chunk[..room]);
                break;
            }
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[cfg(test)]
mod tests;
