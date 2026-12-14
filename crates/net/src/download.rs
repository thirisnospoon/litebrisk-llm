use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use reqwest::{StatusCode, Url, header};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::Net;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// A file whose size and SHA-256 are known before it is fetched.
#[derive(Debug, Clone)]
pub struct Download {
    pub url: String,
    pub size: u64,
    pub sha256: [u8; 32],
    /// Where the bytes go while they arrive. Kept when the download stops early, so the
    /// next attempt resumes; deleted when the bytes turn out to be wrong.
    pub part: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum DownloadError {
    #[error("Work offline is on")]
    Offline,
    #[error("downloads from {0} are not allowed")]
    HostNotAllowed(String),
    #[error("cannot reach {host}: {reason}")]
    Network { host: String, reason: String },
    #[error("{host} answered {status}")]
    Http { host: String, status: u16 },
    #[error("the connection closed before the download finished; try again to resume")]
    Interrupted,
    #[error("the downloaded file is not the expected one, so it was deleted")]
    Damaged,
    #[error("cannot write the download to disk: {0}")]
    Disk(io::Error),
    #[error("the download was cancelled")]
    Cancelled,
    #[error("{0}")]
    Unavailable(String),
}

impl DownloadError {
    /// The server wants a sign-in, or refuses this one.
    pub fn is_refused(&self) -> bool {
        matches!(
            self,
            DownloadError::Http {
                status: 401 | 403,
                ..
            }
        )
    }
}

pub(crate) async fn run(
    net: &Net,
    client: &reqwest::Client,
    download: Download,
    progress: impl Fn(Progress),
) -> Result<(), DownloadError> {
    net.check_offline()?;
    let url = Url::parse(&download.url)
        .map_err(|_| DownloadError::HostNotAllowed(download.url.clone()))?;
    let host = url.host_str().unwrap_or_default().to_owned();
    if !net.inner.hosts.may_start_at(&url) {
        return Err(DownloadError::HostNotAllowed(host));
    }
    let total = download.size;
    let part = &download.part;

    let (mut have, mut hasher) = resume_state(part, total).await?;
    let report = |done| progress(Progress { done, total });
    report(have);

    if have < total {
        let mut request = net.authorize(client.get(url.clone()), &url);
        if have > 0 {
            request = request.header(header::RANGE, format!("bytes={have}-"));
        }
        let mut response = request.send().await.map_err(|e| network(&host, &e))?;
        let status = response.status();
        let resumed = have > 0
            && status == StatusCode::PARTIAL_CONTENT
            && content_range_start(&response) == Some(have);
        if !resumed {
            if status == StatusCode::PARTIAL_CONTENT || !status.is_success() {
                let error = DownloadError::Http {
                    host,
                    status: status.as_u16(),
                };
                if status == StatusCode::PARTIAL_CONTENT {
                    // A range other than the one asked for: start clean next time rather
                    // than fail the same way on every attempt.
                    return Err(discard(part, error).await);
                }
                return Err(error);
            }
            // The whole file, from the start.
            have = 0;
            hasher = Sha256::new();
            if response.content_length().is_some_and(|len| len != total) {
                return Err(discard(part, DownloadError::Damaged).await);
            }
        }
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(!resumed)
            .append(resumed)
            .open(part)
            .await
            .map_err(DownloadError::Disk)?;
        let mut last_report = Instant::now();
        while let Some(chunk) = response.chunk().await.map_err(|e| network(&host, &e))? {
            if have + chunk.len() as u64 > total {
                drop(file);
                return Err(discard(part, DownloadError::Damaged).await);
            }
            file.write_all(&chunk).await.map_err(DownloadError::Disk)?;
            hasher.update(&chunk);
            have += chunk.len() as u64;
            if last_report.elapsed() >= PROGRESS_INTERVAL {
                last_report = Instant::now();
                report(have);
            }
        }
        file.flush().await.map_err(DownloadError::Disk)?;
        file.sync_all().await.map_err(DownloadError::Disk)?;
        if have < total {
            return Err(DownloadError::Interrupted);
        }
    }

    if hasher.finalize().as_slice() != download.sha256 {
        return Err(discard(part, DownloadError::Damaged).await);
    }
    report(have);
    Ok(())
}

/// How much of the file an earlier attempt left, and the hash of those bytes.
async fn resume_state(part: &PathBuf, total: u64) -> Result<(u64, Sha256), DownloadError> {
    let mut hasher = Sha256::new();
    let mut file = match tokio::fs::File::open(part).await {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((0, hasher)),
        Err(e) => return Err(DownloadError::Disk(e)),
    };
    let len = file.metadata().await.map_err(DownloadError::Disk)?.len();
    if len > total {
        drop(file);
        tokio::fs::remove_file(part)
            .await
            .map_err(DownloadError::Disk)?;
        return Ok((0, hasher));
    }
    let mut buf = vec![0; 1 << 20];
    let mut read = 0u64;
    while read < len {
        let n = file.read(&mut buf).await.map_err(DownloadError::Disk)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        read += n as u64;
    }
    Ok((read, hasher))
}

/// The first byte of a `Content-Range: bytes <first>-<last>/<total>` answer.
fn content_range_start(response: &reqwest::Response) -> Option<u64> {
    let value = response
        .headers()
        .get(header::CONTENT_RANGE)?
        .to_str()
        .ok()?;
    let range = value.strip_prefix("bytes ")?;
    range.split(['-', '/']).next()?.parse().ok()
}

async fn discard(part: &PathBuf, error: DownloadError) -> DownloadError {
    match tokio::fs::remove_file(part).await {
        Ok(()) => error,
        Err(e) if e.kind() == io::ErrorKind::NotFound => error,
        Err(e) => DownloadError::Disk(e),
    }
}

fn network(host: &str, error: &reqwest::Error) -> DownloadError {
    DownloadError::Network {
        host: host.to_owned(),
        reason: network_reason(error),
    }
}

/// What went wrong with a request, in words a person can act on.
pub(crate) fn network_reason(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "no data arrived for 30 seconds".to_owned()
    } else if error.is_connect() {
        "could not connect; check the internet connection and any proxy".to_owned()
    } else if error.is_redirect() {
        "it redirected to a host the app may not use".to_owned()
    } else {
        let mut text = error.to_string();
        let mut source = std::error::Error::source(error);
        while let Some(inner) = source {
            text = format!("{text}: {inner}");
            source = inner.source();
        }
        text
    }
}

#[cfg(test)]
pub(crate) mod tests;
