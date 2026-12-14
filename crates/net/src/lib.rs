//! The app's network access (docs/adr/0007-network.md). Every request goes through [`Net`]:
//! one HTTP client on one background thread that starts with the first request.

mod download;
mod fetch;
mod hosts;
mod lines;
mod local;
mod remote;

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use tokio::sync::watch;

pub use download::{Download, DownloadError, Progress};
pub use fetch::{Fetch, FetchError};
pub use hosts::Hosts;
pub use local::{LocalError, LocalPost};
pub use remote::{RemoteError, remote_base};
pub use reqwest::Url;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// A request that receives nothing for this long fails.
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REDIRECTS: usize = 10;

/// The network, as the rest of the app sees it. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Net {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    user_agent: String,
    hosts: Hosts,
    offline: AtomicBool,
    /// The Hugging Face token, if the user added one (ADR 0013).
    token: RwLock<Option<String>>,
    started: OnceLock<Result<Started, String>>,
}

#[derive(Debug)]
struct Started {
    runtime: tokio::runtime::Handle,
    client: reqwest::Client,
    /// For the app's own child processes on 127.0.0.1: no proxy, no redirects.
    local: reqwest::Client,
    /// For servers the user added (ADR 0016): no redirects.
    remote: reqwest::Client,
    /// The same for servers on this computer or the local network: no proxy either, which
    /// would otherwise carry their plain-http traffic, key included, off the network.
    remote_lan: reqwest::Client,
}

impl Net {
    /// Prepares the network. Nothing starts until the first request.
    pub fn new(user_agent: impl Into<String>, hosts: Hosts) -> Self {
        Self {
            inner: Arc::new(Inner {
                user_agent: user_agent.into(),
                hosts,
                offline: AtomicBool::new(false),
                token: RwLock::new(None),
                started: OnceLock::new(),
            }),
        }
    }

    /// While offline, every request fails before it opens a connection.
    pub fn set_offline(&self, offline: bool) {
        self.inner.offline.store(offline, Ordering::SeqCst);
    }

    pub fn is_offline(&self) -> bool {
        self.inner.offline.load(Ordering::SeqCst)
    }

    /// Sets or clears the token sent to the one host that takes it (ADR 0013). Requests
    /// already sent keep what they had.
    pub fn set_token(&self, token: Option<String>) {
        let token = token.filter(|t| !t.is_empty());
        *self
            .inner
            .token
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = token;
    }

