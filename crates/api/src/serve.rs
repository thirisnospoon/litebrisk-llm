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
use crate::compat::{self, Kind, Step, Translate};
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

/// Which style a listener speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dialect {
    /// ADR 0012: `/v1/...`, with a key.
    OpenAi,
    /// ADR 0017: `/api/...`, without one.
    Compat,
}

#[derive(Debug)]
pub(crate) struct Shared {
    net: Net,
    port: u16,
    /// `None` only for [`Dialect::Compat`].
    key: Option<Vec<u8>>,
    dialect: Dialect,
    asks: mpsc::UnboundedSender<Ask>,
    in_flight: Arc<Semaphore>,
    /// Open connections, over both addresses the listener takes.
    connections: Arc<Semaphore>,
    stop: Cancel,
}

impl Shared {
    pub(crate) fn new(
        net: Net,
        port: u16,
        key: Option<String>,
        dialect: Dialect,
        asks: mpsc::UnboundedSender<Ask>,
        stop: Cancel,
    ) -> Arc<Self> {
        Arc::new(Self {
            net,
            port,
            key: key.map(String::into_bytes),
            dialect,
            asks,
            in_flight: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            connections: Arc::new(Semaphore::new(MAX_CONNECTIONS)),
            stop,
        })
    }

    /// An error answer in this listener's style.
    fn fail(&self, status: StatusCode, kind: &str, message: &str) -> Response<Body> {
        match self.dialect {
            Dialect::OpenAi => error(status, kind, message),
            Dialect::Compat => json_response(status, compat::error_body(message)),
        }
    }
}

