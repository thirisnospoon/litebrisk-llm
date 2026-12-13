//! The HTTP side: the listener, the checks every request passes, and the two endpoints.

use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use futures_channel::{mpsc, oneshot};
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, HOST, HeaderMap, HeaderValue, ORIGIN, RETRY_AFTER,
};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use net::{Cancel, LocalError, LocalPost, Net};
use serde_json::json;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::chat::{self, Line};
use crate::{Ask, Lease, Refusal};

const MAX_CONNECTIONS: usize = 16;
const MAX_IN_FLIGHT: usize = 4;
pub(crate) const MAX_BODY: usize = 8 * 1024 * 1024;
const MAX_HEADERS: usize = 64 * 1024;
/// A complete answer larger than this is not one the runtime writes.
const MAX_ANSWER: usize = 16 * 1024 * 1024;
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
const BODY_TIMEOUT: Duration = Duration::from_secs(30);
/// Without progress events the runtime is silent while it reads the prompt, which on the
/// processor can take minutes for a long one.
const UPSTREAM_IDLE: Duration = Duration::from_secs(600);

pub(crate) type Body = UnsyncBoxBody<Bytes, Infallible>;

#[derive(Debug)]
pub(crate) struct Shared {
    net: Net,
    port: u16,
    key: Vec<u8>,
    asks: mpsc::UnboundedSender<Ask>,
    in_flight: Arc<Semaphore>,
    stop: Cancel,
}

impl Shared {
    pub(crate) fn new(
        net: Net,
        port: u16,
        key: String,
        asks: mpsc::UnboundedSender<Ask>,
        stop: Cancel,
    ) -> Arc<Self> {
        Arc::new(Self {
            net,
            port,
            key: key.into_bytes(),
            asks,
            in_flight: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            stop,
        })
    }
}

pub(crate) async fn run(listener: std::net::TcpListener, shared: Arc<Shared>) {
    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
        return;
    };
    let stop = shared.stop.clone();
    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let permit = tokio::select! {
            permit = connections.clone().acquire_owned() => match permit {
                Ok(permit) => permit,
                Err(_) => return,
            },
            () = stop.cancelled() => return,
        };
        let accepted = tokio::select! {
            accepted = listener.accept() => accepted,
            () = stop.cancelled() => return,
        };
        let stream = match accepted {
            Ok((stream, _)) => stream,
            // Out of sockets or handles: wait instead of spinning.
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let shared = shared.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let stop = shared.stop.clone();
            let service = service_fn(move |request| {
                let shared = shared.clone();
                async move { Ok::<_, Infallible>(route(&shared, request).await) }
            });
            let connection = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HEADER_TIMEOUT)
                .max_buf_size(MAX_HEADERS)
                .serve_connection(TokioIo::new(stream), service);
            tokio::select! {
                _ = connection => {}
                () = stop.cancelled() => {}
            }
        });
    }
}

pub(crate) async fn route(shared: &Shared, request: Request<Incoming>) -> Response<Body> {
    if let Some(refused) = check(request.headers(), shared.port, &shared.key) {
        return refused;
    }
    match (request.method(), request.uri().path()) {
        (&Method::GET, "/v1/models") => models(shared).await,
        (&Method::POST, "/v1/chat/completions") => completions(shared, request).await,
        (_, "/v1/models" | "/v1/chat/completions") => error(
            StatusCode::METHOD_NOT_ALLOWED,
            "invalid_request_error",
            "this path does not take that method",
        ),
        _ => error(
            StatusCode::NOT_FOUND,
            "not_found",
            "unknown path; this API serves GET /v1/models and POST /v1/chat/completions",
        ),
    }
}

/// The checks before anything else: no web pages, the right host, the right key.
pub(crate) fn check(headers: &HeaderMap, port: u16, key: &[u8]) -> Option<Response<Body>> {
    if headers.contains_key(ORIGIN) {
        return Some(error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "requests from web pages are refused",
        ));
    }
    let host_ok = headers
        .get(HOST)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| {
            let h = h.to_ascii_lowercase();
            h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}")
        });
    if !host_ok {
        return Some(error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "the Host header must be 127.0.0.1 or localhost with the API's port",
        ));
    }
    let given = headers
        .get(AUTHORIZATION)
        .map(HeaderValue::as_bytes)
        .and_then(|v| {
            let (scheme, rest) = v.split_at_checked(7)?;
            scheme.eq_ignore_ascii_case(b"bearer ").then_some(rest)
        })
        .unwrap_or_default();
    if !same(given, key) {
        return Some(error(
            StatusCode::UNAUTHORIZED,
            "invalid_api_key",
            "missing or wrong API key; the key is shown in Settings > Local API",
        ));
    }
    None
}

