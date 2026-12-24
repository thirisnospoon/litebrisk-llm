//! Asking llama.cpp's memory planner, `llama-fit-params`, what a model needs (ADR 0004),
//! and the longest context that fits the memory limit (ADR 0009).
//!
//! Two runs per estimate. The first lets the planner fit the model to this machine's free
//! memory and prints the settings it chose; it fails when nothing fits, or when the file is
//! not a model it can read. The second prints the memory each device would use for those
//! settings, and tells the two failures apart.
//!
//! The per-device line leaves out weights the processor backend copies into buffers of its
//! own (`CPU_REPACK`, which holds most of a Q4_K model on the processor). Only the verbose
//! log's memory table lists those, so the second run is verbose and the table's extra host
//! rows are added to the host's weights.

use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use domain::fit::{
    Device, DeviceUsage, Estimate, MIN_CONTEXT, Memory, PROBES, Placement, Usage, longest_context,
};
use platform::job::Job;

/// The planner answers in under a second for the models tried; this is for a stuck one.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Its answers are a line or two. More than this is not an answer.
const MAX_OUTPUT: u64 = 64 * 1024;
/// The verbose log is a line per tensor, about 300 KB for a 36-layer model; this leaves
/// room for models several times larger.
const MAX_LOG: u64 = 16 * 1024 * 1024;
/// Longer log lines are not table rows; only their start is read.
const MAX_LOG_LINE: usize = 4096;
const TABLE_ROW: &str = "common_memory_breakdown_print: |   - ";
const MAX_DEVICES: usize = 16;
const MIB: u64 = 1024 * 1024;
/// A petabyte: any figure above it is a misreading.
const MAX_MIB: u64 = 1 << 30;

#[derive(Debug, thiserror::Error)]
pub enum PlanError {
    #[error("the memory planner could not run: {0}")]
    Start(io::Error),
    #[error("the memory planner took longer than {} seconds", TIMEOUT.as_secs())]
    TimedOut,
    #[error(
        "llama.cpp cannot read this file: it is damaged or incomplete, or a kind of model \
         this version does not run"
    )]
    Unreadable,
    #[error("the memory planner's answer could not be read")]
    Unexpected,
    #[error("the start of the file could not be laid out for the memory planner: {0}")]
    Scratch(io::Error),
}

/// What a plan is for.
#[derive(Debug, Clone, Copy)]
pub struct Target {
    /// The context the user's setting asks for, capped at the model's maximum.
    pub wanted: u32,
    pub memory: Memory,
    /// Keep everything on the processor (`-dev none`).
    pub cpu_only: bool,
    /// The size of the projector loaded with the model, if any (ADR 0014). The planner does
    /// not take one, so its file size is added to what the planner says.
    pub projector: u64,
}

/// What a plan is for, with the helper the model would load with (ADR 0020).
#[derive(Debug, Clone)]
pub struct HelperTarget {
    pub target: Target,
    pub helper: Option<PathBuf>,
}

/// A plan: what the model needs at the longest context that fits, and the memory it was
/// planned against.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub estimate: Estimate,
    /// The target's memory, with the graphics cards' own memory as the planner found it.
    pub memory: Memory,
    /// The graphics cards the model would use; empty for the processor alone.
    pub gpus: Vec<Gpu>,
    /// What the helper adds, already in `estimate`; `None` when there is none or it does
    /// not fit beside the model.
    pub helper: Option<u64>,
}

/// The longest context up to `target.wanted` that fits the memory limit, and what the model
/// needs with it. Runs the planner four times; blocks for seconds, so call it off the UI
/// thread.
///
/// Whether a graphics card has memory of its own, which the limit then does not cover, is
/// what the runtime says about it, not a guess from its name or size (ADR 0009).
pub fn plan(runtime: &Path, model: &Path, target: Target) -> Result<Plan, PlanError> {
    let first_probe = printed(runtime, model, PROBES[0], None, target.cpu_only, &[])?;
    let second_probe = printed(runtime, model, PROBES[1], None, target.cpu_only, &[])?;
    let gpus = first_probe.gpus.clone();
    let own: u64 = gpus
        .iter()
        .filter(|g| !g.shared)
        .fold(0, |sum, g| sum.saturating_add(g.free));
    let memory = Memory {
        discrete_gpu: (own > 0).then_some(own),
        ..target.memory
    };
    let at = [
        (
            PROBES[0],
            first_probe.total().saturating_add(target.projector),
        ),
        (
            PROBES[1],
            second_probe.total().saturating_add(target.projector),
        ),
    ];
    let first = longest_context(at, memory.room(), target.wanted)
        .unwrap_or_else(|| MIN_CONTEXT.min(target.wanted));
    let mut estimate = self::estimate(runtime, model, first, target.cpu_only)?;
    estimate.add_projector(target.projector);
    // The line through two points can be off by a little; one step shorter settles it.
    if memory.counted(&estimate) > memory.limit && first > MIN_CONTEXT {
        let shorter = (first / 10 * 9 / 1024 * 1024).max(MIN_CONTEXT);
        estimate = self::estimate(runtime, model, shorter, target.cpu_only)?;
        estimate.add_projector(target.projector);
    }
    estimate.wanted = target.wanted;
    Ok(Plan {
        estimate,
        memory,
        gpus,
        helper: None,
    })
}

