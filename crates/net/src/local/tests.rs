use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::*;
use crate::Hosts;

/// Answers every connection with `respond`, after reading the request head and body.
fn serve(respond: impl Fn(&mut TcpStream) + Send + Sync + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let respond = Arc::new(respond);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let respond = respond.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; length];
                let _ = std::io::Read::read_exact(&mut reader, &mut body);
                respond(&mut stream);
            });
        }
    });
    port
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Wake, Waker};
    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut f = std::pin::pin!(f);
    loop {
        if let Poll::Ready(out) = f.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::park();
    }
}

fn net() -> Net {
    let net = Net::new("test", Hosts::APP);
    // Offline must not affect the app's own processes.
    net.set_offline(true);
    net
}

fn stream(port: u16, idle: Duration, cancel: &Cancel) -> (Result<(), LocalError>, Vec<String>) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let seen = lines.clone();
    let post = LocalPost {
        port,
        path: "/v1/chat/completions",
        bearer: "key".into(),
        body: b"{}".to_vec(),
        idle,
    };
    let result = block_on(net().local_stream(
        post,
        move |line| {
            seen.lock()
                .unwrap()
                .push(String::from_utf8(line.to_vec()).unwrap());
            true
        },
        cancel,
    ));
    let lines = lines.lock().unwrap().clone();
    (result, lines)
}

const HEAD: &[u8] =
    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";

#[test]
fn lines_arrive_whole_even_when_split_inside_a_character() {
    let port = serve(|s| {
        let _ = s.write_all(HEAD);
        let text = "data: \u{041f}\u{0440}\u{0438}\u{0432}\u{0435}\u{0442}\r\n\r\ndata: [DONE]\n";
        for byte in text.as_bytes() {
            let _ = s.write_all(&[*byte]);
            let _ = s.flush();
        }
    });
    let (result, lines) = stream(port, Duration::from_secs(5), &Cancel::new());
    result.unwrap();
    assert_eq!(lines, ["data: Привет", "", "data: [DONE]"]);
}

#[test]
fn an_error_answer_keeps_its_message() {
    let port = serve(|s| {
        let body = r#"{"error":{"code":401,"message":"Invalid API Key"}}"#;
        let _ = write!(
            s,
            "HTTP/1.1 401 Unauthorized\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
    });
    let (result, _) = stream(port, Duration::from_secs(5), &Cancel::new());
    match result {
        Err(LocalError::Status { status, body }) => {
            assert_eq!(status, 401);
            assert!(body.contains("Invalid API Key"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_silent_runtime_is_given_up_on() {
    let port = serve(|s| {
        let _ = s.write_all(HEAD);
        std::thread::sleep(Duration::from_secs(10));
    });
    let started = Instant::now();
    let (result, _) = stream(port, Duration::from_millis(300), &Cancel::new());
    assert!(matches!(result, Err(LocalError::Stalled(_))), "{result:?}");
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn cancel_closes_the_stream() {
    let port = serve(|s| {
        let _ = s.write_all(HEAD);
        let _ = s.write_all(b"data: one\n");
        std::thread::sleep(Duration::from_secs(10));
    });
    let cancel = Cancel::new();
    let c = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        c.cancel();
    });
    let started = Instant::now();
    let (result, lines) = stream(port, Duration::from_secs(30), &cancel);
    assert!(matches!(result, Err(LocalError::Cancelled)), "{result:?}");
    assert_eq!(lines, ["data: one"]);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn an_endless_line_is_refused() {
    let port = serve(|s| {
        let _ = s.write_all(HEAD);
        let chunk = vec![b'x'; 64 * 1024];
        for _ in 0..40 {
            if s.write_all(&chunk).is_err() {
                return;
            }
        }
    });
    let (result, _) = stream(port, Duration::from_secs(5), &Cancel::new());
    assert!(matches!(result, Err(LocalError::LineTooLong)), "{result:?}");
}

#[test]
fn nothing_listening_is_unreachable() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let status = block_on(net().local_status(port, "/health", Duration::from_secs(2)));
    assert!(matches!(status, Err(LocalError::Unreachable)), "{status:?}");
}

#[test]
fn a_status_is_read() {
    let port = serve(|s| {
        let _ = s.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n");
    });
    let status = block_on(net().local_status(port, "/health", Duration::from_secs(2)));
    assert_eq!(status.unwrap(), 503);
}

fn answer(port: u16, max: usize) -> Result<Vec<u8>, LocalError> {
    let post = LocalPost {
        port,
        path: "/tokenize",
        bearer: "key".into(),
        body: b"{}".to_vec(),
        idle: Duration::from_secs(5),
    };
    block_on(net().local_answer(post, max, &Cancel::new()))
}

#[test]
fn a_whole_answer_may_be_one_line_longer_than_a_streamed_one() {
    const LEN: usize = crate::lines::MAX_LINE * 2;
    let port = serve(|s| {
        let _ = s.write_all(HEAD);
        let _ = s.write_all(&vec![b'1'; LEN]);
    });
    assert_eq!(answer(port, LEN).unwrap().len(), LEN);
}

#[test]
fn a_whole_answer_past_its_limit_is_refused() {
    let port = serve(|s| {
        let _ = s.write_all(HEAD);
        let _ = s.write_all(&[b'1'; 4096]);
    });
    let result = answer(port, 4095);
    assert!(
        matches!(result, Err(LocalError::AnswerTooLong(4095))),
        "{result:?}"
    );
}