/// Compares in a time that depends only on the lengths, which are not secret.
fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let diff = a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y));
    std::hint::black_box(diff) == 0
}

async fn models(shared: &Shared) -> Response<Body> {
    let (reply, answer) = oneshot::channel();
    if shared.asks.unbounded_send(Ask::Models(reply)).is_err() {
        return unavailable();
    }
    let Ok(models) = answer.await else {
        return unavailable();
    };
    let data: Vec<_> = models
        .into_iter()
        .map(
            |m| json!({ "id": m.id, "object": "model", "created": m.created, "owned_by": "local" }),
        )
        .collect();
    json_response(
        StatusCode::OK,
        json!({ "object": "list", "data": data }).to_string(),
    )
}

async fn completions(shared: &Shared, request: Request<Incoming>) -> Response<Body> {
    let json = request
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(';')
                .next()
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json"))
        });
    if !json {
        return error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "invalid_request_error",
            "the body must be application/json",
        );
    }
    // A declared length over the limit is refused before waiting for the body.
    let declared = request
        .headers()
        .get(hyper::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if declared.is_some_and(|n| n > MAX_BODY as u64) {
        return error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "invalid_request_error",
            "the body is larger than 8 MiB",
        );
    }
    let Ok(permit) = shared.in_flight.clone().try_acquire_owned() else {
        let mut busy = error(
            StatusCode::SERVICE_UNAVAILABLE,
            "server_busy",
            "four requests are already being answered; try again later",
        );
        busy.headers_mut()
            .insert(RETRY_AFTER, HeaderValue::from_static("5"));
        return busy;
    };
    let body = tokio::time::timeout(
        BODY_TIMEOUT,
        Limited::new(request.into_body(), MAX_BODY).collect(),
    )
    .await;
    let body = match body {
        Err(_) => {
            return error(
                StatusCode::REQUEST_TIMEOUT,
                "invalid_request_error",
                "the body did not arrive in time",
            );
        }
        Ok(Err(e)) if e.downcast_ref::<LengthLimitError>().is_some() => {
            return error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "invalid_request_error",
                "the body is larger than 8 MiB",
            );
        }
        Ok(Err(_)) => {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                "the body could not be read",
            );
        }
        Ok(Ok(collected)) => collected.to_bytes(),
    };
    let chat = match chat::parse(&body) {
        Ok(chat) => chat,
        Err(message) => {
            return error(StatusCode::BAD_REQUEST, "invalid_request_error", &message);
        }
    };
    let (reply, answer) = oneshot::channel();
    let ask = Ask::Lease {
        model: chat.model.clone(),
        reply,
    };
    if shared.asks.unbounded_send(ask).is_err() {
        return unavailable();
    }
    let lease = match answer.await {
        Err(_) => return unavailable(),
        Ok(Err(refusal)) => return refused(&refusal),
        Ok(Ok(lease)) => lease,
    };
    let Ok(upstream) = serde_json::to_vec(&chat.upstream) else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "runtime_error",
            "the request could not be written",
        );
    };
    let post = LocalPost {
        port: lease.port,
        path: "/v1/chat/completions",
        bearer: lease.bearer.clone(),
        body: upstream,
        idle: UPSTREAM_IDLE,
    };
    if chat.stream {
        streamed(shared, lease, post, permit).await
    } else {
        whole(shared, lease, post).await
    }
}

/// A complete answer: read in full, its `model` set, then sent.
async fn whole(shared: &Shared, lease: Lease, post: LocalPost) -> Response<Body> {
    let model = lease.model.clone();
    let collected = Arc::new(Mutex::new((Vec::new(), false)));
    let into = collected.clone();
    let cancel = Cancel::new();
    let read = shared.net.local_stream(
        post,
        move |line| {
            let mut guard = into.lock().unwrap_or_else(|e| e.into_inner());
            let (buf, too_big) = &mut *guard;
            buf.extend_from_slice(line);
            buf.push(b'\n');
            *too_big = buf.len() > MAX_ANSWER;
            !*too_big
        },
        &cancel,
    );
    let result = tokio::select! {
        result = read => result,
        () = shared.stop.cancelled() => {
            cancel.cancel();
            Err(LocalError::Cancelled)
        }
    };
    drop(lease);
    if let Err(e) = result {
        return upstream_error(&e);
    }
    let (buf, too_big) = std::mem::take(&mut *collected.lock().unwrap_or_else(|e| e.into_inner()));
    if too_big {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "runtime_error",
            "the runtime's answer was larger than 16 MiB",
        );
    }
    match chat::rewrite(&buf, &model) {
        Some(json) => json_response(StatusCode::OK, json),
        None => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "runtime_error",
            "the runtime's answer was not valid JSON",
        ),
    }
}