/// [`plan`], then the helper at the same context if both fit the limit. The context is
/// never shortened for the helper, and a helper the planner cannot read is left out.
pub fn plan_with_helper(
    runtime: &Path,
    model: &Path,
    target: HelperTarget,
) -> Result<Plan, PlanError> {
    let cpu_only = target.target.cpu_only;
    let mut plan = plan(runtime, model, target.target)?;
    let Some(helper) = target.helper else {
        return Ok(plan);
    };
    if plan.estimate.placement == Placement::None {
        return Ok(plan);
    }
    let Ok(alone) = estimate_with(
        runtime,
        &helper,
        plan.estimate.context,
        cpu_only,
        &HELPER_CACHE.map(OsStr::new),
    ) else {
        return Ok(plan);
    };
    if alone.placement == Placement::None {
        return Ok(plan);
    }
    let mut both = plan.estimate.clone();
    both.add(&alone);
    if plan.memory.holds(&both) {
        plan.estimate = both;
        plan.helper = Some(alone.total());
    }
    Ok(plan)
}

/// What the model in `model` needs at `context` tokens, using the planner in `runtime`.
/// Blocks for up to twice the timeout; call it off the UI thread.
pub fn estimate(
    runtime: &Path,
    model: &Path,
    context: u32,
    cpu_only: bool,
) -> Result<Estimate, PlanError> {
    estimate_with(runtime, model, context, cpu_only, &[])
}

/// The helper's KV cache type, as `llama-fit-params` takes it; the server takes the same
/// values as `--spec-draft-type-k/v` (ADR 0020).
pub(crate) const HELPER_CACHE: [&str; 4] = ["-ctk", "q8_0", "-ctv", "q8_0"];

/// [`estimate`] with more planner arguments, such as another KV cache type.
fn estimate_with(
    runtime: &Path,
    model: &Path,
    context: u32,
    cpu_only: bool,
    extra: &[&OsStr],
) -> Result<Estimate, PlanError> {
    let exe = runtime.join("llama-fit-params.exe");
    let ctx = context.to_string();
    let mut base: Vec<&OsStr> = vec![
        "-m".as_ref(),
        model.as_os_str(),
        "-c".as_ref(),
        ctx.as_ref(),
    ];
    if cpu_only {
        base.extend::<[&OsStr; 2]>(["-dev".as_ref(), "none".as_ref()]);
    }
    base.extend_from_slice(extra);

    let fitted = run(&exe, runtime, &base, TIMEOUT, false)?;
    let placement = if fitted.success {
        parse_fitted(&fitted.stdout, context)?
    } else {
        Placement::None
    };
    let layers = match placement {
        Placement::Split { gpu_layers } => Some(gpu_layers),
        Placement::Whole | Placement::None => None,
    };
    Ok(Estimate {
        context,
        wanted: context,
        placement,
        devices: printed(runtime, model, context, layers, cpu_only, extra)?.devices,
    })
}

struct Printed {
    devices: Vec<DeviceUsage>,
    gpus: Vec<Gpu>,
}

impl Printed {
    fn total(&self) -> u64 {
        self.devices
            .iter()
            .fold(0u64, |sum, d| sum.saturating_add(d.usage.total()))
    }
}

