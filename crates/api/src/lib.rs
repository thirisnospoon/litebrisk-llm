//! The local OpenAI-compatible API (docs/adr/0012-local-api.md): `GET /v1/models` and
//! `POST /v1/chat/completions` on 127.0.0.1, for other programs on this computer.
//!
//! The app keeps the runtime: the API asks it for the models and for a [`Lease`] on one,
//! through the [`Ask`] channel, and sends the caller's messages to the runtime the lease
//! names.

mod chat;
mod compat;
mod serve;
#[cfg(test)]
mod tests;
mod tools;

use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};

use futures_channel::{mpsc, oneshot};
use net::{Cancel, Net};

pub use chat::model_ids;

/// The port until the user picks another.
pub const DEFAULT_PORT: u16 = 12345;
/// The port programs of the keyless style assume (ADR 0017).
pub const COMPAT_PORT: u16 = 11434;

/// What the API needs from the app. Each request carries the channel for its answer; an
/// answer that is never sent fails the request.
#[derive(Debug)]
pub enum Ask {
    /// The models callers may name.
    Models(oneshot::Sender<Vec<ModelEntry>>),
    /// The runtime, running `model` (the caller's id; `None` for whichever suits), for as
    /// long as the lease is held.
    Lease {
        model: Option<String>,
        reply: oneshot::Sender<Result<Lease, Refusal>>,
    },
}

/// A model as callers see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelEntry {
    pub id: String,
    /// When it was added, in seconds since 1970.
    pub created: i64,
    pub size_bytes: u64,
    /// From the GGUF header, when it says.
    pub architecture: Option<String>,
    pub size_label: Option<String>,
    pub quantization: Option<String>,
    pub context_length: Option<u32>,
}

/// The runtime, lent to one request. Dropping it gives it back, which the app learns from
/// the [`Released`] made with it.
#[derive(Debug)]
pub struct Lease {
    port: u16,
    bearer: String,
    model: String,
    _held: oneshot::Sender<()>,
}

/// Resolves when its [`Lease`] is dropped.
pub type Released = oneshot::Receiver<()>;

impl Lease {
    /// A lease on the runtime at `port` with key `bearer`, running the model callers know as
    /// `model`.
    pub fn new(port: u16, bearer: String, model: String) -> (Self, Released) {
        let (held, released) = oneshot::channel();
        let lease = Self {
            port,
            bearer,
            model,
            _held: held,
        };
        (lease, released)
    }
}

/// Why the app would not lend the runtime.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("there is no model named `{0}`; GET /v1/models lists them")]
    UnknownModel(String),
    #[error("{running} is writing a reply; try again when it is done")]
    Busy { running: String },
    #[error("{0}")]
    Unavailable(String),
    #[error("{0}")]
    Failed(String),
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("port {port} cannot be used: {reason}")]
    Port { port: u16, reason: String },
    #[error("{0}")]
    Unavailable(String),
}

/// The API as configured by the user.
#[derive(Debug, Clone)]
pub struct Config {
    pub port: u16,
    /// What callers must send as `Authorization: Bearer <key>`.
    pub key: String,
}

/// The API while it listens. Dropping it stops the listener and every request in flight.
#[derive(Debug)]
pub struct Listening {
    port: u16,
    stop: Cancel,
}

impl Listening {
    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// Takes the port on 127.0.0.1, and on ::1 where it can, and serves on the network thread. The port is bound before
/// this returns, so a port in use is reported here.
pub fn start(
    net: &Net,
    config: Config,
    asks: mpsc::UnboundedSender<Ask>,
) -> Result<Listening, StartError> {
    let Config { port, key } = config;
    listen(net, port, Some(key), serve::Dialect::OpenAi, asks)
}

/// Takes `port` on 127.0.0.1 ([`COMPAT_PORT`] in the app) and serves the keyless style
/// (ADR 0017).
pub fn start_compat(
    net: &Net,
    port: u16,
    asks: mpsc::UnboundedSender<Ask>,
) -> Result<Listening, StartError> {
    listen(net, port, None, serve::Dialect::Compat, asks)
}

fn listen(
    net: &Net,
    port: u16,
    key: Option<String>,
    dialect: serve::Dialect,
    asks: mpsc::UnboundedSender<Ask>,
) -> Result<Listening, StartError> {
    let listener =
        TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|e| StartError::Port {
            port,
            reason: match e.kind() {
                std::io::ErrorKind::AddrInUse => "another program is using it".into(),
                std::io::ErrorKind::PermissionDenied => "Windows reserves it".into(),
                _ => e.to_string(),
            },
        })?;
    listener
        .set_nonblocking(true)
        .map_err(|e| StartError::Unavailable(e.to_string()))?;
    let port = listener
        .local_addr()
        .map_err(|e| StartError::Unavailable(e.to_string()))?
        .port();
    // Programs that look up `localhost` may get ::1 first (Node.js does), so the same port
    // is taken there too when it can be. Without IPv6, or with ::1 taken by another
    // program, 127.0.0.1 still answers.
    let second = TcpListener::bind((Ipv6Addr::LOCALHOST, port))
        .ok()
        .filter(|l| l.set_nonblocking(true).is_ok());
    let stop = Cancel::new();
    let shared = serve::Shared::new(net.clone(), port, key, dialect, asks, stop.clone());
    net.spawn(serve::run(listener, shared.clone()))
        .map_err(StartError::Unavailable)?;
    // Not having ::1 is not a failure; 127.0.0.1 already answers.
    if let Some(second) = second {
        let _ = net.spawn(serve::run(second, shared));
    }
    Ok(Listening { port, stop })
}

/// A new key for callers: 32 random bytes as hex, with a prefix that says what it is for.
pub fn new_key(random: [u8; 32]) -> String {
    let mut key = String::from("lbk-");
    for byte in random {
        key.push_str(&format!("{byte:02x}"));
    }
    key
}
