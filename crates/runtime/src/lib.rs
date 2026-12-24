//! llama.cpp runtimes: installing the pinned build into the data folder (ADR 0003), the
//! models the app offers to download (ADR 0008), and
//! asking its planner what a model needs (ADR 0004); starting the server and streaming replies
//! from it (ADR 0002).

mod architectures;
mod bench;
mod buffers;
mod chat;
mod context;
mod diagnose;
mod models;
mod package;
mod planner;
mod remote;
mod remote_chat;
mod server;
mod slots;
mod unpack;

use std::future::Future;
use std::io;
use std::path::PathBuf;

use net::{Cancel, Download, DownloadError, Net, Progress};

pub use architectures::{Support, support};
pub use bench::{Speed, measure_speed};
pub use chat::{ChatError, Delta, Finished, Message, Role, Sampling, ThinkingArg, reply};
pub use context::{
    Turn, asks_room, count_tokens, earlier_asks, repeating, reply_room, room_to_go_on, trim_point,
};
pub use diagnose::{Diagnosis, diagnose};
pub use models::{ModelDownloadError, PICKS, Pick, Source, download_model};
pub use package::{Archive, Backend, CPU, CUDA, CUDA_MIN_DRIVER, Package, VULKAN, for_machine};
pub use planner::{Gpu, HelperTarget, Plan, PlanError, Target, estimate, plan, plan_with_helper};
pub use remote::{Head, HeaderCache, plan_header};
pub use remote_chat::{MAX_REMOTE_MODELS, RemoteModel, remote_models, remote_reply};
pub use server::{Exited, Launch, LoadProgress, Server, StartError, start};
pub use slots::{restore_reading, save_reading};
pub use unpack::UnpackError;

/// Where runtimes and their downloads live in the data folder.
#[derive(Debug, Clone)]
pub struct Layout {
    pub runtimes: PathBuf,
    pub downloads: PathBuf,
    pub models: PathBuf,
}

