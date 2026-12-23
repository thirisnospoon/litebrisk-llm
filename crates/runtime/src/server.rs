//! Starting and stopping `llama-server` (docs/adr/0002-inference-runtime.md).

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{self, BufReader};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use domain::fit::DeviceUsage;
use futures_channel::oneshot;
use net::{Cancel, LocalError, Net};
use platform::job::Job;

use crate::buffers::Buffers;
use crate::planner::{HELPER_CACHE, next_line};

/// Lines of the server's log kept to explain a crash. They stay in memory and are shown
/// only when the server stops on its own; they are never written to disk.
const LOG_LINES: usize = 20;
const LOG_LINE_CHARS: usize = 300;
/// What is read of one line; the rest of a longer one is dropped.
const LOG_LINE_BYTES: usize = 16 * 1024;
/// Percent of the files the runtime may read before the weights: headers, twice, and its own
/// libraries.
const HEADERS: u64 = 4;
const KEY_FILE: &str = "server.key";

/// What to start.
#[derive(Debug, Clone)]
pub struct Launch {
    /// The runtime folder, such as `runtimes\b12977-cpu`.
    pub runtime: PathBuf,
    pub model: PathBuf,
    pub model_size: u64,
    pub context: u32,
    /// Keep everything on the processor (`-dev none`).
    pub cpu_only: bool,
    /// The file that lets the model read images (ADR 0014).
    pub projector: Option<PathBuf>,
    /// Where the key file is written for the moment the server needs it.
    pub key_dir: PathBuf,
    /// Where slots may be saved (ADR 0019); `None` turns saving off.
    pub readings_dir: Option<PathBuf>,
    /// A small model with the same tokenizer that guesses ahead (ADR 0020).
    pub helper: Option<PathBuf>,
    /// Told how far the load is.
    pub progress: LoadProgress,
}

/// How much of the model's files a starting server has read.
#[derive(Debug, Clone, Default)]
pub struct LoadProgress(Arc<AtomicU8>);

impl LoadProgress {
    /// `None` while nothing is known: before the reading starts, and for good when the
    /// runtime maps the file into memory, as it does on the processor.
    pub fn percent(&self) -> Option<u8> {
        Some(self.0.load(Ordering::Relaxed)).filter(|p| *p > 0)
    }

    fn set(&self, read: u64, total: u64) {
        self.0.store(percent_read(read, total), Ordering::Relaxed);
    }
}

/// 0 below [`HEADERS`] percent. Never 100: after the last byte the runtime still prepares the
/// context, and it reads a little more than the files.
fn percent_read(read: u64, total: u64) -> u8 {
    let percent = read.saturating_mul(100) / total.max(1);
    if percent < HEADERS {
        0
    } else {
        percent.min(99) as u8
    }
}

/// A running server. Dropping it ends the process.
#[derive(Debug)]
pub struct Server {
    job: Job,
    pid: u32,
    port: u16,
    key: String,
    on_processor: bool,
    reads_images: bool,
    /// The helper it was started with (ADR 0020).
    helper: Option<PathBuf>,
    buffers: Arc<Mutex<Buffers>>,
}

/// How a server stopped when nobody asked it to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exited {
    pub code: Option<i32>,
    /// The last lines it printed.
    pub log: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("llama.cpp could not be started: {0}")]
    Spawn(io::Error),
    #[error("llama.cpp stopped while loading the model (exit code {})", code_text(.0.code))]
    Exited(Exited),
    #[error("the model did not finish loading within {} seconds", .0.as_secs())]
    TimedOut(Duration),
    #[error("{0}")]
    Net(LocalError),
    #[error("cancelled")]
    Cancelled,
}

fn code_text(code: Option<i32>) -> String {
    code.map_or_else(|| "unknown".to_owned(), |c| c.to_string())
}

impl Server {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Whether the model runs on the processor only: because it was asked to, or because
    /// the graphics card could not load it.
    pub fn on_processor(&self) -> bool {
        self.on_processor
    }

    /// Whether the model was loaded with its projector and so reads images.
    pub fn reads_images(&self) -> bool {
        self.reads_images
    }

