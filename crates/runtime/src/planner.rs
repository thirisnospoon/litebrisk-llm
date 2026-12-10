//! Asking llama.cpp's memory planner, `llama-fit-params`, what a model needs (ADR 0004).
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
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use domain::fit::{Device, DeviceUsage, Estimate, Placement, Usage};
use platform::job::Job;

/// The planner answers in under a second for the models tried; this is for a stuck one.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Its answers are a line or two. More than this is not an answer.
const MAX_OUTPUT: u64 = 64 * 1024;
/// The verbose log is a line per tensor, about 300 KB for a 36-layer model; this leaves
/// room for models several times larger.
const MAX_LOG: u64 = 16 * 1024 * 1024;
/// Longer log lines are not table rows and are skipped.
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
    #[error("this file is not a model llama.cpp can read")]
    Unreadable,
    #[error("the memory planner's answer could not be read")]
    Unexpected,
}

/// What the model in `model` needs at `context` tokens, using the planner in `runtime`.
/// Blocks for up to twice the timeout; call it off the UI thread.
pub fn estimate(runtime: &Path, model: &Path, context: u32) -> Result<Estimate, PlanError> {
    let exe = runtime.join("llama-fit-params.exe");
    let ctx = context.to_string();
    let base: [&OsStr; 4] = [
        "-m".as_ref(),
        model.as_os_str(),
        "-c".as_ref(),
        ctx.as_ref(),
    ];

    let fitted = run(&exe, runtime, &base, TIMEOUT, false)?;
    let placement = if fitted.success {
        parse_fitted(&fitted.stdout, context)?
    } else {
        Placement::None
    };
    let layers = match placement {
        Placement::Split { gpu_layers } => gpu_layers.to_string(),
        Placement::Whole | Placement::None => "-1".to_owned(),
    };
    let mut args = base.to_vec();
    args.extend::<[&OsStr; 4]>([
        "-ngl".as_ref(),
        layers.as_ref(),
        "-fitp".as_ref(),
        "on".as_ref(),
    ]);
    args.push("-v".as_ref());
    let printed = run(&exe, runtime, &args, TIMEOUT, true)?;
    if !printed.success {
        return Err(Error::Unreadable);
    }
    let mut devices = parse_devices(&printed.stdout)?;
    let extra = extra_host_weights(&printed.table)?;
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
    Ok(Estimate {
        context,
        placement,
        devices,
    })
}

type Error = PlanError;

struct Ran {
    success: bool,
    stdout: Vec<u8>,
    /// The memory table's rows from the log, when it was asked for.
    table: Vec<String>,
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
    let stdout = child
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
            let table = stderr.map(|stderr| {
                std::thread::Builder::new()
                    .name("planner-log".into())
                    .spawn(move || table_rows(stderr.take(MAX_LOG)))
            });
            let mut out = Vec::new();
            let read = stdout.take(MAX_OUTPUT).read_to_end(&mut out);
            let status = child.wait();
            let table = match table {
                Some(Ok(thread)) => thread.join().unwrap_or_default(),
                Some(Err(e)) => {
                    let _ = done.send(Err(e));
                    return;
                }
                None => Vec::new(),
            };
            let _ = done.send(read.and(status).map(|status| Ran {
                success: status.success(),
                stdout: out,
                table,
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

/// The memory table's rows in `log`, without the log prefix: `Host | 1594 = 692 + 576 + 325 |`.
fn table_rows(log: impl Read) -> Vec<String> {
    let mut rows = Vec::new();
    let mut reader = BufReader::new(log);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader
            .by_ref()
            .take(MAX_LOG_LINE as u64 + 1)
            .read_until(b'\n', &mut line)
        {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line.len() > MAX_LOG_LINE {
            // Skip the rest of an overlong line.
            if !line.ends_with(b"\n") && reader.skip_until(b'\n').is_err() {
                break;
            }
            continue;
        }
        let Ok(text) = std::str::from_utf8(&line) else {
            continue;
        };
        if let Some((_, row)) = text.split_once(TABLE_ROW) {
            if rows.len() == MAX_DEVICES * 2 {
                break;
            }
            rows.push(row.trim().to_owned());
        }
    }
    rows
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
    fn adds_repacked_weights_to_the_host() {
        let log = "0.1 I llama: loading\n\
            0.2 I common_memory_breakdown_print: | memory breakdown [MiB] | total free |\n\
            0.2 I common_memory_breakdown_print: |   - Vulkan0 (Radeon) | 9000 = 4000 + (3000 = 2000 + 500 + 500) + 2000 |\n\
            0.2 I common_memory_breakdown_print: |   - Host               |  1594 =   692 +  576 +  325  |\n\
            0.2 I common_memory_breakdown_print: |   - CPU_REPACK         |  1683 =  1683 +    0 +    0  |\n";
        let rows = table_rows(log.as_bytes());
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
        let rows = table_rows(&log[..]);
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
            "for /L %i in (1,1,100000) do @echo 0123456789012345678901234567890123456789".as_ref(),
        ];
        let result = run(
            &cmd(),
            &std::env::temp_dir(),
            &args,
            Duration::from_secs(1),
            false,
        );
        match result {
            Ok(ran) => assert!(ran.stdout.len() as u64 <= MAX_OUTPUT),
            Err(e) => assert!(matches!(e, PlanError::TimedOut), "{e:?}"),
        }
    }

    #[test]
    fn a_missing_planner_is_an_error() {
        let result = estimate(Path::new(r"C:\no\such\runtime"), Path::new("m.gguf"), 4096);
        assert!(matches!(result, Err(PlanError::Start(_))));
    }

    /// `LITEBRISK_TEST_RUNTIME_DIR=<runtimes\b12977-cpu> LITEBRISK_TEST_GGUF=<model>
    /// cargo test -p runtime -- --ignored`
    #[test]
    #[ignore = "needs an installed runtime and a model file"]
    fn estimates_a_real_model() {
        let runtime = std::env::var_os("LITEBRISK_TEST_RUNTIME_DIR").expect("runtime dir");
        let model = std::env::var_os("LITEBRISK_TEST_GGUF").expect("model");
        let e = estimate(Path::new(&runtime), Path::new(&model), 4096).unwrap();
        assert_eq!(e.placement, Placement::Whole);
        // The weights are about the size of the file, repacked or not.
        let size = std::fs::metadata(&model).unwrap().len();
        let weights = e.host().weights;
        assert!(
            weights > size * 8 / 10 && weights < size * 11 / 10,
            "{e:?} vs {size}"
        );

        let junk = std::env::temp_dir().join(format!("litebrisk-junk-{}.gguf", std::process::id()));
        std::fs::write(&junk, b"GGUFjunk").unwrap();
        let result = estimate(Path::new(&runtime), &junk, 4096);
        let _ = std::fs::remove_file(&junk);
        assert!(matches!(result, Err(PlanError::Unreadable)), "{result:?}");
    }
}