pub(crate) async fn run(listener: std::net::TcpListener, shared: Arc<Shared>) {
    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
        return;
    };
    let stop = shared.stop.clone();
    let connections = shared.connections.clone();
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
    if let Some(refused) = check(request.headers(), shared.port, shared.key.as_deref()) {
        return match shared.dialect {
            Dialect::OpenAi => refused,
            Dialect::Compat => {
                let status = refused.status();
                let message = if status == StatusCode::FORBIDDEN {
                    "requests from web pages, or for another host, are refused"
                } else {
                    "refused"
                };
                shared.fail(status, "forbidden", message)
            }
        };
    }
    if shared.dialect == Dialect::Compat {
        return compat_route(shared, request).await;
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

/// The checks before anything else: no web pages, the right host, the right key if the
/// listener has one.
pub(crate) fn check(headers: &HeaderMap, port: u16, key: Option<&[u8]>) -> Option<Response<Body>> {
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
            h == format!("127.0.0.1:{port}")
                || h == format!("localhost:{port}")
                || h == format!("[::1]:{port}")
        });
    if !host_ok {
        return Some(error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "the Host header must be 127.0.0.1, [::1] or localhost with the API's port",
        ));
    }
    // The keyless listener (ADR 0017) stops here.
    let key = key?;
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
    let models = match model_list(shared).await {
        Ok(models) => models,
        Err(response) => return response,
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
    let (body, permit) = match read_body(shared, request).await {
        Ok(read) => read,
        Err(response) => return response,
    };
    let chat = match chat::parse(&body) {
        Ok(chat) => chat,
        Err(message) => {
            return error(StatusCode::BAD_REQUEST, "invalid_request_error", &message);
        }
    };
    let lease = match lease(shared, chat.model.clone()).await {
        Ok(lease) => lease,
        Err(response) => return response,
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

/// The body of a request, within the limits, and a place among the requests in flight.
async fn read_body(
    shared: &Shared,
    request: Request<Incoming>,
) -> Result<(Bytes, OwnedSemaphorePermit), Response<Body>> {
    // A declared length over the limit is refused before waiting for the body.
    let declared = request
        .headers()
        .get(hyper::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if declared.is_some_and(|n| n > MAX_BODY as u64) {
        return Err(shared.fail(
            StatusCode::PAYLOAD_TOO_LARGE,
            "invalid_request_error",
            "the body is larger than 8 MiB",
        ));
    }
    let Ok(permit) = shared.in_flight.clone().try_acquire_owned() else {
        let mut busy = shared.fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "server_busy",
            "four requests are already being answered; try again later",
        );
        busy.headers_mut()
            .insert(RETRY_AFTER, HeaderValue::from_static("5"));
        return Err(busy);
    };
    let body = tokio::time::timeout(
        BODY_TIMEOUT,
        Limited::new(request.into_body(), MAX_BODY).collect(),
    )
    .await;
    match body {
        Err(_) => Err(shared.fail(
            StatusCode::REQUEST_TIMEOUT,
            "invalid_request_error",
            "the body did not arrive in time",
        )),
        Ok(Err(e)) if e.downcast_ref::<LengthLimitError>().is_some() => Err(shared.fail(
            StatusCode::PAYLOAD_TOO_LARGE,
            "invalid_request_error",
            "the body is larger than 8 MiB",
        )),
        Ok(Err(_)) => Err(shared.fail(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "the body could not be read",
        )),
        Ok(Ok(collected)) => Ok((collected.to_bytes(), permit)),
    }
}

/// The runtime, running `model`, from the app.
async fn lease(shared: &Shared, model: Option<String>) -> Result<Lease, Response<Body>> {
    let (reply, answer) = oneshot::channel();
    if shared
        .asks
        .unbounded_send(Ask::Lease { model, reply })
        .is_err()
    {
        return Err(unavailable(shared));
    }
    match answer.await {
        Err(_) => Err(unavailable(shared)),
        Ok(Err(refusal)) => Err(refused(shared, &refusal)),
        Ok(Ok(lease)) => Ok(lease),
    }
}

/// The models callers may name, from the app.
async fn model_list(shared: &Shared) -> Result<Vec<crate::ModelEntry>, Response<Body>> {
    let (reply, answer) = oneshot::channel();
    if shared.asks.unbounded_send(Ask::Models(reply)).is_err() {
        return Err(unavailable(shared));
    }
    answer.await.map_err(|_| unavailable(shared))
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
        return upstream_error(shared, &e);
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
        Ok(Err(e)) => upstream_error(shared, &e),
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

fn refused(shared: &Shared, refusal: &Refusal) -> Response<Body> {
    let message = refusal.to_string();
    match refusal {
        Refusal::UnknownModel(_) => shared.fail(StatusCode::NOT_FOUND, "model_not_found", &message),
        Refusal::Busy { .. } => {
            let mut busy = shared.fail(StatusCode::SERVICE_UNAVAILABLE, "model_busy", &message);
            busy.headers_mut()
                .insert(RETRY_AFTER, HeaderValue::from_static("5"));
            busy
        }
        Refusal::Unavailable(_) => {
            shared.fail(StatusCode::SERVICE_UNAVAILABLE, "unavailable", &message)
        }
        Refusal::Failed(_) => {
            shared.fail(StatusCode::INTERNAL_SERVER_ERROR, "runtime_error", &message)
        }
    }
}

fn upstream_error(shared: &Shared, e: &LocalError) -> Response<Body> {
    match e {
        LocalError::Status { status, body } => {
            let message = chat::runtime_message(body);
            match status {
                400 | 404 | 413 => {
                    shared.fail(StatusCode::BAD_REQUEST, "invalid_request_error", &message)
                }
                503 => shared.fail(StatusCode::SERVICE_UNAVAILABLE, "unavailable", &message),
                _ => shared.fail(StatusCode::INTERNAL_SERVER_ERROR, "runtime_error", &message),
            }
        }
        LocalError::Cancelled => shared.fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "the local API was turned off",
        ),
        other => shared.fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "runtime_error",
            &other.to_string(),
        ),
    }
}

fn unavailable(shared: &Shared) -> Response<Body> {
    shared.fail(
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

fn text_response(status: StatusCode, body: &'static str) -> Response<Body> {
    let mut response = Response::new(Full::new(Bytes::from_static(body.as_bytes())).boxed_unsync());
    *response.status_mut() = status;
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

async fn compat_route(shared: &Shared, request: Request<Incoming>) -> Response<Body> {
    let method = request.method().clone();
    match (&method, request.uri().path()) {
        (&Method::GET | &Method::HEAD, "/") => {
            text_response(StatusCode::OK, "Local models are ready.\n")
        }
        (&Method::GET, "/api/version") => json_response(
            StatusCode::OK,
            json!({ "version": compat::VERSION }).to_string(),
        ),
        (&Method::GET, "/api/tags") => tags(shared).await,
        (&Method::POST, "/api/show") => show(shared, request).await,
        (&Method::POST, "/api/chat") => compat_answer(shared, request, Kind::Chat).await,
        (&Method::POST, "/api/generate") => compat_answer(shared, request, Kind::Generate).await,
        (_, "/" | "/api/version" | "/api/tags" | "/api/show" | "/api/chat" | "/api/generate") => {
            shared.fail(
                StatusCode::METHOD_NOT_ALLOWED,
                "invalid_request_error",
                "this path does not take that method",
            )
        }
        _ => shared.fail(
            StatusCode::NOT_FOUND,
            "not_found",
            "unknown path; this API serves /api/chat, /api/generate, /api/tags, /api/show and \
             /api/version, and cannot download, copy or delete models",
        ),
    }
}

/// What `/api/tags` and `/api/show` say about a model.
fn details(model: &crate::ModelEntry) -> serde_json::Value {
    json!({
        "format": "gguf",
        "family": model.architecture.clone().unwrap_or_default(),
        "families": model.architecture.iter().collect::<Vec<_>>(),
        "parameter_size": model.size_label.clone().unwrap_or_default(),
        "quantization_level": model.quantization.clone().unwrap_or_default(),
    })
}

async fn tags(shared: &Shared) -> Response<Body> {
    let models = match model_list(shared).await {
        Ok(models) => models,
        Err(response) => return response,
    };
    let list: Vec<_> = models
        .iter()
        .map(|m| {
            let modified = std::time::UNIX_EPOCH
                + Duration::from_secs(u64::try_from(m.created).unwrap_or_default());
            json!({
                "name": m.id,
                "model": m.id,
                "modified_at": compat::rfc3339(modified),
                "size": m.size_bytes,
                "details": details(m),
            })
        })
        .collect();
    json_response(StatusCode::OK, json!({ "models": list }).to_string())
}

async fn show(shared: &Shared, request: Request<Incoming>) -> Response<Body> {
    let (body, permit) = match read_body(shared, request).await {
        Ok(read) => read,
        Err(response) => return response,
    };
    drop(permit);
    let asked = match compat::show_model(&body) {
        Ok(asked) => asked,
        Err(message) => {
            return shared.fail(StatusCode::BAD_REQUEST, "invalid_request_error", &message);
        }
    };
    let models = match model_list(shared).await {
        Ok(models) => models,
        Err(response) => return response,
    };
    let Some(model) = models.iter().find(|m| m.id.eq_ignore_ascii_case(&asked)) else {
        return refused(shared, &Refusal::UnknownModel(asked));
    };
    let mut info = serde_json::Map::new();
    if let Some(arch) = &model.architecture {
        info.insert("general.architecture".into(), arch.clone().into());
        if let Some(n) = model.context_length {
            info.insert(format!("{arch}.context_length"), n.into());
        }
    }
    json_response(
        StatusCode::OK,
        json!({
            "details": details(model),
            "model_info": info,
            "capabilities": ["completion", "tools"],
            "modified_at": compat::rfc3339(
                std::time::UNIX_EPOCH
                    + Duration::from_secs(u64::try_from(model.created).unwrap_or_default())
            ),
        })
        .to_string(),
    )
}

async fn compat_answer(shared: &Shared, request: Request<Incoming>, kind: Kind) -> Response<Body> {
    let (body, permit) = match read_body(shared, request).await {
        Ok(read) => read,
        Err(response) => return response,
    };
    let asked = match compat::parse(&body, kind) {
        Ok(asked) => asked,
        Err(message) => {
            return shared.fail(StatusCode::BAD_REQUEST, "invalid_request_error", &message);
        }
    };
    let lease = match lease(shared, asked.model.clone()).await {
        Ok(lease) => lease,
        Err(response) => return response,
    };
    let model = lease.model.clone();
    let Some(upstream) = asked.upstream else {
        // Nothing to answer: the model is loaded, which is what the caller wanted.
        drop(lease);
        let line = compat::loaded(kind, &model);
        return json_response(StatusCode::OK, line.trim_end().to_owned());
    };
    let Ok(upstream) = serde_json::to_vec(&upstream) else {
        return shared.fail(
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
    let translate = Translate::new(kind, model, asked.stream);
    if asked.stream {
        compat_streamed(shared, lease, post, permit, translate).await
    } else {
        compat_whole(shared, lease, post, translate).await
    }
}

/// A whole answer: the runtime's stream gathered into one object.
async fn compat_whole(
    shared: &Shared,
    lease: Lease,
    post: LocalPost,
    translate: Translate,
) -> Response<Body> {
    // The final object, an error from the runtime, or neither yet.
    let state = Arc::new(Mutex::new((
        translate,
        None::<Result<String, String>>,
        false,
    )));
    let into = state.clone();
    let cancel = Cancel::new();
    let read = shared.net.local_stream(
        post,
        move |line| {
            let mut guard = into.lock().unwrap_or_else(|e| e.into_inner());
            let (translate, end, too_big) = &mut *guard;
            match translate.line(line) {
                Step::Done(text) => {
                    *end = Some(Ok(text));
                    false
                }
                Step::Failed(message) => {
                    *end = Some(Err(message));
                    false
                }
                Step::Broken => {
                    *end = Some(Err(
                        "the runtime sent something that is not an answer".into()
                    ));
                    false
                }
                Step::Out(_) | Step::Skip => {
                    *too_big = translate.gathered() > MAX_ANSWER;
                    !*too_big
                }
            }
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
        return upstream_error(shared, &e);
    }
    let (_, end, too_big) = std::mem::replace(
        &mut *state.lock().unwrap_or_else(|e| e.into_inner()),
        (
            Translate::new(Kind::Chat, String::new(), false),
            None,
            false,
        ),
    );
    if too_big {
        return shared.fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "runtime_error",
            "the runtime's answer was larger than 16 MiB",
        );
    }
    match end {
        Some(Ok(text)) => json_response(StatusCode::OK, text.trim_end().to_owned()),
        Some(Err(message)) => {
            shared.fail(StatusCode::INTERNAL_SERVER_ERROR, "runtime_error", &message)
        }
        None => shared.fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "runtime_error",
            "the answer ended before it was complete",
        ),
    }
}

/// A streamed answer, one JSON object per line.
async fn compat_streamed(
    shared: &Shared,
    lease: Lease,
    post: LocalPost,
    permit: OwnedSemaphorePermit,
    translate: Translate,
) -> Response<Body> {
    let (out, body) = mpsc::unbounded::<Result<Frame<Bytes>, Infallible>>();
    let (started, answer) = oneshot::channel::<Result<(), LocalError>>();
    let relay = Arc::new(Mutex::new((Some(started), translate)));
    let reader = relay.clone();
    let sender = out.clone();
    let send = move |text: String| {
        sender
            .unbounded_send(Ok(Frame::data(Bytes::from(text))))
            .is_ok()
    };
    let cancel = Cancel::new();
    let read = shared.net.local_stream(
        post,
        move |line| {
            let mut guard = reader.lock().unwrap_or_else(|e| e.into_inner());
            let (started, translate) = &mut *guard;
            if let Some(started) = started.take() {
                let _ = started.send(Ok(()));
            }
            match translate.line(line) {
                Step::Out(text) => send(text),
                Step::Done(text) => {
                    send(text);
                    false
                }
                Step::Failed(message) => {
                    send(compat::error_line(&message));
                    false
                }
                Step::Broken => {
                    send(compat::error_line(
                        "the runtime sent something that is not an answer",
                    ));
                    false
                }
                Step::Skip => true,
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
        let mut guard = relay.lock().unwrap_or_else(|e| e.into_inner());
        match (guard.0.take(), result) {
            (Some(started), result) => {
                let _ = started.send(result);
            }
            (None, Err(LocalError::Cancelled) | Ok(())) => {}
            (None, Err(e)) => {
                let _ = out.unbounded_send(Ok(Frame::data(Bytes::from(compat::error_line(
                    &e.to_string(),
                )))));
            }
        }
    });
    match answer.await {
        Ok(Ok(())) => {
            let mut response = Response::new(StreamBody::new(body).boxed_unsync());
            let headers = response.headers_mut();
            headers.insert(
                CONTENT_TYPE,
                HeaderValue::from_static("application/x-ndjson"),
            );
            headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
            response
        }
        Ok(Err(e)) => upstream_error(shared, &e),
        Err(_) => shared.fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "runtime_error",
            "the answer stopped before it started",
        ),
    }
}
