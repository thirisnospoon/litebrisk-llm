//! Job objects: child processes that cannot outlive the app.
//!
//! A process is started suspended, put in the job and only then resumed, so it never runs
//! outside the job and anything it starts is in the job too. When the last handle to the job
//! closes, including when the app crashes or is killed, Windows ends every process in it.

use std::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};

use windows::Win32::Foundation::{ERROR_NO_MORE_FILES, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
};
use windows::core::PCWSTR;

use crate::handle::OwnedHandle;

/// A job whose processes end when it is dropped or when this process exits.
#[derive(Debug)]
pub struct Job(OwnedHandle);

impl Job {
    pub fn new() -> io::Result<Self> {
        Self::with(JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default())
    }

    /// A job for one process that handles files from anywhere: it gets at most `memory`
    /// bytes, starts no others, and when it crashes Windows keeps no report of it.
    pub fn limited(memory: usize) -> io::Result<Self> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
            ProcessMemoryLimit: memory,
            ..Default::default()
        };
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY
            | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        Self::with(limits)
    }

    fn with(mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION) -> io::Result<Self> {
        // SAFETY: no security attributes and no name: a private, unnamed job.
        let raw = unsafe { CreateJobObjectW(None, PCWSTR::null()) }?;
        // SAFETY: `raw` was just created and nothing else holds it.
        let job = Job(unsafe { OwnedHandle::new(raw) });

        limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `limits` is the structure this information class expects, and its size is
        // passed with it.
        unsafe {
            SetInformationJobObject(
                job.0.raw(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast::<c_void>(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        }?;
        Ok(job)
    }

    /// Starts `command` inside the job, without a console window.
    ///
    /// This sets the command's creation flags; flags set on it before are replaced.
    pub fn spawn(&self, command: &mut Command) -> io::Result<Child> {
        command.creation_flags(CREATE_SUSPENDED.0 | CREATE_NO_WINDOW.0);
        let mut child = command.spawn()?;
        let started = self.assign(&child).and_then(|()| resume(child.id()));
        if let Err(e) = started {
            // The process has not run a single instruction; nothing of it is left behind.
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        Ok(child)
    }

    fn assign(&self, child: &Child) -> io::Result<()> {
        // SAFETY: both handles are valid for the call: the job is owned by `self` and the
        // process handle is borrowed from `child`.
        unsafe { AssignProcessToJobObject(self.0.raw(), HANDLE(child.as_raw_handle())) }?;
        Ok(())
    }
}

/// Resumes the threads of a process started suspended (it has exactly one).
fn resume(pid: u32) -> io::Result<()> {
    // SAFETY: plain call; the snapshot handle is owned by the guard below.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }?;
    // SAFETY: `raw` was just created and nothing else holds it.
    let snapshot = unsafe { OwnedHandle::new(raw) };

    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut resumed = 0;
    // SAFETY: `entry` is writable and its `dwSize` is set, as the API requires.
    let mut next = unsafe { Thread32First(snapshot.raw(), &mut entry) };
    loop {
        match next {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_NO_MORE_FILES.to_hresult() => break,
            Err(e) => return Err(e.into()),
        }
        if entry.th32OwnerProcessID == pid {
            // SAFETY: plain call; the handle it returns is owned by the guard below.
            let raw = unsafe { OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID) }?;
            // SAFETY: `raw` was just opened and nothing else holds it.
            let thread = unsafe { OwnedHandle::new(raw) };
            // SAFETY: `thread` is a valid handle with THREAD_SUSPEND_RESUME access.
            if unsafe { ResumeThread(thread.raw()) } == u32::MAX {
                return Err(io::Error::last_os_error());
            }
            resumed += 1;
        }
        // SAFETY: as for `Thread32First`.
        next = unsafe { Thread32Next(snapshot.raw(), &mut entry) };
    }
    if resumed == 0 {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "the new process has no thread to resume",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait_for_exit(child: &mut Child, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if child.try_wait().unwrap().is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    fn long_running() -> Command {
        let mut command = Command::new("cmd");
        command.args(["/c", "ping -n 60 127.0.0.1 >nul"]);
        command
    }

    #[test]
    fn a_process_in_the_job_runs() {
        let job = Job::new().unwrap();
        let mut child = job
            .spawn(Command::new("cmd").args(["/c", "exit 7"]))
            .unwrap();
        assert!(wait_for_exit(&mut child, Duration::from_secs(10)));
        assert_eq!(child.wait().unwrap().code(), Some(7));
    }

    #[test]
    fn dropping_the_job_ends_its_processes() {
        let job = Job::new().unwrap();
        let mut child = job.spawn(&mut long_running()).unwrap();
        assert!(
            !wait_for_exit(&mut child, Duration::from_millis(300)),
            "exited on its own"
        );
        drop(job);
        assert!(
            wait_for_exit(&mut child, Duration::from_secs(5)),
            "outlived its job"
        );
    }

    #[test]
    fn a_limited_job_holds_memory_and_other_processes_back() {
        let take = |job: &Job, megabytes: u32| {
            let script =
                format!("try {{ $a = [byte[]]::new({megabytes}MB); exit 7 }} catch {{ exit 8 }}");
            let mut child = job
                .spawn(Command::new("powershell").args(["-NoProfile", "-Command", &script]))
                .unwrap();
            assert!(wait_for_exit(&mut child, Duration::from_secs(60)));
            child.wait().unwrap().code()
        };
        assert_eq!(take(&Job::limited(400 << 20).unwrap(), 10), Some(7));
        assert_eq!(take(&Job::limited(400 << 20).unwrap(), 600), Some(8));

        // The ping that this waits for never starts.
        let job = Job::limited(400 << 20).unwrap();
        let mut child = job.spawn(&mut long_running()).unwrap();
        assert!(wait_for_exit(&mut child, Duration::from_secs(10)));
    }

    #[test]
    fn a_missing_program_is_an_error() {
        let job = Job::new().unwrap();
        assert!(
            job.spawn(&mut Command::new("no-such-program-here.exe"))
                .is_err()
        );
    }
}
