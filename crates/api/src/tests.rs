use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use futures_channel::mpsc;
use hyper::header::{HeaderMap, HeaderValue};
use net::{Hosts, Net};
use serde_json::Value;

use crate::chat::{Line, parse, rewrite, runtime_message, stream_line};
use crate::serve::check;
use crate::*;

#[test]
fn ids_are_file_names_in_lower_case_without_repeats() {
    let ids = model_ids([
        r"C:\models\Qwen3-14B-Q4_K_M.gguf",
        "D:/other/qwen3-14b-q4_k_m.GGUF",
        r"C:\x\.gguf",
        r"C:\x\phi-4-mini",
        "E:/qwen3-14b-q4_k_m-2.gguf",
    ]);
    assert_eq!(
        ids,
        [
            "qwen3-14b-q4_k_m",
            "qwen3-14b-q4_k_m-2",
            "model",
            "phi-4-mini",
            "qwen3-14b-q4_k_m-2-2"
        ]
    );
}

#[test]
fn a_request_is_rebuilt_from_the_accepted_fields_only() {
    let chat = parse(
        br#"{"model":" qwen ","messages":[
            {"role":"developer","content":"Be brief."},
            {"role":"user","content":[{"type":"text","text":"Hi "},{"type":"text","text":"there"}]},
            {"role":"assistant","content":null}],
            "stream":true,"stream_options":{"include_usage":true},
            "temperature":0.3,"max_tokens":50,"stop":"END","seed":7,
            "n_probs":5,"slot_id":0,"lora":[{"id":0}],"tools":[],"grammar":"root ::= x"}"#,
    )
    .unwrap();
    assert_eq!(chat.model.as_deref(), Some("qwen"));
    assert!(chat.stream);
    let expected: Value = serde_json::from_str(
        r#"{"messages":[
            {"role":"system","content":"Be brief."},
            {"role":"user","content":"Hi there"},
            {"role":"assistant","content":""}],
            "stream":true,"stream_options":{"include_usage":true},
            "temperature":0.3,"max_tokens":50,"stop":["END"],"seed":7,"cache_prompt":true}"#,
    )
    .unwrap();
    assert_eq!(chat.upstream, expected);
}