/// The memory per device with `gpu_layers` on the graphics card (all of them for `None`).
fn printed(
    runtime: &Path,
    model: &Path,
    context: u32,
    gpu_layers: Option<u32>,
    cpu_only: bool,
    extra: &[&OsStr],
) -> Result<Printed, PlanError> {
    let exe = runtime.join("llama-fit-params.exe");
    let ctx = context.to_string();
    let layers = gpu_layers.map_or_else(|| "-1".to_owned(), |n| n.to_string());
    // `-v` first: the graphics backend starts while the arguments are read, and logs what
    // it found only if verbose logging is already on by then.
    let mut args: Vec<&OsStr> = vec![
        "-v".as_ref(),
        "-m".as_ref(),
        model.as_os_str(),
        "-c".as_ref(),
        ctx.as_ref(),
        "-ngl".as_ref(),
        layers.as_ref(),
        "-fitp".as_ref(),
        "on".as_ref(),
    ];
    if cpu_only {
        args.extend::<[&OsStr; 2]>(["-dev".as_ref(), "none".as_ref()]);
    }
    args.extend_from_slice(extra);
    let printed = run(&exe, runtime, &args, TIMEOUT, true)?;
    if !printed.success {
        return Err(Error::Unreadable);
    }
    let mut devices = parse_devices(&printed.stdout)?;
    let extra = extra_host_weights(&printed.log.table)?;
    if extra > 0 {
        let host = devices.iter_mut().find(|d| d.device == Device::Host);
        match host {
            Some(host) => host.usage.weights = host.usage.weights.saturating_add(extra),
            None => devices.push(DeviceUsage {
                device: Device::Host,
                usage: Usage {
                    weights: extra,
                    ..Usage::default()
                },
            }),
        }
    }
    Ok(Printed {
        devices,
        gpus: printed.log.gpus,
    })
}

type Error = PlanError;

struct Ran {
    success: bool,
    stdout: Vec<u8>,
    /// What the log said, when it was asked for.
    log: Log,
}

/// What the planner's verbose log says that its printed numbers do not.
#[derive(Debug, Default, PartialEq)]
struct Log {
    /// The memory table's rows, without the log prefix: `Host | 1594 = 692 + 576 + 325 |`.
    table: Vec<String>,
    /// Vulkan devices by index, and whether each shares system memory.
    shared: Vec<(u32, bool)>,
    /// The graphics cards the planner put the model on.
    gpus: Vec<Gpu>,
}

/// A graphics card the planner used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gpu {
    /// The runtime's name for it, such as `Vulkan0`.
    pub device: String,
    /// The card's own name, such as `AMD Radeon(TM) 680M`.
    pub name: String,
    /// It borrows system memory instead of having its own (an integrated card).
    pub shared: bool,
    /// Memory free on it when the planner ran.
    pub free: u64,
}

/// Runs `exe` in a job of its own with a cleared environment, reading at most
/// [`MAX_OUTPUT`] of its output. The job ends the process if it outlives `timeout`.
fn run(
    exe: &Path,
    dir: &Path,
    args: &[&OsStr],
    timeout: Duration,
    log: bool,
) -> Result<Ran, PlanError> {
    let mut command = Command::new(exe);
    command
        .args(args)
        .env_clear()
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(if log { Stdio::piped() } else { Stdio::null() });
    // Windows itself needs this one to load system libraries; nothing else is passed on.
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", root);
    }
    let job = Job::new().map_err(PlanError::Start)?;
    let mut child = job.spawn(&mut command).map_err(PlanError::Start)?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| PlanError::Start(io::Error::other("no output pipe")))?;
    let stderr = child.stderr.take();
    let (done, finished) = mpsc::channel();
    std::thread::Builder::new()
        .name("planner".into())
        .spawn(move || {
            // The log is read on a thread of its own so that neither pipe fills and stalls
            // the planner.
            let log = stderr.map(|stderr| {
                std::thread::Builder::new()
                    .name("planner-log".into())
                    .spawn(move || {
                        let mut stderr = stderr;
                        let log = read_log(stderr.by_ref().take(MAX_LOG));
                        drain(&mut stderr);
                        log
                    })
            });
            let mut out = Vec::new();
            let read = stdout.by_ref().take(MAX_OUTPUT).read_to_end(&mut out);
            drain(&mut stdout);
            let status = child.wait();
            let log = match log {
                Some(Ok(thread)) => thread.join().unwrap_or_default(),
                Some(Err(e)) => {
                    let _ = done.send(Err(e));
                    return;
                }
                None => Log::default(),
            };
            let _ = done.send(read.and(status).map(|status| Ran {
                success: status.success(),
                stdout: out,
                log,
            }));
        })
        .map_err(PlanError::Start)?;
    match finished.recv_timeout(timeout) {
        Ok(ran) => ran.map_err(PlanError::Start),
        Err(_) => {
            // Closing the job ends the process, and with it the thread waiting on it.
            drop(job);
            Err(PlanError::TimedOut)
        }
    }
}