    /// Whether the model was loaded with its helper.
    pub fn helped(&self) -> bool {
        self.helper.is_some()
    }

    /// The helper's file, which the runtime keeps open while it runs.
    pub fn helper(&self) -> Option<&Path> {
        self.helper.as_deref()
    }

    /// What the model takes on each device, measured by llama.cpp while it loaded: system
    /// memory first, then each graphics card. Empty if the log reported no buffers.
    pub fn measured(&self) -> Vec<DeviceUsage> {
        self.buffers.lock().map(|b| b.usage()).unwrap_or_default()
    }

    /// The key requests to it need. Besides the chat, only the app's local API gets it, to
    /// pass a caller's request on (ADR 0012).
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Ends the process now.
    pub fn stop(self) {
        drop(self.job);
    }
}

/// Starts the server and waits until the model is loaded. The second value resolves when
/// the process ends, however that happens. Cancelling ends the process.
pub fn start(
    net: &Net,
    launch: Launch,
    cancel: &Cancel,
) -> impl Future<Output = Result<(Server, oneshot::Receiver<Exited>), StartError>> + use<> {
    let net = net.clone();
    let cancel = cancel.clone();
    async move {
        let mut launch = launch;
        // The runtime refuses to start with a save folder that does not exist; without one
        // it only cannot save readings.
        if let Some(dir) = &launch.readings_dir
            && std::fs::create_dir_all(dir).is_err()
        {
            launch.readings_dir = None;
        }
        // A helper the runtime cannot load (another tokenizer inside, not enough memory at
        // this moment) is dropped before anything else is tried: the model alone is what
        // the user asked for.
        if launch.helper.is_some() {
            match start_retrying_port(&net, &launch, &cancel).await {
                Err(StartError::Exited(_)) => launch.helper = None,
                other => return other,
            }
        }
        match start_on_any(&net, &launch, &cancel).await {
            // A projector this runtime cannot load: the model still answers in text
            // (ADR 0014).
            Err(StartError::Exited(_)) if launch.projector.is_some() => {
                let text_only = Launch {
                    projector: None,
                    ..launch.clone()
                };
                start_on_any(&net, &text_only, &cancel).await
            }
            other => other,
        }
    }
}

async fn start_on_any(
    net: &Net,
    launch: &Launch,
    cancel: &Cancel,
) -> Result<(Server, oneshot::Receiver<Exited>), StartError> {
    let first = start_retrying_port(net, launch, cancel).await;
    // A graphics driver that lists a device and then fails to load the model onto it:
    // the processor can still run it (ADR 0009).
    match first {
        Err(StartError::Exited(_)) if !launch.cpu_only => {
            let on_processor = Launch {
                cpu_only: true,
                ..launch.clone()
            };
            start_once(net, &on_processor, cancel).await
        }
        other => other,
    }
}

/// A port taken between picking it and the server binding it makes the server exit at
/// once; one more try with another port covers that.
async fn start_retrying_port(
    net: &Net,
    launch: &Launch,
    cancel: &Cancel,
) -> Result<(Server, oneshot::Receiver<Exited>), StartError> {
    match start_once(net, launch, cancel).await {
        Err(StartError::Exited(exited)) if exited.log.iter().any(|l| l.contains("bind")) => {
            start_once(net, launch, cancel).await
        }
        other => other,
    }
}

async fn start_once(
    net: &Net,
    launch: &Launch,
    cancel: &Cancel,
) -> Result<(Server, oneshot::Receiver<Exited>), StartError> {
    let mut raw = [0u8; 32];
    platform::secret::random(&mut raw).map_err(StartError::Spawn)?;
    let key: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    let key_file = launch.key_dir.join(KEY_FILE);
    // A file left by a crash holds a key nothing uses any more.
    let _ = std::fs::remove_file(&key_file);
    platform::secret::write_private(&key_file, key.as_bytes()).map_err(StartError::Spawn)?;

    let result = spawn_and_wait(net, launch, &key_file, key, cancel).await;
    // The server reads the key once, at start.
    let _ = std::fs::remove_file(&key_file);
    result
}