    /// The token in use, so a caller trying another one can put it back.
    pub fn token(&self) -> Option<String> {
        self.inner
            .token
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn has_token(&self) -> bool {
        self.inner
            .token
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
    }

    /// `request` with the token, if `url` is the host that takes it and there is one.
    pub(crate) fn authorize(
        &self,
        request: reqwest::RequestBuilder,
        url: &reqwest::Url,
    ) -> reqwest::RequestBuilder {
        if !self.inner.hosts.takes_token(url) {
            return request;
        }
        let token = self
            .inner
            .token
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        match token {
            // Marked sensitive, and dropped by reqwest on a redirect to another host.
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    }

    /// Downloads a pinned file (see [`Download`]). `progress` is called on the network
    /// thread, at most ten times a second and once at the end.
    pub fn download<P>(
        &self,
        download: Download,
        progress: P,
        cancel: &Cancel,
    ) -> impl Future<Output = Result<(), DownloadError>> + use<P>
    where
        P: Fn(Progress) + Send + Sync + 'static,
    {
        let net = self.clone();
        let mut cancelled = cancel.0.subscribe();
        let (reply, answer) = futures_channel::oneshot::channel();
        let spawned = self.started().map(|started| {
            let client = started.client.clone();
            started.runtime.spawn(async move {
                let work = download::run(&net, &client, download, progress);
                let result = tokio::select! {
                    result = work => result,
                    _ = cancelled.wait_for(|c| *c) => Err(DownloadError::Cancelled),
                };
                let _ = reply.send(result);
            });
        });
        async move {
            spawned.map_err(DownloadError::Unavailable)?;
            answer
                .await
                .map_err(|_| DownloadError::Unavailable("the network thread stopped".into()))?
        }
    }

    /// Reads a small answer into memory (see [`Fetch`]).
    pub fn fetch(
        &self,
        fetch: Fetch,
        cancel: &Cancel,
    ) -> impl Future<Output = Result<Vec<u8>, FetchError>> + use<> {
        let net = self.clone();
        let mut cancelled = cancel.0.subscribe();
        let (reply, answer) = futures_channel::oneshot::channel();
        let spawned = self.started().map(|started| {
            let client = started.client.clone();
            started.runtime.spawn(async move {
                let work = fetch::run(&net, &client, fetch);
                let result = tokio::select! {
                    result = work => result,
                    _ = cancelled.wait_for(|c| *c) => Err(FetchError::Cancelled),
                };
                let _ = reply.send(result);
            });
        });
        async move {
            spawned.map_err(FetchError::Unavailable)?;
            answer
                .await
                .map_err(|_| FetchError::Unavailable("the network thread stopped".into()))?
        }
    }

    /// Resolves after `duration`, timed on the network thread, so callers on other executors
    /// can wait without blocking a thread.
    pub fn wait(&self, duration: Duration) -> impl Future<Output = ()> + use<> {
        let (done, waited) = futures_channel::oneshot::channel::<()>();
        if let Ok(started) = self.started() {
            started.runtime.spawn(async move {
                tokio::time::sleep(duration).await;
                let _ = done.send(());
            });
        }
        // If the thread never started, the sender is dropped and this resolves at once.
        async move {
            let _ = waited.await;
        }
    }

    /// Runs `work` on the network thread, starting the thread if needed. For the app's own
    /// server on the loopback address (ADR 0012), which shares this runtime.
    pub fn spawn<F>(&self, work: F) -> Result<(), String>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let started = self.started()?;
        started.runtime.spawn(work);
        Ok(())
    }

    fn started(&self) -> Result<&Started, String> {
        self.inner
            .started
            .get_or_init(|| start(&self.inner))
            .as_ref()
            .map_err(Clone::clone)
    }

    fn check_offline(&self) -> Result<(), DownloadError> {
        if self.is_offline() {
            Err(DownloadError::Offline)
        } else {
            Ok(())
        }
    }
}

fn start(inner: &Inner) -> Result<Started, String> {
    // Another part of the process may have chosen first; either way a provider is set.
    #[expect(
        deprecated,
        reason = "ring lacks post-quantum key exchange, which protects secrecy; downloads are \
                  public files checked by hash (ADR 0007)"
    )]
    let provider = rustls::crypto::ring::default_provider();
    let _ = provider.install_default();
    let hosts = inner.hosts.clone();
    let client = reqwest::Client::builder()
        .user_agent(inner.user_agent.clone())
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else if hosts.may_redirect_to(attempt.url()) {
                attempt.follow()
            } else {
                attempt.error("redirected to a host downloads are not allowed from")
            }
        }))
        .build()
        .map_err(|e| format!("the HTTP client could not start: {e}"))?;
    let local = reqwest::Client::builder()
        .user_agent(inner.user_agent.clone())
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(2))
        .build()
        .map_err(|e| format!("the HTTP client could not start: {e}"))?;
    let remote = reqwest::Client::builder()
        .user_agent(inner.user_agent.clone())
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .build()
        .map_err(|e| format!("the HTTP client could not start: {e}"))?;
    let remote_lan = reqwest::Client::builder()
        .user_agent(inner.user_agent.clone())
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .build()
        .map_err(|e| format!("the HTTP client could not start: {e}"))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("the network thread could not start: {e}"))?;
    let handle = runtime.handle().clone();
    std::thread::Builder::new()
        .name("network".into())
        .spawn(move || runtime.block_on(std::future::pending::<()>()))
        .map_err(|e| format!("the network thread could not start: {e}"))?;
    Ok(Started {
        runtime: handle,
        client,
        local,
        remote,
        remote_lan,
    })
}

/// Stops the requests it was given to. Cancelling twice is harmless.
#[derive(Debug, Clone)]
pub struct Cancel(Arc<watch::Sender<bool>>);

impl Cancel {
    pub fn new() -> Self {
        Self(Arc::new(watch::Sender::new(false)))
    }

    pub fn cancel(&self) {
        self.0.send_replace(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.0.borrow()
    }

    /// Resolves once it is cancelled. Works on any executor.
    pub async fn cancelled(&self) {
        let mut seen = self.0.subscribe();
        // The sender lives in `self`, so the wait ends only by cancelling.
        let _ = seen.wait_for(|cancelled| *cancelled).await;
    }
}

impl Default for Cancel {
    fn default() -> Self {
        Self::new()
    }
}
