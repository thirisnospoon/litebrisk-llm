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
    let ok = |pairs: &[(&'static str, &str)]| check(&headers(pairs), 4000, Some(key)).is_none();
    assert!(ok(&[
        ("host", "127.0.0.1:4000"),
        ("authorization", "Bearer lbk-secret")
    ]));
    assert!(ok(&[
        ("host", "LocalHost:4000"),
        ("authorization", "bearer lbk-secret")
    ]));
    assert!(ok(&[
        ("host", "[::1]:4000"),
        ("authorization", "Bearer lbk-secret")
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
                            size_bytes: 639_447_744,
                            architecture: Some("qwen3".into()),
                            size_label: Some("0.6B".into()),
                            quantization: Some("Q8_0".into()),
                            context_length: Some(40_960),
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
fn programs_that_find_localhost_at_ipv6_get_in_too() {
    let runtime = FakeRuntime::start("");
    let (_api, port) = api(&runtime, Arc::default());
    // A machine without IPv6 on the loopback has only the 127.0.0.1 listener.
    let Ok(mut stream) = TcpStream::connect(("::1", port)) else {
        return;
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream
        .write_all(
            format!(
                "GET /v1/models HTTP/1.1\r\nHost: localhost:{port}\r\nAuthorization: Bearer \
                 lbk-test\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        )
        .unwrap();
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    let answer = String::from_utf8_lossy(&answer);
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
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

mod compat {
    use super::*;
    use crate::compat::{Kind, Step, Translate, parse as parse_compat, rfc3339};

    #[test]
    fn a_chat_is_rebuilt_from_its_fields_and_options() {
        let asked = parse_compat(
            br#"{"model":"qwen:latest","messages":[{"role":"system","content":"Be brief."},
                {"role":"user","content":"Hi"}],"think":"high","keep_alive":"5m",
                "options":{"temperature":0.2,"top_k":40,"num_predict":-1,"num_ctx":99999,
                "stop":["END"],"seed":3,"repeat_penalty":1.1}}"#,
            Kind::Chat,
        )
        .unwrap();
        assert_eq!(asked.model.as_deref(), Some("qwen"));
        assert!(asked.stream, "this style streams unless told not to");
        let expected: Value = serde_json::from_str(
            r#"{"messages":[{"role":"system","content":"Be brief."},{"role":"user","content":"Hi"}],
                "stream":true,"temperature":0.2,"repeat_penalty":1.1,"top_k":40,"stop":["END"],
                "seed":3,"chat_template_kwargs":{"enable_thinking":true},"cache_prompt":true}"#,
        )
        .unwrap();
        assert_eq!(asked.upstream.unwrap(), expected);
    }

    #[test]
    fn generate_is_a_chat_of_system_and_prompt_and_empty_only_loads() {
        let asked = parse_compat(
            br#"{"model":"qwen","prompt":"Why?","system":"Short.","stream":false,
                "options":{"num_predict":20},"context":[1,2,3]}"#,
            Kind::Generate,
        )
        .unwrap();
        assert!(!asked.stream);
        let upstream = asked.upstream.unwrap();
        assert_eq!(upstream["messages"][0]["role"], "system");
        assert_eq!(upstream["messages"][1]["content"], "Why?");
        assert_eq!(upstream["max_tokens"], 20);
        let load = parse_compat(br#"{"model":"qwen"}"#, Kind::Generate).unwrap();
        assert!(load.upstream.is_none());
        let load = parse_compat(br#"{"model":"qwen","messages":[]}"#, Kind::Chat).unwrap();
        assert!(load.upstream.is_none());
    }

    #[test]
    fn what_cannot_be_honoured_is_refused() {
        for (body, kind) in [
            (r#"{"prompt":"x","images":["aGk="]}"#, Kind::Generate),
            (
                r#"{"messages":[{"role":"user","content":"x","images":["aGk="]}]}"#,
                Kind::Chat,
            ),
            (
                r#"{"messages":[{"role":"user","content":"x"}],"tools":[{"type":"function"}]}"#,
                Kind::Chat,
            ),
            (r#"{"prompt":"x","raw":true}"#, Kind::Generate),
            (r#"{"prompt":"x","suffix":"y"}"#, Kind::Generate),
            (
                r#"{"prompt":"x","options":{"temperature":9}}"#,
                Kind::Generate,
            ),
            (
                r#"{"prompt":"x","options":{"num_predict":0}}"#,
                Kind::Generate,
            ),
            (r#"{"prompt":"x","think":5}"#, Kind::Generate),
        ] {
            assert!(parse_compat(body.as_bytes(), kind).is_err(), "{body}");
        }
        // Programs that always send these fields, empty, are not refused.
        assert!(
            parse_compat(
                br#"{"prompt":"x","images":[],"format":"","tools":null}"#,
                Kind::Generate
            )
            .is_ok()
        );
    }

    #[test]
    fn the_stream_becomes_lines_and_the_last_one_has_the_counts() {
        let mut t = Translate::new(Kind::Chat, "qwen".into(), true);
        let Step::Out(first) =
            t.line(br#"data: {"choices":[{"delta":{"reasoning_content":"Hm"}}]}"#)
        else {
            panic!("a piece")
        };
        let first: Value = serde_json::from_str(&first).unwrap();
        assert_eq!(first["message"]["thinking"], "Hm");
        assert_eq!(first["message"]["content"], "");
        assert_eq!(first["done"], false);
        let Step::Out(second) = t.line(br#"data: {"choices":[{"delta":{"content":"Hi"}}]}"#) else {
            panic!("a piece")
        };
        assert!(second.ends_with('\n'));
        assert_eq!(
            t.line(
                br#"data: {"choices":[{"delta":{},"finish_reason":"length"}],
                "timings":{"prompt_n":12,"prompt_ms":30.5,"predicted_n":5,"predicted_ms":100}}"#
            ),
            Step::Skip
        );
        let Step::Done(last) = t.line(b"data: [DONE]") else {
            panic!("the end")
        };
        let last: Value = serde_json::from_str(&last).unwrap();
        assert_eq!(last["done"], true);
        assert_eq!(last["done_reason"], "length");
        assert_eq!(last["prompt_eval_count"], 12);
        assert_eq!(last["prompt_eval_duration"], 30_500_000);
        assert_eq!(last["eval_count"], 5);
        assert_eq!(last["model"], "qwen");
        assert_eq!(t.line(b"data: {not json"), Step::Broken);
        assert!(matches!(
            t.line(br#"error: {"error":{"message":"out of memory"}}"#),
            Step::Failed(m) if m == "out of memory"
        ));
    }

    #[test]
    fn a_whole_answer_gathers_everything_in_one_line() {
        let mut t = Translate::new(Kind::Generate, "qwen".into(), false);
        assert_eq!(
            t.line(br#"data: {"choices":[{"delta":{"content":"A"}}]}"#),
            Step::Skip
        );
        assert_eq!(
            t.line(br#"data: {"choices":[{"delta":{"content":"B"}}]}"#),
            Step::Skip
        );
        let Step::Done(last) = t.line(b"data: [DONE]") else {
            panic!("the end")
        };
        let last: Value = serde_json::from_str(&last).unwrap();
        assert_eq!(last["response"], "AB");
        assert_eq!(last["done_reason"], "stop");
    }

    #[test]
    fn times_are_utc_with_milliseconds() {
        let t = std::time::UNIX_EPOCH + Duration::from_millis(1_797_262_494_123);
        assert_eq!(rfc3339(t), "2026-12-14T15:34:54.123Z");
        assert_eq!(rfc3339(std::time::UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
    }

    fn compat_api(runtime: &FakeRuntime, leases: Arc<AtomicUsize>) -> (Listening, u16) {
        let net = Net::new("test", Hosts::APP);
        let listening = start_compat(&net, 0, broker(runtime.port, leases)).unwrap();
        let port = listening.port();
        (listening, port)
    }

    fn request(port: u16, method: &str, path: &str, extra: &str, body: &str) -> String {
        send(
            port,
            &format!(
                "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{extra}Content-Length: \
                 {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ),
        )
    }

    #[test]
    fn programs_without_a_key_get_answers_and_pages_do_not() {
        let runtime = FakeRuntime::start(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n\
             data: {\"choices\":[{\"delta\":{\"content\":\"A\"}}]}\n\n\
             data: {\"choices\":[{\"delta\":{\"content\":\"B\"}}]}\n\n\
             data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"timings\":{\"predicted_n\":2}}\n\n\
             data: [DONE]\n\n",
        );
        let leases = Arc::new(AtomicUsize::new(0));
        let (_api, port) = compat_api(&runtime, leases.clone());

        // curl -d sends a form content type; the style accepts it.
        let answer = request(
            port,
            "POST",
            "/api/chat",
            "Content-Type: application/x-www-form-urlencoded\r\n",
            r#"{"model":"qwen:latest","messages":[{"role":"user","content":"Hi"}]}"#,
        );
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        assert!(answer.contains("application/x-ndjson"), "{answer}");
        let a = answer.find(r#""content":"A""#).unwrap();
        let b = answer.find(r#""content":"B""#).unwrap();
        let done = answer.find(r#""done":true"#).unwrap();
        assert!(a < b && b < done, "{answer}");
        wait_for(&leases, 0);
        {
            let seen = runtime.seen.lock().unwrap();
            assert!(seen[0].contains(r#""stream":true"#), "{}", seen[0]);
            assert!(seen[0].contains("Bearer runtime-key"), "{}", seen[0]);
        }

        let whole = request(
            port,
            "POST",
            "/api/generate",
            "",
            r#"{"model":"qwen","prompt":"Hi","stream":false}"#,
        );
        assert!(whole.starts_with("HTTP/1.1 200"), "{whole}");
        let body: Value = serde_json::from_str(whole.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["response"], "AB");
        assert_eq!(body["eval_count"], 2);
        wait_for(&leases, 0);

        let tags = request(port, "GET", "/api/tags", "", "");
        let body: Value = serde_json::from_str(tags.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["models"][0]["name"], "qwen");
        assert_eq!(body["models"][0]["details"]["quantization_level"], "Q8_0");
        assert!(body["models"][0].get("digest").is_none());

        let show = request(port, "POST", "/api/show", "", r#"{"name":"qwen"}"#);
        let body: Value = serde_json::from_str(show.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["model_info"]["qwen3.context_length"], 40_960);

        let up = request(port, "GET", "/", "", "");
        assert!(up.starts_with("HTTP/1.1 200"), "{up}");
        let version = request(port, "GET", "/api/version", "", "");
        assert!(version.contains(r#""version":"0.9.0""#), "{version}");

        let page = request(
            port,
            "POST",
            "/api/chat",
            "Origin: https://example.com\r\n",
            r#"{"messages":[{"role":"user","content":"Hi"}]}"#,
        );
        assert!(page.starts_with("HTTP/1.1 403"), "{page}");
        assert!(page.contains(r#"{"error":"#), "{page}");
        let rebound = send(
            port,
            "GET /api/tags HTTP/1.1\r\nHost: evil.example:11434\r\nConnection: close\r\n\r\n",
        );
        assert!(rebound.starts_with("HTTP/1.1 403"), "{rebound}");
        let pull = request(port, "POST", "/api/pull", "", r#"{"model":"x"}"#);
        assert!(pull.starts_with("HTTP/1.1 404"), "{pull}");
        let unknown = request(
            port,
            "POST",
            "/api/chat",
            "",
            r#"{"model":"llama","messages":[{"role":"user","content":"x"}]}"#,
        );
        assert!(unknown.starts_with("HTTP/1.1 404"), "{unknown}");
        assert!(
            unknown.contains(r#"{"error":"there is no model named"#),
            "{unknown}"
        );
        // Requests that only load answer at once, without the runtime.
        let before = runtime.seen.lock().unwrap().len();
        let load = request(port, "POST", "/api/generate", "", r#"{"model":"qwen"}"#);
        assert!(load.contains(r#""done_reason":"load""#), "{load}");
        assert_eq!(runtime.seen.lock().unwrap().len(), before);
        wait_for(&leases, 0);
    }
}

mod tools {
    use super::*;
    use crate::compat::{Kind, Step, Translate, parse as parse_compat};

    const WEATHER: &str = r#"{"type":"function","function":{"name":"get_weather",
        "description":"Weather now","parameters":{"type":"object",
        "properties":{"city":{"type":"string"}},"required":["city"]},"strict":true}}"#;

    #[test]
    fn tools_and_schemas_reach_the_runtime_rebuilt() {
        let body = format!(
            r#"{{"messages":[{{"role":"user","content":"Weather in Kyiv?"}},
                {{"role":"assistant","content":null,"tool_calls":[{{"id":"c1","type":"function",
                  "function":{{"name":"get_weather","arguments":"{{\"city\":\"Kyiv\"}}"}},"x":1}}]}},
                {{"role":"tool","tool_call_id":"c1","content":"-3 C"}}],
              "tools":[{WEATHER}],"tool_choice":{{"type":"function","function":{{"name":"get_weather"}}}},
              "parallel_tool_calls":false,
              "response_format":{{"type":"json_schema","json_schema":{{"name":"answer",
                "schema":{{"type":"object"}},"strict":true}}}}}}"#
        );
        let chat = parse(body.as_bytes()).unwrap();
        let up = &chat.upstream;
        assert_eq!(up["tools"][0]["function"]["name"], "get_weather");
        assert!(up["tools"][0]["function"].get("strict").is_none());
        assert_eq!(up["tool_choice"]["function"]["name"], "get_weather");
        assert_eq!(up["parallel_tool_calls"], false);
        assert_eq!(up["response_format"]["json_schema"]["name"], "answer");
        assert_eq!(up["messages"][1]["tool_calls"][0]["id"], "c1");
        assert!(up["messages"][1]["tool_calls"][0].get("x").is_none());
        assert_eq!(up["messages"][2]["tool_call_id"], "c1");
    }

    #[test]
    fn tools_outside_the_limits_are_refused() {
        let named = |name: &str| {
            format!(
                r#"{{"messages":[{{"role":"user","content":"x"}}],"tools":[{{"type":"function","function":{{"name":"{name}"}}}}]}}"#
            )
        };
        assert!(parse(named("ok_name-1").as_bytes()).is_ok());
        for bad in ["", "has space", "dot.name", &"n".repeat(65)] {
            assert!(parse(named(bad).as_bytes()).is_err(), "{bad}");
        }
        let many = format!(
            r#"{{"messages":[{{"role":"user","content":"x"}}],"tools":[{}]}}"#,
            (0..65)
                .map(|i| format!(r#"{{"type":"function","function":{{"name":"t{i}"}}}}"#))
                .collect::<Vec<_>>()
                .join(",")
        );
        assert!(parse(many.as_bytes()).is_err());
        let huge = format!(
            r#"{{"messages":[{{"role":"user","content":"x"}}],"response_format":{{"type":"json_schema","json_schema":{{"schema":{{"description":"{}"}}}}}}}}"#,
            "x".repeat(300 * 1024)
        );
        assert!(parse(huge.as_bytes()).is_err());
        for bad in [
            r#"{"messages":[{"role":"user","content":"x"}],"tools":[{"type":"function","function":{"name":"a"}}],"tool_choice":{"type":"function","function":{"name":"b"}}}"#,
            r#"{"messages":[{"role":"user","content":"x"}],"response_format":{"type":"xml"}}"#,
            r#"{"messages":[{"role":"user","content":"x"}],"response_format":{"type":"json_schema","json_schema":{"schema":"nope"}}}"#,
            r#"{"messages":[{"role":"tool","content":"x"}]}"#,
            r#"{"messages":[{"role":"user","content":"x","tool_calls":[{"id":"1","type":"function","function":{"name":"a","arguments":"{}"}}]}]}"#,
            r#"{"messages":[{"role":"user","content":"x"}],"functions":[{"name":"a"}]}"#,
            r#"{"messages":[{"role":"user","content":"x"}],"tool_choice":"required"}"#,
        ] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_keyless_style_takes_format_and_tools() {
        let json = parse_compat(
            br#"{"messages":[{"role":"user","content":"x"}],"format":"json"}"#,
            Kind::Chat,
        )
        .unwrap();
        assert_eq!(
            json.upstream.unwrap()["response_format"]["type"],
            "json_object"
        );
        let schema = parse_compat(
            br#"{"prompt":"x","format":{"type":"object","properties":{"a":{"type":"integer"}}}}"#,
            Kind::Generate,
        )
        .unwrap();
        assert_eq!(
            schema.upstream.unwrap()["response_format"]["json_schema"]["schema"]["properties"]["a"]
                ["type"],
            "integer"
        );
        let body = format!(
            r#"{{"messages":[{{"role":"user","content":"Weather?"}},
                {{"role":"assistant","content":"","tool_calls":[{{"function":{{"name":"get_weather","arguments":{{"city":"Kyiv"}}}}}}]}},
                {{"role":"tool","tool_name":"get_weather","content":"-3 C"}}],"tools":[{WEATHER}]}}"#
        );
        let asked = parse_compat(body.as_bytes(), Kind::Chat).unwrap();
        let up = asked.upstream.unwrap();
        assert_eq!(up["messages"][1]["tool_calls"][0]["id"], "call_0");
        assert_eq!(
            up["messages"][1]["tool_calls"][0]["function"]["arguments"],
            r#"{"city":"Kyiv"}"#
        );
        assert_eq!(up["messages"][2]["role"], "tool");
        assert_eq!(up["messages"][2]["tool_call_id"], "call_0");
        assert!(parse_compat(br#"{"prompt":"x","format":3}"#, Kind::Generate).is_err());
    }

    #[test]
    fn streamed_call_pieces_become_one_call_with_object_arguments() {
        for stream in [true, false] {
            let mut t = Translate::new(Kind::Chat, "qwen".into(), stream);
            let pieces = [
                r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"x","type":"function","function":{"name":"get_weather","arguments":""}}]}}]}"#,
                r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"city\":"}}]}}]}"#,
                r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"Kyiv\"}"}}]}}]}"#,
                r#"data: {"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
            ];
            for piece in pieces {
                assert_eq!(t.line(piece.as_bytes()), Step::Skip);
            }
            let Step::Done(lines) = t.line(b"data: [DONE]") else {
                panic!("the end")
            };
            let lines: Vec<Value> = lines
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            let with_calls = &lines[0]["message"]["tool_calls"][0]["function"];
            assert_eq!(with_calls["name"], "get_weather");
            assert_eq!(with_calls["arguments"]["city"], "Kyiv");
            assert_eq!(lines.last().unwrap()["done"], true);
            assert_eq!(lines.len(), if stream { 2 } else { 1 });
        }
        let mut broken = Translate::new(Kind::Chat, "qwen".into(), true);
        broken.line(br#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"a","arguments":"{nope"}}]}}]}"#);
        assert!(matches!(broken.line(b"data: [DONE]"), Step::Failed(_)));
        let mut far = Translate::new(Kind::Chat, "qwen".into(), true);
        assert!(matches!(
            far.line(br#"data: {"choices":[{"delta":{"tool_calls":[{"index":999,"function":{"name":"a"}}]}}]}"#),
            Step::Failed(_)
        ));
    }
}
