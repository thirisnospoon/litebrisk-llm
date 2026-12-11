use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};

use super::*;
use crate::{Cancel, Hosts};

/// What the test server does with a request, given its Range start if any.
type Handler = dyn Fn(Option<u64>, &mut TcpStream) + Send + Sync;

/// A one-thread HTTP/1.1 server on the loopback address.
pub(crate) struct Server {
    pub(crate) url: String,
    requests: Arc<Mutex<Vec<Option<u64>>>>,
}

impl Server {
    pub(crate) fn start(
        handler: impl Fn(Option<u64>, &mut TcpStream) + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file.zip", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        let handler: Arc<Handler> = Arc::new(handler);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut range = None;
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        range = v.trim().trim_end_matches('-').parse().ok();
                    }
                }
                seen.lock().unwrap().push(range);
                let handler = handler.clone();
                std::thread::spawn(move || handler(range, &mut stream));
            }
        });
        Self { url, requests }
    }
}

fn body() -> Vec<u8> {
    (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect()
}

fn sha(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Serves `bytes`, honouring Range requests.
fn serve(bytes: Vec<u8>) -> impl Fn(Option<u64>, &mut TcpStream) + Send + Sync {
    move |range, stream| {
        let from = range.unwrap_or(0) as usize;
        let head = match range {
            Some(_) => format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                bytes.len() - from,
                from,
                bytes.len() - 1,
                bytes.len()
            ),
            None => format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            ),
        };
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&bytes[from..]);
    }
}