/// Reads the rest of a pipe and drops it: a program whose pipe is full waits forever.
fn drain(pipe: &mut impl Read) {
    let _ = io::copy(pipe, &mut io::sink());
}

/// Reads the next line of `log` into `line`, without its line break; what passes `max` bytes
/// is dropped. False at the end.
pub(crate) fn next_line(log: &mut impl BufRead, line: &mut Vec<u8>, max: usize) -> bool {
    line.clear();
    match log.by_ref().take(max as u64).read_until(b'\n', line) {
        Ok(0) | Err(_) => return false,
        Ok(_) => {}
    }
    if line.last() == Some(&b'\n') {
        line.pop();
        return true;
    }
    // Cut short at `max`, or the last line; a failure shows up at the next call.
    let _ = log.skip_until(b'\n');
    true
}

/// Reads the planner's log line by line, keeping only what [`Log`] holds.
fn read_log(log: impl Read) -> Log {
    let mut found = Log::default();
    let mut log = BufReader::new(log);
    let mut line = Vec::new();
    while next_line(&mut log, &mut line, MAX_LOG_LINE) {
        let Ok(text) = std::str::from_utf8(&line) else {
            continue;
        };
        log_line(&crate::server::plain(text), &mut found);
    }
    found
}

fn log_line(text: &str, log: &mut Log) {
    if let Some((_, row)) = text.split_once(TABLE_ROW) {
        if log.table.len() < MAX_DEVICES * 2 {
            log.table.push(row.trim().to_owned());
        }
    } else if let Some((_, rest)) = text.split_once("ggml_vulkan: ") {
        // `0 = AMD Radeon(TM) 680M (AMD proprietary driver) | uma: 1 | fp16: 1 | ...`
        let index = rest
            .split_once(" = ")
            .and_then(|(i, _)| i.trim().parse::<u32>().ok());
        let uma = rest
            .split('|')
            .find_map(|field| field.trim().strip_prefix("uma:"))
            .map(|v| v.trim() == "1");
        if let (Some(index), Some(uma)) = (index, uma)
            && log.shared.len() < MAX_DEVICES
        {
            log.shared.push((index, uma));
        }
    } else if let Some((_, rest)) = text.split_once("using device ") {
        // `Vulkan0 (AMD Radeon(TM) 680M) (unknown id) - 17360 MiB free`
        let Some((device, rest)) = rest.split_once(" (") else {
            return;
        };
        let name = rest.split_once(") (").map_or_else(
            || rest.split(" - ").next().unwrap_or("").trim_end_matches(')'),
            |(name, _)| name,
        );
        let free = rest
            .rsplit_once(" - ")
            .and_then(|(_, f)| f.trim().strip_suffix("MiB free"))
            .and_then(|f| f.trim().parse::<u64>().ok())
            .filter(|n| *n <= MAX_MIB);
        // A Vulkan device the log did not describe counts as sharing system memory, so the
        // limit covers it; other backends (CUDA) only run on cards with memory of their own.
        let shared = match device.strip_prefix("Vulkan") {
            Some(index) => index
                .parse::<u32>()
                .ok()
                .and_then(|i| log.shared.iter().find(|(j, _)| *j == i))
                .is_none_or(|(_, uma)| *uma),
            None => false,
        };
        if let Some(free) = free
            && log.gpus.len() < MAX_DEVICES
        {
            log.gpus.push(Gpu {
                device: device.trim().to_owned(),
                name: name.trim().to_owned(),
                shared,
                free: free * MIB,
            });
        }
    }
}