async fn spawn_and_wait(
    net: &Net,
    launch: &Launch,
    key_file: &Path,
    key: String,
    cancel: &Cancel,
) -> Result<(Server, oneshot::Receiver<Exited>), StartError> {
    let port = free_port().map_err(StartError::Spawn)?;
    let mut command = Command::new(launch.runtime.join("llama-server.exe"));
    command
        .args(arguments(launch, port, key_file))
        .env_clear()
        .current_dir(&launch.runtime)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    // llama-server reads every option from a LLAMA_ARG_* variable as well; nothing is
    // inherited, so only the flags above apply.
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", root);
    }
    command.env("PATH", &launch.runtime);
    let job = Job::new().map_err(StartError::Spawn)?;
    let mut child = job.spawn(&mut command).map_err(StartError::Spawn)?;
    let pid = child.id();
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| StartError::Spawn(io::Error::other("no log pipe")))?;

    let log = Arc::new(Mutex::new(VecDeque::with_capacity(LOG_LINES)));
    let (exit_tx, mut exit_rx) = oneshot::channel();
    let kept = log.clone();
    let buffers = Arc::new(Mutex::new(Buffers::default()));
    let measured = buffers.clone();
    std::thread::Builder::new()
        .name("runtime-log".into())
        .spawn(move || {
            // The pipe closes when the process ends.
            let mut stderr = BufReader::new(stderr);
            let mut line = Vec::new();
            while next_line(&mut stderr, &mut line, LOG_LINE_BYTES) {
                let line = plain(&String::from_utf8_lossy(&line));
                if let Ok(mut buffers) = measured.lock() {
                    buffers.read(&line);
                }
                let line: String = line.trim_end().chars().take(LOG_LINE_CHARS).collect();
                if let Ok(mut lines) = kept.lock() {
                    if lines.len() == LOG_LINES {
                        lines.pop_front();
                    }
                    lines.push_back(line);
                }
            }
            let code = child.wait().ok().and_then(|s| s.code());
            let log = kept
                .lock()
                .map(|l| l.iter().cloned().collect())
                .unwrap_or_default();
            let _ = exit_tx.send(Exited { code, log });
        })
        .map_err(StartError::Spawn)?;

    let size = |file: &Option<PathBuf>| {
        file.as_ref()
            .and_then(|f| std::fs::metadata(f).ok())
            .map_or(0, |m| m.len())
    };
    let to_read = launch
        .model_size
        .saturating_add(size(&launch.helper))
        .saturating_add(size(&launch.projector));
    let limit = load_limit(to_read);
    let started = Instant::now();
    loop {
        if let Ok(Some(exited)) = exit_rx.try_recv() {
            return Err(StartError::Exited(exited));
        }
        match net
            .local_status(port, "/health", Duration::from_secs(2))
            .await
        {
            Ok(200) => break,
            // Loading (503) or not listening yet.
            Ok(_) | Err(LocalError::Unreachable) => {}
            Err(e) => return Err(StartError::Net(e)),
        }
        if cancel.is_cancelled() {
            return Err(StartError::Cancelled);
        }
        if started.elapsed() > limit {
            drop(job);
            return Err(StartError::TimedOut(limit));
        }
        // A process that just ended says so above on the next turn.
        if let Ok(read) = platform::process::bytes_read(pid) {
            launch.progress.set(read, to_read);
        }
        net.wait(Duration::from_millis(100)).await;
    }
    Ok((
        Server {
            job,
            pid,
            port,
            key,
            on_processor: launch.cpu_only,
            reads_images: launch.projector.is_some(),
            helper: launch.helper.clone(),
            buffers,
        },
        exit_rx,
    ))
}