#[test]
fn an_empty_model_means_whichever_suits() {
    let chat = parse(br#"{"model":"","messages":[{"role":"user","content":"x"}]}"#).unwrap();
    assert_eq!(chat.model, None);
    assert!(!chat.stream);
}

#[test]
fn what_cannot_be_honoured_is_refused() {
    let cases: &[&[u8]] = &[
        b"not json",
        br#"{"messages":[]}"#,
        br#"{"messages":[{"role":"user","content":"x"}],"tools":[{"type":"function"}]}"#,
        br#"{"messages":[{"role":"tool","content":"x"}]}"#,
        br#"{"messages":[{"role":"wizard","content":"x"}]}"#,
        br#"{"messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":"x"}}]}]}"#,
        br#"{"messages":[{"role":"assistant","content":"x","tool_calls":[{"id":"1"}]}]}"#,
        br#"{"messages":[{"role":"user","content":"x"}],"temperature":9}"#,
        br#"{"messages":[{"role":"user","content":"x"}],"top_p":-1}"#,
        br#"{"messages":[{"role":"user","content":"x"}],"max_tokens":0}"#,
        br#"{"messages":[{"role":"user","content":"x"}],"stop":["a","b","c","d","e"]}"#,
        br#"{"messages":[{"role":"user","content":"x"}],"max_tokens":-5}"#,
    ];
    for case in cases {
        assert!(parse(case).is_err(), "{}", String::from_utf8_lossy(case));
    }
    let many = format!(
        r#"{{"messages":[{}]}}"#,
        vec![r#"{"role":"user","content":"x"}"#; chat::MAX_MESSAGES + 1].join(",")
    );
    assert!(parse(many.as_bytes()).is_err());
    let deep = format!("{}{}", "[".repeat(10_000), "]".repeat(10_000));
    assert!(parse(deep.as_bytes()).is_err());
}

/// The JSON of an SSE event, compared as a value: key order depends on serde_json's
/// features, which other crates in the workspace may turn on.
fn event_json(line: &Line) -> Value {
    let Line::Event(text) = line else {
        panic!("not an event: {line:?}");
    };
    let body = text
        .strip_prefix("data: ")
        .and_then(|t| t.strip_suffix("\n\n"))
        .expect("an SSE data line");
    serde_json::from_str(body).expect("JSON")
}

#[test]
fn streamed_lines_get_the_callers_model() {
    let line = stream_line(
        br#"data: {"model":"gpt-3.5-turbo","choices":[{"delta":{"content":"Hi"}}]}"#,
        "qwen",
    );
    assert_eq!(
        event_json(&line),
        serde_json::json!({"model": "qwen", "choices": [{"delta": {"content": "Hi"}}]})
    );
    assert_eq!(
        stream_line(b"data: [DONE]", "qwen"),
        Line::Done("data: [DONE]\n\n".into())
    );
    assert_eq!(stream_line(b"", "qwen"), Line::Skip);
    assert_eq!(stream_line(b": ping", "qwen"), Line::Skip);
    assert_eq!(stream_line(b"data: {broken", "qwen"), Line::Broken);
    assert_eq!(stream_line(b"data: [1,2]", "qwen"), Line::Broken);
    assert_eq!(stream_line(&[0xff, 0xfe], "qwen"), Line::Broken);
    assert!(matches!(
        stream_line(br#"error: {"error":{"message":"boom"}}"#, "qwen"),
        Line::Done(text) if text.starts_with("data: {\"error\"")
    ));
}

#[test]
fn a_whole_answer_gets_the_callers_model() {
    let json = rewrite(br#"{"model":"x","choices":[]}"#, "qwen").unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&json).unwrap(),
        serde_json::json!({"model": "qwen", "choices": []})
    );
    assert_eq!(rewrite(b"[]", "qwen"), None);
}

#[test]
fn runtime_errors_are_passed_on_short_and_on_one_line() {
    assert_eq!(
        runtime_message(r#"{"error":{"code":400,"message":"the request exceeds\nthe context"}}"#),
        "the request exceeds the context"
    );
    assert_eq!(runtime_message(&"x".repeat(1000)).len(), 300);
}

fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        map.insert(*name, HeaderValue::from_str(value).unwrap());
    }
    map
}

#[test]
fn only_local_programs_with_the_key_get_in() {
    let key = b"lbk-secret";
    let ok = |pairs: &[(&'static str, &str)]| check(&headers(pairs), 4000, key).is_none();
    assert!(ok(&[
        ("host", "127.0.0.1:4000"),
        ("authorization", "Bearer lbk-secret")
    ]));
    assert!(ok(&[
        ("host", "LocalHost:4000"),
        ("authorization", "bearer lbk-secret")
    ]));
    // Wrong or missing key.
    assert!(!ok(&[
        ("host", "127.0.0.1:4000"),
        ("authorization", "Bearer lbk-secreT")
    ]));
    assert!(!ok(&[
        ("host", "127.0.0.1:4000"),
        ("authorization", "Bearer ")
    ]));
    assert!(!ok(&[
        ("host", "127.0.0.1:4000"),
        ("authorization", "lbk-secret")
    ]));
    assert!(!ok(&[("host", "127.0.0.1:4000")]));
    // A web page, even with the key.
    assert!(!ok(&[
        ("host", "127.0.0.1:4000"),
        ("authorization", "Bearer lbk-secret"),
        ("origin", "https://example.com")
    ]));
    assert!(!ok(&[
        ("host", "127.0.0.1:4000"),
        ("authorization", "Bearer lbk-secret"),
        ("origin", "null")
    ]));
    // DNS rebinding: the page's own host name, or another port.
    assert!(!ok(&[
        ("host", "evil.example:4000"),
        ("authorization", "Bearer lbk-secret")
    ]));
    assert!(!ok(&[
        ("host", "127.0.0.1:4001"),
        ("authorization", "Bearer lbk-secret")
    ]));
    assert!(!ok(&[
        ("host", "127.0.0.1"),
        ("authorization", "Bearer lbk-secret")
    ]));
    assert!(!ok(&[("authorization", "Bearer lbk-secret")]));
}

#[test]
fn a_key_is_hex_with_a_prefix() {
    let key = new_key([0xab; 32]);
    assert_eq!(key.len(), 4 + 64);
    assert!(key.starts_with("lbk-abab"));
}

/// A stand-in for llama-server: answers every request on its port with `reply`, and
/// records the requests.
struct FakeRuntime {
    port: u16,
    seen: Arc<Mutex<Vec<String>>>,
}

impl FakeRuntime {
    fn start(reply: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let request = read_request(&mut stream);
                log.lock().unwrap().push(request);
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        Self { port, seen }
    }
}

/// Reads one HTTP request with a Content-Length body.
fn read_request(stream: &mut TcpStream) -> String {
    let mut data = Vec::new();
    let mut buf = [0; 4096];
    loop {
        let n = stream.read(&mut buf).unwrap_or(0);
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&data);
        if let Some(end) = text.find("\r\n\r\n") {
            let length = text[..end]
                .lines()
                .find_map(|l| {
                    let (name, value) = l.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())?
                })
                .unwrap_or(0);
            if data.len() >= end + 4 + length {
                break;
            }
        }
    }
    String::from_utf8_lossy(&data).into_owned()
}

/// Answers the API's asks the way the app would, from a thread of its own.
fn broker(runtime_port: u16, leases: Arc<AtomicUsize>) -> mpsc::UnboundedSender<Ask> {
    let (asks, mut receiver) = mpsc::unbounded::<Ask>();
    std::thread::spawn(move || {
        futures::executor::block_on(async move {
            while let Some(ask) = receiver.next().await {
                match ask {
                    Ask::Models(reply) => {
                        let _ = reply.send(vec![ModelEntry {
                            id: "qwen".into(),
                            created: 1,
                        }]);
                    }
                    Ask::Lease { model, reply } => {
                        let answer = match model.as_deref() {
                            None | Some("qwen") => {
                                let (lease, released) =
                                    Lease::new(runtime_port, "runtime-key".into(), "qwen".into());
                                leases.fetch_add(1, Ordering::SeqCst);
                                let leases = leases.clone();
                                std::thread::spawn(move || {
                                    let _ = futures::executor::block_on(released);
                                    leases.fetch_sub(1, Ordering::SeqCst);
                                });
                                Ok(lease)
                            }
                            Some("busy") => Err(Refusal::Busy {
                                running: "Qwen3 14B".into(),
                            }),
                            Some(other) => Err(Refusal::UnknownModel(other.into())),
                        };
                        let _ = reply.send(answer);
                    }
                }
            }
        });
    });
    asks
}

/// Sends a raw request to the API and reads the whole answer.
fn send(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    String::from_utf8_lossy(&answer).into_owned()
}

fn post(port: u16, body: &str) -> String {
    send(
        port,
        &format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: \
             Bearer lbk-test\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n{body}",
            body.len()
        ),
    )
}

fn api(runtime: &FakeRuntime, leases: Arc<AtomicUsize>) -> (Listening, u16) {
    let net = Net::new("test", Hosts::APP);
    let config = Config {
        port: 0,
        key: "lbk-test".into(),
    };
    let listening = start(&net, config, broker(runtime.port, leases)).unwrap();
    let port = listening.port();
    (listening, port)
}

fn wait_for(leases: &AtomicUsize, value: usize) {
    for _ in 0..100 {
        if leases.load(Ordering::SeqCst) == value {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("leases stayed at {}", leases.load(Ordering::SeqCst));
}

#[test]
fn models_are_listed() {
    let runtime = FakeRuntime::start("");
    let (_api, port) = api(&runtime, Arc::default());
    let answer = send(
        port,
        &format!(
            "GET /v1/models HTTP/1.1\r\nHost: localhost:{port}\r\nAuthorization: Bearer \
             lbk-test\r\nConnection: close\r\n\r\n"
        ),
    );
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    let body = answer.split("\r\n\r\n").nth(1).expect("a body");
    let listed: Value = serde_json::from_str(body).expect("JSON");
    assert_eq!(
        listed["data"],
        serde_json::json!([{"created": 1, "id": "qwen", "object": "model", "owned_by": "local"}])
    );
    assert!(!answer.to_ascii_lowercase().contains("access-control"));
}

#[test]
fn a_whole_answer_is_relayed_and_the_lease_given_back() {
    let runtime = FakeRuntime::start(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n\
         {\"model\":\"file.gguf\",\"choices\":[{\"message\":{\"role\":\"assistant\",\"content\":\"Hi\"}}]}",
    );
    let leases = Arc::new(AtomicUsize::new(0));
    let (_api, port) = api(&runtime, leases.clone());
    let answer = post(
        port,
        r#"{"model":"qwen","messages":[{"role":"user","content":"Hello"}],"slot_id":3}"#,
    );
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(answer.contains(r#""model":"qwen""#), "{answer}");
    assert!(answer.contains(r#""content":"Hi""#), "{answer}");
    wait_for(&leases, 0);
    let seen = runtime.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].contains("Bearer runtime-key"), "{}", seen[0]);
    assert!(!seen[0].contains("slot_id"), "{}", seen[0]);
    assert!(!seen[0].contains("lbk-test"), "{}", seen[0]);
}

#[test]
fn a_stream_is_relayed_event_by_event() {
    let runtime = FakeRuntime::start(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n\
         data: {\"model\":\"m\",\"choices\":[{\"delta\":{\"content\":\"A\"}}]}\n\n\
         data: {\"model\":\"m\",\"choices\":[{\"delta\":{\"content\":\"B\"}}]}\n\n\
         data: [DONE]\n\n",
    );
    let leases = Arc::new(AtomicUsize::new(0));
    let (_api, port) = api(&runtime, leases.clone());
    let answer = post(
        port,
        r#"{"messages":[{"role":"user","content":"Hello"}],"stream":true}"#,
    );
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(answer.contains("text/event-stream"), "{answer}");
    let a = answer.find(r#""content":"A""#).unwrap();
    let b = answer.find(r#""content":"B""#).unwrap();
    let done = answer.find("data: [DONE]").unwrap();
    assert!(a < b && b < done, "{answer}");
    assert!(!answer.contains(r#""model":"m""#), "{answer}");
    wait_for(&leases, 0);
}

#[test]
fn a_runtime_error_before_the_stream_becomes_the_status() {
    let runtime = FakeRuntime::start(
        "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n\
         {\"error\":{\"code\":400,\"message\":\"the request exceeds the available context size\"}}",
    );
    let leases = Arc::new(AtomicUsize::new(0));
    let (_api, port) = api(&runtime, leases.clone());
    let answer = post(
        port,
        r#"{"messages":[{"role":"user","content":"Hello"}],"stream":true}"#,
    );
    assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
    assert!(
        answer.contains("exceeds the available context size"),
        "{answer}"
    );
    wait_for(&leases, 0);
}

#[test]
fn refusals_have_their_status() {
    let runtime = FakeRuntime::start("");
    let (_api, port) = api(&runtime, Arc::default());
    let busy = post(
        port,
        r#"{"model":"busy","messages":[{"role":"user","content":"x"}]}"#,
    );
    assert!(busy.starts_with("HTTP/1.1 503"), "{busy}");
    assert!(
        busy.to_ascii_lowercase().contains("retry-after: 5"),
        "{busy}"
    );
    assert!(busy.contains("Qwen3 14B is writing a reply"), "{busy}");
    let unknown = post(
        port,
        r#"{"model":"llama","messages":[{"role":"user","content":"x"}]}"#,
    );
    assert!(unknown.starts_with("HTTP/1.1 404"), "{unknown}");
    let bad = post(
        port,
        r#"{"messages":[{"role":"user","content":"x"}],"tools":[{}]}"#,
    );
    assert!(bad.starts_with("HTTP/1.1 400"), "{bad}");
    assert!(runtime.seen.lock().unwrap().is_empty());
}

#[test]
fn bad_requests_never_reach_the_runtime() {
    let runtime = FakeRuntime::start("");
    let (_api, port) = api(&runtime, Arc::default());
    let header = |extra: &str| {
        send(
            port,
            &format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{extra}\
                 Content-Length: 2\r\nConnection: close\r\n\r\n{{}}"
            ),
        )
    };
    let no_key = header("Content-Type: application/json\r\n");
    assert!(no_key.starts_with("HTTP/1.1 401"), "{no_key}");
    let page = header(
        "Authorization: Bearer lbk-test\r\nOrigin: http://evil.example\r\nContent-Type: \
         application/json\r\n",
    );
    assert!(page.starts_with("HTTP/1.1 403"), "{page}");
    let text = header("Authorization: Bearer lbk-test\r\nContent-Type: text/plain\r\n");
    assert!(text.starts_with("HTTP/1.1 415"), "{text}");
    let unknown = send(
        port,
        &format!(
            "GET /slots HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer \
             lbk-test\r\nConnection: close\r\n\r\n"
        ),
    );
    assert!(unknown.starts_with("HTTP/1.1 404"), "{unknown}");
    let huge = send(
        port,
        &format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: \
             Bearer lbk-test\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n",
            serve::MAX_BODY + 1
        ),
    );
    assert!(huge.starts_with("HTTP/1.1 413"), "{huge}");
    assert!(runtime.seen.lock().unwrap().is_empty());
}

#[test]
fn a_port_in_use_is_reported() {
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let net = Net::new("test", Hosts::APP);
    let (asks, _receiver) = mpsc::unbounded();
    let result = start(
        &net,
        Config {
            port,
            key: "k".into(),
        },
        asks,
    );
    assert!(matches!(result, Err(StartError::Port { port: p, .. }) if p == port));
}

#[test]
fn stopping_the_api_closes_the_port() {
    let runtime = FakeRuntime::start("");
    let (api, port) = api(&runtime, Arc::default());
    drop(api);
    for _ in 0..100 {
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("port {port} is still taken");
}

#[test]
fn a_caller_hanging_up_stops_the_runtime_and_gives_the_lease_back() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let runtime_port = listener.local_addr().unwrap().port();
    let runtime_stopped = Arc::new(AtomicUsize::new(0));
    let stopped = runtime_stopped.clone();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        read_request(&mut stream);
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n";
        if stream.write_all(head.as_bytes()).is_err() {
            return;
        }
        // Writes until the other side is gone, like a model that would go on for a while.
        for _ in 0..1000 {
            let event = "data: {\"choices\":[{\"delta\":{\"content\":\"x\"}}]}\n\n";
            if stream.write_all(event.as_bytes()).is_err() {
                stopped.store(1, Ordering::SeqCst);
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    let leases = Arc::new(AtomicUsize::new(0));
    let net = Net::new("test", Hosts::APP);
    let config = Config {
        port: 0,
        key: "lbk-test".into(),
    };
    let api = start(&net, config, broker(runtime_port, leases.clone())).unwrap();
    let port = api.port();
    let body = r#"{"messages":[{"role":"user","content":"x"}],"stream":true}"#;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .write_all(
            format!(
                "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: \
                 Bearer lbk-test\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
        .unwrap();
    let mut first = [0; 256];
    let n = stream.read(&mut first).unwrap();
    assert!(String::from_utf8_lossy(&first[..n]).starts_with("HTTP/1.1 200"));
    wait_for(&leases, 1);
    drop(stream);
    wait_for(&leases, 0);
    wait_for(&runtime_stopped, 1);
}