/// Polls a future to completion on this thread; the network thread wakes it.
pub(crate) fn block_on<F: std::future::Future>(f: F) -> F::Output {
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

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir()
            .join("litebrisk-net-tests")
            .join(format!("{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn part(&self) -> PathBuf {
        self.0.join("file.zip.part")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn net() -> Net {
    Net::new("test", Hosts::LOCAL_TEST)
}

fn fetch(net: &Net, url: &str, part: &Path, bytes: &[u8]) -> Result<(), DownloadError> {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let seen = reports.clone();
    let result = block_on(net.download(
        Download {
            url: url.to_owned(),
            size: bytes.len() as u64,
            sha256: sha(bytes),
            part: part.to_path_buf(),
        },
        move |p| seen.lock().unwrap().push(p),
        &Cancel::new(),
    ));
    let reports = reports.lock().unwrap();
    assert!(
        reports.windows(2).all(|w| w[0].done <= w[1].done),
        "progress went back"
    );
    if result.is_ok() {
        assert_eq!(reports.last().map(|p| p.done), Some(bytes.len() as u64));
    }
    result
}

#[test]
fn downloads_and_verifies_a_file() {
    let dir = Dir::new("plain");
    let server = Server::start(serve(body()));
    fetch(&net(), &server.url, &dir.part(), &body()).unwrap();
    assert_eq!(std::fs::read(dir.part()).unwrap(), body());
}

#[test]
fn resumes_from_a_partial_file() {
    let dir = Dir::new("resume");
    std::fs::write(dir.part(), &body()[..100_000]).unwrap();
    let server = Server::start(serve(body()));
    fetch(&net(), &server.url, &dir.part(), &body()).unwrap();
    assert_eq!(std::fs::read(dir.part()).unwrap(), body());
    assert_eq!(*server.requests.lock().unwrap(), [Some(100_000)]);
}

#[test]
fn starts_over_when_the_server_ignores_the_range() {
    let dir = Dir::new("no-range");
    std::fs::write(dir.part(), b"stale bytes from somewhere else").unwrap();
    let bytes = body();
    let server = Server::start(move |_, stream| serve(bytes.clone())(None, stream));
    fetch(&net(), &server.url, &dir.part(), &body()).unwrap();
    assert_eq!(std::fs::read(dir.part()).unwrap(), body());
}

#[test]
fn a_complete_part_file_is_only_verified() {
    let dir = Dir::new("complete");
    std::fs::write(dir.part(), body()).unwrap();
    fetch(
        &net(),
        "http://127.0.0.1:9/never-contacted",
        &dir.part(),
        &body(),
    )
    .unwrap();
}

#[test]
fn wrong_bytes_are_deleted() {
    let dir = Dir::new("wrong");
    let mut other = body();
    other[1234] ^= 1;
    let server = Server::start(serve(other));
    let result = fetch(&net(), &server.url, &dir.part(), &body());
    assert!(matches!(result, Err(DownloadError::Damaged)), "{result:?}");
    assert!(!dir.part().exists());
}

#[test]
fn a_wrong_size_is_refused_before_reading() {
    let dir = Dir::new("size");
    let server = Server::start(serve(body()[..1000].to_vec()));
    let result = fetch(&net(), &server.url, &dir.part(), &body());
    assert!(matches!(result, Err(DownloadError::Damaged)), "{result:?}");
}

#[test]
fn more_bytes_than_pinned_stop_the_download() {
    let dir = Dir::new("too-long");
    let server = Server::start(|_, stream| {
        // No Content-Length: the body runs until the server closes the connection.
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
        let _ = stream.write_all(&body());
        let _ = stream.write_all(b"and then some");
    });
    let result = fetch(&net(), &server.url, &dir.part(), &body());
    assert!(matches!(result, Err(DownloadError::Damaged)), "{result:?}");
    assert!(!dir.part().exists());
}

#[test]
fn a_cut_connection_keeps_what_arrived() {
    let dir = Dir::new("cut");
    let server = Server::start(|_, stream| {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body().len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&body()[..50_000]);
    });
    let result = fetch(&net(), &server.url, &dir.part(), &body());
    assert!(
        matches!(
            result,
            Err(DownloadError::Interrupted | DownloadError::Network { .. })
        ),
        "{result:?}"
    );
    assert_eq!(std::fs::read(dir.part()).unwrap(), &body()[..50_000]);
}

#[test]
fn an_error_status_is_reported() {
    let dir = Dir::new("404");
    let server = Server::start(|_, stream| {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
    });
    let result = fetch(&net(), &server.url, &dir.part(), &body());
    assert!(
        matches!(result, Err(DownloadError::Http { status: 404, .. })),
        "{result:?}"
    );
}

#[test]
fn unknown_hosts_and_redirects_to_them_are_refused() {
    let dir = Dir::new("hosts");
    let result = fetch(&net(), "http://localhost:9/x", &dir.part(), &body());
    assert!(
        matches!(result, Err(DownloadError::HostNotAllowed(_))),
        "{result:?}"
    );

    let server = Server::start(|_, stream| {
        let _ = stream.write_all(
            b"HTTP/1.1 302 Found\r\nLocation: http://localhost:9/elsewhere\r\nContent-Length: 0\r\n\r\n",
        );
    });
    let result = fetch(&net(), &server.url, &dir.part(), &body());
    assert!(
        matches!(result, Err(DownloadError::Network { .. })),
        "{result:?}"
    );
}

#[test]
fn offline_means_no_connection() {
    let dir = Dir::new("offline");
    let server = Server::start(serve(body()));
    let net = net();
    net.set_offline(true);
    let result = fetch(&net, &server.url, &dir.part(), &body());
    assert!(matches!(result, Err(DownloadError::Offline)), "{result:?}");
    assert!(server.requests.lock().unwrap().is_empty());
}

#[test]
fn cancel_stops_a_stalled_download_at_once() {
    let dir = Dir::new("cancel");
    let server = Server::start(|_, stream| {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            body().len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&body()[..10_000]);
        std::thread::sleep(Duration::from_secs(20));
    });
    let net = net();
    let cancel = Cancel::new();
    let download = net.download(
        Download {
            url: server.url,
            size: body().len() as u64,
            sha256: sha(&body()),
            part: dir.part(),
        },
        |_| {},
        &cancel,
    );
    let canceller = cancel;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        canceller.cancel();
    });
    let started = Instant::now();
    let result = block_on(download);
    assert!(
        matches!(result, Err(DownloadError::Cancelled)),
        "{result:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_wrong_range_answer_clears_the_part_file() {
    let dir = Dir::new("bad-range");
    std::fs::write(dir.part(), &body()[..100_000]).unwrap();
    let bytes = body();
    // Answers every range request from byte 5, not the byte asked for.
    let server = Server::start(move |_, stream| {
        let head = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes 5-{}/{}\r\nConnection: close\r\n\r\n",
            bytes.len() - 5,
            bytes.len() - 1,
            bytes.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&bytes[5..]);
    });
    let result = fetch(&net(), &server.url, &dir.part(), &body());
    assert!(
        matches!(result, Err(DownloadError::Http { status: 206, .. })),
        "{result:?}"
    );
    assert!(!dir.part().exists());
}