/// The flags, and nothing else (ADR 0002).
fn arguments(launch: &Launch, port: u16, key_file: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = Vec::new();
    let mut add = |a: &str| args.push(a.into());
    add("--host");
    add("127.0.0.1");
    add("--port");
    add(&port.to_string());
    add("--no-webui");
    add("--cors-origins");
    add("localhost");
    add("--no-cors-credentials");
    add("--parallel");
    add("1");
    // The level that reports the size of every buffer the model is loaded into, which is
    // what the app shows as the model's memory. It adds about 30 lines per reply and none
    // per token, and none of them hold the prompt or the reply.
    add("-lv");
    add("4");
    // Said in the model's thinking when a reply's thinking budget runs out, so that it
    // answers instead of stopping mid-thought.
    add("--reasoning-budget-message");
    add("\n\nTime is up; I will answer now with what I have.\n");
    add("-c");
    add(&launch.context.to_string());
    if launch.cpu_only {
        add("-dev");
        add("none");
    }
    if launch.projector.is_some() && launch.cpu_only {
        // The projector picks a graphics card on its own otherwise.
        add("--no-mmproj-offload");
    }
    if let Some(projector) = &launch.projector {
        args.push("--mmproj".into());
        args.push(projector.clone().into());
    }
    if let Some(dir) = &launch.readings_dir {
        args.push("--slot-save-path".into());
        args.push(dir.into());
    }
    if let Some(helper) = &launch.helper {
        // It follows the model's devices, `-dev none` included. Its KV cache is as long as
        // the model's; q8_0 halves it and guesses as well, and the plan counts it so.
        args.push("--spec-type".into());
        args.push("draft-simple".into());
        args.push("--spec-draft-type-k".into());
        args.push(HELPER_CACHE[1].into());
        args.push("--spec-draft-type-v".into());
        args.push(HELPER_CACHE[3].into());
        // Guesses the helper is unsure of are mostly thrown away and cost a pass each
        // (ADR 0020, measured).
        args.push("--spec-draft-p-min".into());
        args.push("0.6".into());
        args.push("--spec-draft-model".into());
        args.push(helper.clone().into());
    }
    args.push("--api-key-file".into());
    args.push(key_file.into());
    args.push("-m".into());
    args.push(launch.model.clone().into());
    args
}

/// 60 seconds, and 10 more for every gigabyte of model: a large file on a slow disk loads
/// slowly, and a stuck load should still end.
fn load_limit(model_size: u64) -> Duration {
    Duration::from_secs(60 + 10 * model_size.div_ceil(1 << 30))
}