/// Weights in host-side buffers other than `Host` itself, such as `CPU_REPACK`. Rows for
/// graphics cards carry their free memory and a bracketed breakdown, and are not counted.
fn extra_host_weights(rows: &[String]) -> Result<u64, PlanError> {
    let mut extra: u64 = 0;
    for row in rows {
        let Some((name, figures)) = row.split_once('|') else {
            return Err(Error::Unexpected);
        };
        let name = name.trim();
        if name == "Host" || figures.contains('(') {
            continue;
        }
        let figures = figures.trim().trim_end_matches('|');
        let Some((_, parts)) = figures.split_once('=') else {
            continue;
        };
        let weights = parts
            .split('+')
            .next()
            .and_then(|w| w.trim().parse::<u64>().ok())
            .filter(|n| *n <= MAX_MIB)
            .ok_or(Error::Unexpected)?;
        extra = extra.saturating_add(weights * MIB);
    }
    Ok(extra)
}

/// The settings line, such as `-c 4096 -ngl -1`.
fn parse_fitted(stdout: &[u8], context: u32) -> Result<Placement, PlanError> {
    let text = std::str::from_utf8(stdout).map_err(|_| Error::Unexpected)?;
    let mut tokens = text.split_whitespace();
    let (mut ctx, mut layers) = (None, None);
    while let Some(flag) = tokens.next() {
        let value = tokens.next().ok_or(Error::Unexpected)?;
        match flag {
            "-c" => ctx = Some(value.parse::<u32>().map_err(|_| Error::Unexpected)?),
            "-ngl" => layers = Some(value.parse::<i64>().map_err(|_| Error::Unexpected)?),
            _ => {}
        }
    }
    // The context was set by the app, so the planner must have kept it.
    if ctx != Some(context) {
        return Err(Error::Unexpected);
    }
    match layers {
        Some(-1) => Ok(Placement::Whole),
        Some(n) => u32::try_from(n)
            .map(|gpu_layers| Placement::Split { gpu_layers })
            .map_err(|_| Error::Unexpected),
        None => Err(Error::Unexpected),
    }
}