/// Where a streamed answer stands, shared by the line reader and the request.
struct Relay {
    /// Told once whether the answer started; until then errors become the status.
    started: Option<oneshot::Sender<Result<(), LocalError>>>,
    out: mpsc::UnboundedSender<Result<Frame<Bytes>, Infallible>>,
    model: String,
}

impl Relay {
    fn begin(&mut self) {
        if let Some(started) = self.started.take() {
            let _ = started.send(Ok(()));
        }
    }

    fn send(&self, text: String) -> bool {
        self.out
            .unbounded_send(Ok(Frame::data(Bytes::from(text))))
            .is_ok()
    }
}

/// A streamed answer: each event passed on as it arrives. The caller hanging up drops the
/// body, the next send fails, and that closes the connection to the runtime.
async fn streamed(
    shared: &Shared,
    lease: Lease,
    post: LocalPost,
    permit: OwnedSemaphorePermit,
) -> Response<Body> {
    let (out, body) = mpsc::unbounded();
    let (started, answer) = oneshot::channel();
    let relay = Arc::new(Mutex::new(Relay {
        started: Some(started),
        out,
        model: lease.model.clone(),
    }));
    let reader = relay.clone();
    let cancel = Cancel::new();
    let read = shared.net.local_stream(
        post,
        move |line| {
            let mut relay = reader.lock().unwrap_or_else(|e| e.into_inner());
            relay.begin();
            match chat::stream_line(line, &relay.model) {
                Line::Event(text) => relay.send(text),
                Line::Done(text) => {
                    relay.send(text);
                    false
                }
                Line::Skip => true,
                Line::Broken => {
                    relay.send(error_event(
                        "the runtime sent something that is not an answer",
                    ));
                    false
                }
            }
        },
        &cancel,
    );
    let stop = shared.stop.clone();
    tokio::spawn(async move {
        let _held = (lease, permit);
        let result = tokio::select! {
            result = read => result,
            () = stop.cancelled() => {
                cancel.cancel();
                Err(LocalError::Cancelled)
            }
        };
        let mut relay = relay.lock().unwrap_or_else(|e| e.into_inner());
        match (relay.started.take(), result) {
            (Some(started), Err(e)) => {
                let _ = started.send(Err(e));
            }
            (Some(started), Ok(())) => {
                let _ = started.send(Ok(()));
            }
            (None, Err(LocalError::Cancelled)) => {}
            (None, Err(e)) => {
                relay.send(error_event(&e.to_string()));
            }
            (None, Ok(())) => {}
        }
    });
    match answer.await {
        Ok(Ok(())) => {
            let mut response = Response::new(StreamBody::new(body).boxed_unsync());
            let headers = response.headers_mut();
            headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
            headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
            response
        }
        Ok(Err(e)) => upstream_error(&e),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "runtime_error",
            "the answer stopped before it started",
        ),
    }
}

fn error_event(message: &str) -> String {
    format!("data: {}\n\n", chat::error_body("runtime_error", message))
}

fn refused(refusal: &Refusal) -> Response<Body> {
    let message = refusal.to_string();
    match refusal {
        Refusal::UnknownModel(_) => error(StatusCode::NOT_FOUND, "model_not_found", &message),
        Refusal::Busy { .. } => {
            let mut busy = error(StatusCode::SERVICE_UNAVAILABLE, "model_busy", &message);
            busy.headers_mut()
                .insert(RETRY_AFTER, HeaderValue::from_static("5"));
            busy
        }
        Refusal::Unavailable(_) => error(StatusCode::SERVICE_UNAVAILABLE, "unavailable", &message),
        Refusal::Failed(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "runtime_error", &message),
    }
}

fn upstream_error(e: &LocalError) -> Response<Body> {
    match e {
        LocalError::Status { status, body } => {
            let message = chat::runtime_message(body);
            match status {
                400 | 404 | 413 => {
                    error(StatusCode::BAD_REQUEST, "invalid_request_error", &message)
                }
                503 => error(StatusCode::SERVICE_UNAVAILABLE, "unavailable", &message),
                _ => error(StatusCode::INTERNAL_SERVER_ERROR, "runtime_error", &message),
            }
        }
        LocalError::Cancelled => error(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "the local API was turned off",
        ),
        other => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "runtime_error",
            &other.to_string(),
        ),
    }
}

fn unavailable() -> Response<Body> {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        "unavailable",
        "the app is closing",
    )
}

pub(crate) fn error(status: StatusCode, kind: &str, message: &str) -> Response<Body> {
    json_response(status, chat::error_body(kind, message))
}

fn json_response(status: StatusCode, body: String) -> Response<Body> {
    let mut response = Response::new(Full::new(Bytes::from(body)).boxed_unsync());
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}