/// `line` without terminal color codes (`ESC [ ... m`), which llama-server adds to its log.
pub(crate) fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // Skip to the final byte of the sequence: a letter.
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn free_port() -> io::Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch() -> Launch {
        Launch {
            runtime: r"C:\rt".into(),
            model: r"C:\models\m.gguf".into(),
            model_size: 1 << 30,
            context: 4096,
            cpu_only: false,
            projector: None,
            key_dir: r"C:\data".into(),
            readings_dir: None,
            helper: None,
            progress: LoadProgress::default(),
        }
    }

    #[test]
    fn progress_starts_with_the_weights_and_never_says_done() {
        assert_eq!(percent_read(0, 1000), 0);
        assert_eq!(percent_read(20, 1000), 0);
        assert_eq!(percent_read(500, 1000), 50);
        assert_eq!(percent_read(1300, 1000), 99);
        assert_eq!(percent_read(5, 0), 99);
        let progress = LoadProgress::default();
        assert_eq!(progress.percent(), None);
        let seen = progress.clone();
        progress.set(1, 4);
        assert_eq!(seen.percent(), Some(25));
    }

    #[test]
    fn a_helper_is_passed_only_when_there_is_one() {
        let flags = |launch: &Launch| -> Vec<String> {
            arguments(launch, 5000, Path::new(r"C:\data\server.key"))
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let alone = flags(&launch());
        assert!(!alone.iter().any(|a| a.starts_with("--spec")));
        let with = Launch {
            helper: Some(r"C:\models\small.gguf".into()),
            ..launch()
        };
        let args = flags(&with);
        let at = args.iter().position(|a| a == "--spec-type").unwrap();
        assert_eq!(args[at + 1], "draft-simple");
        let at = args
            .iter()
            .position(|a| a == "--spec-draft-type-v")
            .unwrap();
        assert_eq!(args[at + 1], "q8_0");
        let at = args.iter().position(|a| a == "--spec-draft-p-min").unwrap();
        assert_eq!(args[at + 1], "0.6");
        let at = args.iter().position(|a| a == "--spec-draft-model").unwrap();
        assert_eq!(args[at + 1], r"C:\models\small.gguf");
    }

    #[test]
    fn readings_are_saved_only_where_the_app_says() {
        let flags = |launch: &Launch| -> Vec<String> {
            arguments(launch, 5000, Path::new(r"C:\data\server.key"))
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        assert!(!flags(&launch()).iter().any(|a| a == "--slot-save-path"));
        let with = Launch {
            readings_dir: Some(r"C:\data\readings".into()),
            ..launch()
        };
        let args = flags(&with);
        let at = args.iter().position(|a| a == "--slot-save-path").unwrap();
        assert_eq!(args[at + 1], r"C:\data\readings");
    }

    #[test]
    fn a_projector_is_passed_and_kept_on_the_processor_with_the_model() {
        let flags = |launch: &Launch| -> Vec<String> {
            arguments(launch, 5000, Path::new(r"C:\data\server.key"))
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        assert!(!flags(&launch()).iter().any(|a| a.contains("mmproj")));
        let with = Launch {
            projector: Some(r"C:\models\mmproj-F16.gguf".into()),
            ..launch()
        };
        let args = flags(&with);
        let at = args.iter().position(|a| a == "--mmproj").unwrap();
        assert_eq!(args[at + 1], r"C:\models\mmproj-F16.gguf");
        assert!(!args.iter().any(|a| a == "--no-mmproj-offload"));
        let cpu = Launch {
            cpu_only: true,
            ..with
        };
        assert!(flags(&cpu).iter().any(|a| a == "--no-mmproj-offload"));
    }

    #[test]
    fn processor_only_hides_the_graphics_card() {
        let flags = |launch: &Launch| -> Vec<String> {
            arguments(launch, 5000, Path::new(r"C:\data\server.key"))
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        assert!(!flags(&launch()).iter().any(|a| a == "-dev"));
        let cpu = Launch {
            cpu_only: true,
            ..launch()
        };
        let args = flags(&cpu);
        let at = args.iter().position(|a| a == "-dev").unwrap();
        assert_eq!(args[at + 1], "none");
    }

    #[test]
    fn the_server_gets_only_the_agreed_flags() {
        let args: Vec<String> = arguments(&launch(), 5000, Path::new(r"C:\data\server.key"))
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        for forbidden in [
            "--tools",
            "--agent",
            "--mcp",
            "--ui-mcp-proxy",
            "--webui-mcp-proxy",
            "--connect",
            "--log-prompts-dir",
            "--api-key",
            "--props",
            "--metrics",
        ] {
            assert!(
                !args
                    .iter()
                    .any(|a| a == forbidden || a.starts_with("--mcp")),
                "{forbidden} in {args:?}"
            );
        }
        let pair = |flag: &str| {
            let at = args.iter().position(|a| a == flag).unwrap();
            args[at + 1].clone()
        };
        assert_eq!(pair("--host"), "127.0.0.1");
        assert_eq!(pair("--port"), "5000");
        assert_eq!(pair("--cors-origins"), "localhost");
        assert_eq!(pair("--api-key-file"), r"C:\data\server.key");
        // Higher levels log each request's body, which holds the conversation.
        assert_eq!(pair("-lv"), "4");
        assert!(args.contains(&"--no-webui".to_owned()));
        assert!(args.contains(&"--no-cors-credentials".to_owned()));
    }

    #[test]
    fn color_codes_are_removed_from_the_log() {
        assert_eq!(
            plain("\u{1b}[34m0.01.678\u{1b}[0m \u{1b}[32mI \u{1b}[0mslot select"),
            "0.01.678 I slot select"
        );
        assert_eq!(plain("plain \u{1b}"), "plain ");
        assert_eq!(plain("Привет"), "Привет");
    }

    #[test]
    fn the_load_limit_grows_with_the_file() {
        assert_eq!(load_limit(0), Duration::from_secs(60));
        assert_eq!(load_limit(600 << 20), Duration::from_secs(70));
        assert_eq!(load_limit(20 << 30), Duration::from_secs(260));
    }
}