/// Lines of `<device> <weights> <context> <compute>`, in MiB.
fn parse_devices(stdout: &[u8]) -> Result<Vec<DeviceUsage>, PlanError> {
    let text = std::str::from_utf8(stdout).map_err(|_| Error::Unexpected)?;
    let mut devices = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if devices.len() == MAX_DEVICES {
            return Err(Error::Unexpected);
        }
        let mut fields = line.rsplitn(4, ' ');
        let mut mib = || -> Result<u64, PlanError> {
            let n = fields
                .next()
                .and_then(|f| f.parse::<u64>().ok())
                .filter(|n| *n <= MAX_MIB)
                .ok_or(Error::Unexpected)?;
            Ok(n * MIB)
        };
        let (compute, context, weights) = (mib()?, mib()?, mib()?);
        let name = fields
            .next()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .ok_or(Error::Unexpected)?;
        devices.push(DeviceUsage {
            device: if name == "Host" {
                Device::Host
            } else {
                Device::Gpu(name.to_owned())
            },
            usage: Usage {
                weights,
                context,
                compute,
            },
        });
    }
    if devices.is_empty() {
        return Err(Error::Unexpected);
    }
    Ok(devices)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn reads_the_fitted_settings() {
        assert_eq!(
            parse_fitted(b"-c 4096 -ngl -1\n", 4096).unwrap(),
            Placement::Whole
        );
        assert_eq!(
            parse_fitted(b"-c 400000 -ngl 9", 400_000).unwrap(),
            Placement::Split { gpu_layers: 9 }
        );
        for bad in [
            &b""[..],
            b"-c 2048 -ngl -1",
            b"-c 4096",
            b"-c 4096 -ngl",
            b"-c 4096 -ngl -7",
            b"-c x -ngl -1",
            b"\xff",
        ] {
            assert!(parse_fitted(bad, 4096).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn reads_memory_per_device() {
        let devices = parse_devices(b"Vulkan0 604 448 312 \nHost 157 0 12 \n").unwrap();
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].device, Device::Gpu("Vulkan0".into()));
        assert_eq!(devices[0].usage.weights, 604 * MIB);
        assert_eq!(devices[1].device, Device::Host);
        assert_eq!(devices[1].usage.compute, 12 * MIB);
        assert_eq!(
            parse_devices(b"My GPU 1 2 3").unwrap()[0].device,
            Device::Gpu("My GPU".into())
        );
    }

    #[test]
    fn finds_the_graphics_cards_and_whether_they_share_memory() {
        let log = "\u{1b}[34m0.00.159\u{1b}[0m \u{1b}[33mD ggml_vulkan: Found 2 Vulkan devices:\u{1b}[0m\n\
            0.16 D ggml_vulkan: 0 = AMD Radeon(TM) 680M (AMD proprietary driver) | uma: 1 | fp16: 1 | warp size: 32\n\
            0.16 D ggml_vulkan: 1 = NVIDIA GeForce RTX 4070 (NVIDIA) | uma: 0 | fp16: 1\n\
            \u{1b}[33m0.21 D llama_prepare_model_devices: using device Vulkan0 (AMD Radeon(TM) 680M) (unknown id) - 17360 MiB free\u{1b}[0m\n\
            0.21 D llama_prepare_model_devices: using device Vulkan1 (NVIDIA GeForce RTX 4070) (0000:01:00.0) - 11500 MiB free\n\
            0.22 D llama_prepare_model_devices: using device Vulkan7 (Mystery) - lots free\n";
        let found = read_log(log.as_bytes());
        assert_eq!(
            found.gpus,
            vec![
                Gpu {
                    device: "Vulkan0".into(),
                    name: "AMD Radeon(TM) 680M".into(),
                    shared: true,
                    free: 17_360 * MIB,
                },
                Gpu {
                    device: "Vulkan1".into(),
                    name: "NVIDIA GeForce RTX 4070".into(),
                    shared: false,
                    free: 11_500 * MIB,
                },
            ]
        );
        // CUDA runs only on cards with memory of their own; a Vulkan device the log did not
        // describe counts as sharing system memory.
        let unknown = read_log(
            &b"D x: using device CUDA0 (RTX) (id) - 8000 MiB free\n\
               D x: using device Vulkan3 (Arc) (id) - 4000 MiB free\n"[..],
        );
        assert!(!unknown.gpus[0].shared);
        assert_eq!(unknown.gpus[0].name, "RTX");
        assert!(unknown.gpus[1].shared);
        assert!(
            read_log(&b"ggml_vulkan: 0 = | uma: x\nusing device (\n"[..])
                .gpus
                .is_empty()
        );
    }

    #[test]
    fn adds_repacked_weights_to_the_host() {
        let log = "0.1 I llama: loading\n\
            0.2 I common_memory_breakdown_print: | memory breakdown [MiB] | total free |\n\
            0.2 I common_memory_breakdown_print: |   - Vulkan0 (Radeon) | 9000 = 4000 + (3000 = 2000 + 500 + 500) + 2000 |\n\
            0.2 I common_memory_breakdown_print: |   - Host               |  1594 =   692 +  576 +  325  |\n\
            0.2 I common_memory_breakdown_print: |   - CPU_REPACK         |  1683 =  1683 +    0 +    0  |\n";
        let rows = read_log(log.as_bytes()).table;
        assert_eq!(rows.len(), 3);
        assert_eq!(extra_host_weights(&rows).unwrap(), 1683 * MIB);
        assert_eq!(extra_host_weights(&rows[..2]).unwrap(), 0);
        assert!(extra_host_weights(&["CPU_X | 1 = x + 0 + 0 |".to_owned()]).is_err());
    }

    #[test]
    fn long_and_binary_log_lines_are_skipped() {
        let mut log = vec![b'x'; MAX_LOG_LINE * 3];
        log.extend_from_slice(
            b"\n\xff\xfe\n0 I common_memory_breakdown_print: |   - A | 1 = 1 + 0 + 0 |\n",
        );
        let rows = read_log(&log[..]).table;
        assert_eq!(rows, vec!["A | 1 = 1 + 0 + 0 |".to_owned()]);
    }

    #[test]
    fn refuses_odd_device_lines() {
        let many = "Host 1 1 1\n".repeat(MAX_DEVICES + 1);
        for bad in [
            &b""[..],
            b"Host 1 2",
            b"Host 1 2 x",
            b"1 2 3",
            b"Host 1 2 99999999999999",
            b"Host -1 2 3",
            many.as_bytes(),
        ] {
            assert!(parse_devices(bad).is_err(), "{bad:?}");
        }
    }

    fn cmd() -> std::path::PathBuf {
        Path::new(&std::env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe")
    }

    #[test]
    fn a_stuck_planner_is_ended_at_the_timeout() {
        let ping = cmd().with_file_name("PING.EXE");
        let args: [&OsStr; 3] = ["-n".as_ref(), "30".as_ref(), "127.0.0.1".as_ref()];
        let started = Instant::now();
        let result = run(
            &ping,
            &std::env::temp_dir(),
            &args,
            Duration::from_millis(300),
            true,
        );
        assert!(matches!(result, Err(PlanError::TimedOut)));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn endless_output_is_not_collected() {
        let args: [&OsStr; 2] = [
            "/c".as_ref(),
            "for /L %i in (1,1,5000) do @echo 0123456789012345678901234567890123456789".as_ref(),
        ];
        // Three times what is kept: the rest is read and dropped, so the program can end.
        let ran = run(
            &cmd(),
            &std::env::temp_dir(),
            &args,
            Duration::from_secs(30),
            false,
        )
        .unwrap();
        assert!(ran.success);
        assert_eq!(ran.stdout.len() as u64, MAX_OUTPUT);
    }

    #[test]
    fn a_missing_planner_is_an_error() {
        let result = estimate(
            Path::new(r"C:\no\such\runtime"),
            Path::new("m.gguf"),
            4096,
            false,
        );
        assert!(matches!(result, Err(PlanError::Start(_))));
    }

    /// `LITEBRISK_TEST_RUNTIME_DIR=<runtimes\b12977-vulkan> LITEBRISK_TEST_GGUF=<model>
    /// cargo test -p runtime -- --ignored`
    #[test]
    #[ignore = "needs an installed runtime and a model file"]
    fn estimates_a_real_model() {
        let runtime = std::env::var_os("LITEBRISK_TEST_RUNTIME_DIR").expect("runtime dir");
        let model = std::env::var_os("LITEBRISK_TEST_GGUF").expect("model");
        let e = estimate(Path::new(&runtime), Path::new(&model), 4096, true).unwrap();
        assert_eq!(e.placement, Placement::Whole);
        // The weights are about the size of the file or of all its parts, repacked or not.
        let size: u64 = gguf::model_files(Path::new(&model))
            .iter()
            .map(|part| std::fs::metadata(part).unwrap().len())
            .sum();
        let weights = e.host().weights;
        assert!(
            weights > size * 8 / 10 && weights < size * 11 / 10,
            "{e:?} vs {size}"
        );

        let junk = std::env::temp_dir().join(format!("litebrisk-junk-{}.gguf", std::process::id()));
        std::fs::write(&junk, b"GGUFjunk").unwrap();
        let result = estimate(Path::new(&runtime), &junk, 4096, true);
        let _ = std::fs::remove_file(&junk);
        assert!(matches!(result, Err(PlanError::Unreadable)), "{result:?}");
    }

    /// Same variables as above; on a machine whose graphics card shares system memory.
    #[test]
    #[ignore = "needs an installed runtime and a model file"]
    fn plans_the_longest_context_within_the_limit() {
        const GIB: u64 = 1 << 30;
        let runtime = std::env::var_os("LITEBRISK_TEST_RUNTIME_DIR").expect("runtime dir");
        let model = std::env::var_os("LITEBRISK_TEST_GGUF").expect("model");
        for cpu_only in [false, true] {
            let mut memory = Memory {
                total: 28 * GIB,
                available: 20 * GIB,
                limit: 21 * GIB,
                discrete_gpu: None,
            };
            let target = Target {
                wanted: 32_768,
                memory,
                cpu_only,
                projector: 0,
            };
            let roomy = plan(Path::new(&runtime), Path::new(&model), target)
                .unwrap()
                .estimate;
            assert_eq!(roomy.context, 32_768, "{roomy:?}");
            assert_eq!(roomy.wanted, 32_768);

            memory.limit = 2 * GIB;
            let planned = plan(
                Path::new(&runtime),
                Path::new(&model),
                Target { memory, ..target },
            )
            .unwrap();
            // This machine's card shares system memory, and the planner says so.
            assert!(planned.gpus.iter().all(|g| g.shared), "{planned:?}");
            assert_eq!(planned.gpus.is_empty(), cpu_only, "{planned:?}");
            assert_eq!(planned.memory.discrete_gpu, None);
            let tight = planned.estimate;
            assert!(
                tight.context < 32_768 && tight.context >= MIN_CONTEXT,
                "{tight:?}"
            );
            assert!(memory.counted(&tight) <= memory.limit, "{tight:?}");
            // A little more context would not have fitted: within two steps of the limit.
            let per_1k =
                (roomy.total() - tight.total()) / u64::from((32_768 - tight.context) / 1024);
            assert!(
                memory.limit - memory.counted(&tight) <= 2 * per_1k,
                "{tight:?}"
            );
        }
    }
}
