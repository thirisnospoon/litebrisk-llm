use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;

use super::*;
use crate::download::tests::{Server, block_on};
use crate::{Cancel, Hosts};

fn answer(body: &'static [u8], status: &'static str) -> impl Fn(Option<u64>, &mut TcpStream) {
    move |_, stream| {
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(body);
    }
}

fn get(
    server: &Server,
    max_bytes: usize,
    first_bytes: Option<usize>,
) -> Result<Vec<u8>, FetchError> {
    let net = Net::new("test", Hosts::LOCAL_TEST);
    block_on(net.fetch(
        Fetch {
            url: server.url.clone(),
            max_bytes,
            first_bytes,
        },
        &Cancel::new(),
    ))
}

#[test]
fn reads_an_answer_within_its_cap() {
    let server = Server::start(answer(b"[1,2,3]", "200 OK"));
    assert_eq!(get(&server, 64, None).unwrap(), b"[1,2,3]");
}

#[test]
fn an_answer_over_its_cap_fails() {
    let server = Server::start(answer(b"0123456789", "200 OK"));
    assert!(matches!(
        get(&server, 4, None),
        Err(FetchError::TooLarge { max: 4, .. })
    ));
}

#[test]
fn the_first_bytes_are_cut_from_a_whole_answer() {
    let server = Server::start(answer(b"GGUF0123456789", "200 OK"));
    assert_eq!(get(&server, 64, Some(4)).unwrap(), b"GGUF");
}

#[test]
fn an_error_status_is_an_error() {
    let server = Server::start(answer(b"no", "404 Not Found"));
    let error = get(&server, 64, None).unwrap_err();
    assert!(error.is_not_found(), "{error:?}");
}

#[test]
fn nothing_is_sent_offline_or_to_other_hosts() {
    let net = Net::new("test", Hosts::APP);
    let fetch = |url: &str| Fetch {
        url: url.into(),
        max_bytes: 1,
        first_bytes: None,
    };
    let result = block_on(net.fetch(fetch("https://example.com/x"), &Cancel::new()));
    assert!(matches!(result, Err(FetchError::HostNotAllowed(h)) if h == "example.com"));
    net.set_offline(true);
    let result = block_on(net.fetch(fetch("https://huggingface.co/api/models"), &Cancel::new()));
    assert!(matches!(result, Err(FetchError::Offline)));
}

/// Answers one request with `answer`, and sends back the request's header lines.
fn one_request(answer: String) -> (String, mpsc::Receiver<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (seen, heard) = mpsc::channel();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                break;
            }
            lines.push(line.trim_end().to_ascii_lowercase());
        }
        let _ = seen.send(lines);
        let _ = stream.write_all(answer.as_bytes());
    });
    (format!("http://{addr}/api"), heard)
}

#[test]
fn the_token_goes_to_its_host_and_not_where_it_redirects() {
    let (target, target_heard) =
        one_request("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".into());
    let (first, first_heard) = one_request(format!(
        "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    ));
    let net = Net::new("test", Hosts::LOCAL_TEST);
    net.set_token(Some("hf_secret".into()));
    assert!(net.has_token());
    let body = block_on(net.fetch(
        Fetch {
            url: first,
            max_bytes: 64,
            first_bytes: None,
        },
        &Cancel::new(),
    ))
    .unwrap();
    assert_eq!(body, b"ok");
    let first = first_heard.recv().unwrap();
    assert!(
        first.contains(&"authorization: bearer hf_secret".to_owned()),
        "{first:?}"
    );
    // Another port is another origin: the redirect does not carry the token.
    let target = target_heard.recv().unwrap();
    assert!(
        !target.iter().any(|l| l.starts_with("authorization")),
        "{target:?}"
    );

    net.set_token(None);
    assert!(!net.has_token());
}