/// What an install is doing, for its progress bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Downloading(Progress),
    Unpacking,
}

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error(
        "not enough free space: llama.cpp needs {needed} MB and the drive has {free} MB free",
        needed = .needed / 1_000_000,
        free = .free / 1_000_000
    )]
    NoSpace { needed: u64, free: u64 },
    #[error("the download failed: {0}")]
    Download(#[from] DownloadError),
    #[error("llama.cpp could not be unpacked: {0}")]
    Unpack(#[from] UnpackError),
    #[error("cannot prepare the data folder: {0}")]
    Disk(io::Error),
}

impl Layout {
    /// The folder of an installed package, if it is complete.
    pub fn installed(&self, package: &Package) -> Option<PathBuf> {
        let dir = self.runtimes.join(package.dir_name());
        package
            .files()
            .all(|f| dir.join(f).is_file())
            .then_some(dir)
    }

    /// Bytes earlier, unfinished downloads left, which the next attempt resumes from.
    pub fn downloaded(&self, package: &Package) -> u64 {
        package
            .archives
            .iter()
            .map(|a| std::fs::metadata(self.part_file(a)).map_or(0, |m| m.len().min(a.size)))
            .sum()
    }

    fn part_file(&self, archive: &Archive) -> PathBuf {
        self.downloads.join(format!("{}.part", archive.name()))
    }
}

/// Downloads, checks and unpacks `package`, returning its folder. An interrupted install
/// resumes the download next time; a finished one leaves no archive behind.
pub fn install<P>(
    net: &Net,
    layout: &Layout,
    package: &'static Package,
    progress: P,
    cancel: &Cancel,
) -> impl Future<Output = Result<PathBuf, InstallError>> + use<P>
where
    P: Fn(Stage) + Clone + Send + Sync + 'static,
{
    let net = net.clone();
    let layout = layout.clone();
    let cancel = cancel.clone();
    async move {
        if let Some(dir) = layout.installed(package) {
            return Ok(dir);
        }
        for dir in [&layout.runtimes, &layout.downloads] {
            std::fs::create_dir_all(dir).map_err(InstallError::Disk)?;
        }
        check_space(&layout, package)?;

        // One archive after another; progress counts them as one download.
        let total = package.size();
        let mut before = 0;
        let mut parts = Vec::with_capacity(package.archives.len());
        for archive in package.archives {
            let part = layout.part_file(archive);
            let report = progress.clone();
            net.download(
                Download {
                    url: archive.url.to_owned(),
                    size: archive.size,
                    sha256: archive.sha256,
                    part: part.clone(),
                },
                move |p| {
                    report(Stage::Downloading(Progress {
                        done: before + p.done,
                        total,
                    }));
                },
                &cancel,
            )
            .await?;
            before += archive.size;
            parts.push(part);
        }

        progress(Stage::Unpacking);
        let (reply, answer) = futures_channel::oneshot::channel();
        let runtimes = layout.runtimes.clone();
        let archives = parts.clone();
        std::thread::Builder::new()
            .name("unpack".into())
            .spawn(move || {
                let _ = reply.send(unpack::unpack(&archives, package, &runtimes));
            })
            .map_err(InstallError::Disk)?;
        let dir = answer
            .await
            .map_err(|_| InstallError::Disk(io::Error::other("the unpack thread stopped")))??;
        // The archives are only needed to unpack; a leftover costs space and nothing else.
        for part in &parts {
            let _ = std::fs::remove_file(part);
        }
        Ok(dir)
    }
}

fn check_space(layout: &Layout, package: &Package) -> Result<(), InstallError> {
    let have = layout.downloaded(package);
    let needed = package.size() - have + package.unpacked;
    let free = platform::disk::free_space(&layout.downloads).map_err(InstallError::Disk)?;
    if free < needed {
        return Err(InstallError::NoSpace { needed, free });
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use sha2::Digest;

    use super::*;
    use crate::unpack::tests::{Dir, TEST, TEST_ARCHIVE, zip_bytes};

    /// Serves `bytes` to every request on the loopback address.
    pub(crate) fn serve(bytes: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/test.zip", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                    line.clear();
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    bytes.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&bytes);
            }
        });
        url
    }

    pub(crate) fn block_on<F: Future>(f: F) -> F::Output {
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

    #[test]
    fn installs_a_package_end_to_end() {
        let dir = Dir::new("install");
        let zip = zip_bytes(&[("llama-server.exe", b"s"), ("ggml.dll", b"g")], true);
        let archives: &'static [Archive] = Box::leak(Box::new([Archive {
            url: Box::leak(serve(zip.clone()).into_boxed_str()),
            size: zip.len() as u64,
            sha256: sha2::Sha256::digest(&zip).into(),
            ..TEST_ARCHIVE
        }]));
        let package: &'static Package = Box::leak(Box::new(Package { archives, ..TEST }));
        let layout = Layout {
            runtimes: dir.0.join("runtimes"),
            downloads: dir.0.join("downloads"),
            models: dir.0.join("models"),
        };
        let net = Net::new("test", net::Hosts::LOCAL_TEST);
        let stages = Arc::new(Mutex::new(Vec::new()));
        let seen = stages.clone();
        let installed = block_on(install(
            &net,
            &layout,
            package,
            move |s| seen.lock().unwrap().push(s),
            &Cancel::new(),
        ))
        .unwrap();
        assert_eq!(layout.installed(package), Some(installed.clone()));
        assert_eq!(std::fs::read(installed.join("ggml.dll")).unwrap(), b"g");
        assert_eq!(std::fs::read_dir(&layout.downloads).unwrap().count(), 0);
        assert_eq!(stages.lock().unwrap().last(), Some(&Stage::Unpacking));
    }

    #[test]
    fn a_runtime_with_a_file_missing_is_not_installed() {
        let dir = Dir::new("partial-install");
        let layout = Layout {
            runtimes: dir.0.clone(),
            downloads: dir.0.clone(),
            models: dir.0.clone(),
        };
        let runtime = dir.0.join(TEST.dir_name());
        std::fs::create_dir_all(&runtime).unwrap();
        std::fs::write(runtime.join("llama-server.exe"), b"s").unwrap();
        assert_eq!(layout.installed(&TEST), None);
        std::fs::write(runtime.join("ggml.dll"), b"g").unwrap();
        assert_eq!(layout.installed(&TEST), Some(runtime));
    }

    /// Starts the real server, streams a reply, stops one mid-way and checks the runtime
    /// stopped generating, then checks a killed server is reported:
    /// `LITEBRISK_TEST_RUNTIME_DIR=<runtimes\b12977-cpu> LITEBRISK_TEST_GGUF=<model>
    /// cargo test -p runtime -- --ignored --nocapture`
    #[test]
    #[ignore = "needs an installed runtime and a model file"]
    fn chats_with_a_real_server() {
        use std::time::{Duration, Instant};

        let runtime = std::env::var_os("LITEBRISK_TEST_RUNTIME_DIR").expect("runtime dir");
        let model =
            std::path::PathBuf::from(std::env::var_os("LITEBRISK_TEST_GGUF").expect("model"));
        let dir = Dir::new("server");
        let net = Net::new("test", net::Hosts::APP);
        let launch = Launch {
            runtime: runtime.into(),
            model_size: std::fs::metadata(&model).unwrap().len(),
            model,
            context: 4096,
            cpu_only: false,
            projector: None,
            key_dir: dir.0.clone(),
            readings_dir: Some(dir.0.clone()),
            helper: None,
            progress: LoadProgress::default(),
        };
        let progress = launch.progress.clone();
        let started = Instant::now();
        let (server, exited) = block_on(start(&net, launch, &Cancel::new())).unwrap();
        println!(
            "ready after {:?}, {:?}% read",
            started.elapsed(),
            progress.percent()
        );
        assert!(
            !dir.0.join("server.key").exists(),
            "the key file must be gone"
        );
        let measured = server.measured();
        println!("measured {measured:?}");
        assert!(measured.iter().map(|d| d.usage.weights).sum::<u64>() > 0);

        let speed = block_on(measure_speed(&net, &server, &Cancel::new())).unwrap();
        println!("speed {speed:?}");
        assert!(speed.read > 0.0 && speed.write > 0.0);

        let ask = |text: &str| vec![Message::text(Role::User, text.to_owned())];
        let content = Arc::new(Mutex::new(String::new()));
        let seen = content.clone();
        let finished = block_on(reply(
            &net,
            &server,
            &ask("Say hello in five words. /no_think"),
            Sampling {
                temperature: 0.7,
                thinking: ThinkingArg::Enabled {
                    on: false,
                    budget: None,
                },
            },
            move |d| {
                if let Delta::Content(t) = d {
                    seen.lock().unwrap().push_str(&t);
                }
            },
            &Cancel::new(),
        ))
        .unwrap();
        println!("reply {:?}, {finished:?}", content.lock().unwrap());
        assert!(!content.lock().unwrap().trim().is_empty());

        // A reply that ends the conversation is gone on with, not started over.
        let content = Arc::new(Mutex::new(String::new()));
        let seen = content.clone();
        let mut unfinished = ask("List the first eight planets from the Sun, one per line.");
        unfinished.push(Message::text(
            Role::Assistant,
            "Mercury\nVenus\nEarth\n".to_owned(),
        ));
        block_on(reply(
            &net,
            &server,
            &unfinished,
            Sampling {
                temperature: 0.0,
                thinking: ThinkingArg::Enabled {
                    on: false,
                    budget: None,
                },
            },
            move |d| {
                if let Delta::Content(t) = d {
                    seen.lock().unwrap().push_str(&t);
                }
            },
            &Cancel::new(),
        ))
        .unwrap();
        println!("the rest {:?}", content.lock().unwrap());
        assert!(content.lock().unwrap().starts_with("Mars"));

        // Stop a long reply once it is going.
        let cancel = Cancel::new();
        let seen = Arc::new(Mutex::new(0usize));
        let stop = cancel.clone();

        let result = block_on(reply(
            &net,
            &server,
            &ask("Count from 1 to 2000, one number per line. /no_think"),
            Sampling {
                temperature: 0.7,
                thinking: ThinkingArg::Enabled {
                    on: false,
                    budget: None,
                },
            },
            move |_| {
                let mut n = seen.lock().unwrap();
                *n += 1;
                if *n == 20 {
                    stop.cancel();
                }
            },
            &cancel,
        ));
        assert!(
            matches!(result, Err(ChatError::Local(net::LocalError::Cancelled))),
            "{result:?}"
        );

        // With one slot, the next reply can start only if the stopped one ended.
        let first = Arc::new(Mutex::new(None));
        let (mark, asked) = (first.clone(), Instant::now());
        block_on(reply(
            &net,
            &server,
            &ask("Say OK. /no_think"),
            Sampling {
                temperature: 0.7,
                thinking: ThinkingArg::Enabled {
                    on: false,
                    budget: None,
                },
            },
            move |_| {
                mark.lock().unwrap().get_or_insert(asked.elapsed());
            },
            &Cancel::new(),
        ))
        .unwrap();
        let first = first.lock().unwrap().expect("a reply");
        println!("first piece after a stop: {first:?}");
        assert!(first < Duration::from_secs(3));

        let pid = server.pid();
        server.stop();
        let exited = block_on(exited).unwrap();
        println!("stopped: {exited:?}");
        assert!(
            std::process::Command::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/NH"])
                .output()
                .map(|o| !String::from_utf8_lossy(&o.stdout).contains("llama-server"))
                .unwrap()
        );
    }

    /// Starts the real server with a helper, then with a file that is not a model as the
    /// helper, which must be dropped rather than fail the load. Same variables as above.
    #[test]
    #[ignore = "needs an installed runtime and a model file"]
    fn a_helper_is_used_or_dropped() {
        let runtime = std::env::var_os("LITEBRISK_TEST_RUNTIME_DIR").expect("runtime dir");
        let model =
            std::path::PathBuf::from(std::env::var_os("LITEBRISK_TEST_GGUF").expect("model"));
        let dir = Dir::new("helper");
        let net = Net::new("test", net::Hosts::APP);
        let launch = |helper: std::path::PathBuf| Launch {
            runtime: runtime.clone().into(),
            model_size: std::fs::metadata(&model).unwrap().len(),
            model: model.clone(),
            context: 4096,
            cpu_only: false,
            projector: None,
            key_dir: dir.0.clone(),
            readings_dir: None,
            helper: Some(helper),
            progress: LoadProgress::default(),
        };
        let (server, _) = block_on(start(&net, launch(model.clone()), &Cancel::new())).unwrap();
        assert!(server.helped());
        server.stop();

        let junk = dir.0.join("junk.gguf");
        std::fs::write(&junk, b"not a model").unwrap();
        let (server, _) = block_on(start(&net, launch(junk), &Cancel::new())).unwrap();
        assert!(!server.helped());
        let speed = block_on(measure_speed(&net, &server, &Cancel::new())).unwrap();
        assert!(speed.write > 0.0);
        server.stop();
    }
}
