//! Facts about running processes: memory, windows and start time.

use std::io;
use std::mem::size_of;
use std::os::windows::io::AsRawHandle;
use std::process::Child;
use std::time::{Duration, SystemTime};

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{FILETIME, HANDLE, HWND, LPARAM, WAIT_OBJECT_0};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Threading::{
    GetProcessIoCounters, GetProcessTimes, IO_COUNTERS, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
    WaitForSingleObject,
};
use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
};
use windows::core::{BOOL, PWSTR};

use crate::handle::OwnedHandle;

/// Memory of one process, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessMemory {
    /// Physical memory the process uses, pages shared with other processes included.
    pub working_set: u64,
    /// The part of the working set no other process can share: what Task Manager shows as
    /// "Memory".
    pub private_working_set: u64,
    /// Memory committed for the process alone, resident or paged out.
    pub private_commit: u64,
}

/// The memory of process `pid`.
pub fn memory(pid: u32) -> io::Result<ProcessMemory> {
    let process = open(pid)?;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    // SAFETY: `counters` is a writable PROCESS_MEMORY_COUNTERS_EX2 whose size is passed as
    // `cb`, which is how the API tells the extended layout from the basic one.
    unsafe {
        GetProcessMemoryInfo(
            process.raw(),
            (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            counters.cb,
        )
    }?;
    Ok(ProcessMemory {
        working_set: counters.WorkingSetSize as u64,
        private_working_set: counters.PrivateWorkingSetSize as u64,
        private_commit: counters.PrivateUsage as u64,
    })
}

/// Bytes process `pid` has read from files, pipes and devices since it started. Files mapped
/// into memory do not count.
pub fn bytes_read(pid: u32) -> io::Result<u64> {
    let process = open(pid)?;
    let mut counters = IO_COUNTERS::default();
    // SAFETY: `process` is an open handle with query access, and `counters` is a writable
    // IO_COUNTERS.
    unsafe { GetProcessIoCounters(process.raw(), &mut counters) }?;
    Ok(counters.ReadTransferCount)
}

/// When the system created `child`.
pub fn start_time(child: &Child) -> io::Result<SystemTime> {
    let process = HANDLE(child.as_raw_handle());
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    // SAFETY: `process` is borrowed from `child`, which outlives the call; the four
    // out-pointers are distinct, writable FILETIMEs.
    unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) }?;
    Ok(system_time(created))
}

/// Processor cycles all threads of `child` have used so far.
///
/// Exact, unlike the times `GetProcessTimes` reports, which advance in steps of the system
/// clock interval (15.6 ms by default): a few short wakeups read as zero or as a full step.
pub fn cpu_cycles(child: &Child) -> io::Result<u64> {
    let process = HANDLE(child.as_raw_handle());
    let mut cycles = 0;
    // SAFETY: the handle belongs to `child`, which outlives the call; `cycles` is writable.
    unsafe { QueryProcessCycleTime(process, &mut cycles) }?;
    Ok(cycles)
}

/// Whether process `pid` owns a visible top-level window.
pub fn has_visible_window(pid: u32) -> bool {
    struct Search {
        pid: u32,
        found: bool,
    }

    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the address of the `Search` below, alive for the whole
        // enumeration and touched by nothing else while it runs.
        let search = unsafe { &mut *(data.0 as *mut Search) };
        let mut owner = 0;
        // SAFETY: `window` comes from the enumeration; `owner` is a writable u32.
        unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
        // SAFETY: as above.
        if owner == search.pid && unsafe { IsWindowVisible(window) }.as_bool() {
            search.found = true;
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut search = Search { pid, found: false };
    // SAFETY: `visit` matches WNDENUMPROC and only reads the `Search` passed in `lparam`,
    // which outlives the call. Stopping early is reported as an error; `found` is the answer.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
    search.found
}

/// The ids of other processes whose executable is `exe` in folder `dir`: what an installer
/// waits for before it replaces the files.
pub fn running_from(dir: &Path, exe: &str) -> Vec<u32> {
    let me = std::process::id();
    let Ok(snapshot) = snapshot() else {
        return Vec::new();
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = Vec::new();
    // SAFETY: `snapshot` is a process snapshot and `entry` a PROCESSENTRY32W whose size is
    // set, as the enumeration requires.
    let mut more = unsafe { Process32FirstW(snapshot.raw(), &mut entry) }.is_ok();
    while more {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
        if entry.th32ProcessID != me
            && name.eq_ignore_ascii_case(exe)
            && executable(entry.th32ProcessID).is_some_and(|path| {
                path.parent()
                    .is_some_and(|p| crate::install::same_dir(p, dir))
            })
        {
            found.push(entry.th32ProcessID);
        }
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot.raw(), &mut entry) }.is_ok();
    }
    found
}

fn snapshot() -> io::Result<OwnedHandle> {
    // SAFETY: plain call; the handle it returns is owned by the guard below.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }?;
    // SAFETY: `raw` was just created and nothing else holds it.
    Ok(unsafe { OwnedHandle::new(raw) })
}

/// The full path of process `pid`'s executable.
pub fn executable(pid: u32) -> Option<PathBuf> {
    let process = open(pid).ok()?;
    let mut buf = vec![0u16; 32_768];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` is writable for `len` characters; the call sets `len` to what it wrote.
    unsafe {
        QueryFullProcessImageNameW(
            process.raw(),
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;
    buf.truncate(len as usize);
    Some(PathBuf::from(OsString::from_wide(&buf)))
}

/// Waits up to `timeout` for process `pid` to end. True when it has ended or never existed.
pub fn wait_for_exit(pid: u32, timeout: Duration) -> bool {
    // SAFETY: plain call; the handle it returns is owned by the guard below.
    let Ok(raw) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
        return true;
    };
    // SAFETY: `raw` was just opened and nothing else holds it.
    let process = unsafe { OwnedHandle::new(raw) };
    let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: the handle is open with SYNCHRONIZE access for the whole wait.
    let event = unsafe { WaitForSingleObject(process.raw(), millis) };
    event == WAIT_OBJECT_0
}

fn open(pid: u32) -> io::Result<OwnedHandle> {
    // SAFETY: plain call; the handle it returns is owned by the guard below.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }?;
    // SAFETY: `raw` was just opened and nothing else holds it.
    Ok(unsafe { OwnedHandle::new(raw) })
}

/// A file time or duration in 100 ns units.
fn ticks(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

/// Windows file time (100 ns since 1601) as a `SystemTime`.
fn system_time(time: FILETIME) -> SystemTime {
    const UNIX_EPOCH_AS_FILETIME: u64 = 116_444_736_000_000_000;
    let since_unix = ticks(time).saturating_sub(UNIX_EPOCH_AS_FILETIME);
    SystemTime::UNIX_EPOCH + Duration::from_nanos(since_unix.saturating_mul(100))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_of_this_process_is_plausible() {
        let m = memory(std::process::id()).unwrap();
        assert!(m.private_working_set > 0);
        assert!(m.private_working_set <= m.working_set);
    }

    #[test]
    fn reading_a_file_is_counted() {
        let exe = std::env::current_exe().unwrap();
        let before = bytes_read(std::process::id()).unwrap();
        let size = std::fs::read(exe).unwrap().len() as u64;
        assert!(bytes_read(std::process::id()).unwrap() >= before + size);
    }

    #[test]
    fn memory_of_a_missing_process_is_an_error() {
        // Process ids are multiples of four; this one is never assigned.
        assert!(memory(3).is_err());
    }

    #[test]
    fn file_time_converts_to_unix_time() {
        let epoch = FILETIME {
            dwLowDateTime: 0xD53E_8000,
            dwHighDateTime: 0x019D_B1DE,
        };
        assert_eq!(system_time(epoch), SystemTime::UNIX_EPOCH);
        assert_eq!(system_time(FILETIME::default()), SystemTime::UNIX_EPOCH);
    }

    #[test]
    fn a_child_has_a_recent_start_time() {
        let mut child = std::process::Command::new("cmd")
            .args(["/c", "exit"])
            .spawn()
            .unwrap();
        let started = start_time(&child).unwrap();
        child.wait().unwrap();
        let age = SystemTime::now().duration_since(started).unwrap();
        assert!(age < Duration::from_secs(60));
    }

    #[test]
    fn a_busy_child_uses_cycles() {
        let mut child = std::process::Command::new("cmd")
            .args(["/c", "for /l %i in (1,1,200000) do @rem"])
            .spawn()
            .unwrap();
        child.wait().unwrap();
        assert!(cpu_cycles(&child).unwrap() > 1_000_000);
    }

    #[test]
    fn processes_are_found_by_folder_and_waited_for() {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().unwrap();
        let name = exe.file_name().unwrap().to_str().unwrap();
        assert_eq!(
            executable(std::process::id()).as_deref(),
            Some(exe.as_path())
        );
        // This process is never in the list; nothing else runs this test binary.
        assert!(running_from(dir, name).is_empty());
        let mut child = std::process::Command::new("cmd")
            .args(["/c", "ping -n 2 127.0.0.1 >nul"])
            .spawn()
            .unwrap();
        let system = executable(child.id()).unwrap();
        assert!(running_from(system.parent().unwrap(), "cmd.exe").contains(&child.id()));
        assert!(!wait_for_exit(child.id(), Duration::from_millis(10)));
        assert!(wait_for_exit(child.id(), Duration::from_secs(30)));
        child.wait().unwrap();
        assert!(
            wait_for_exit(3, Duration::from_millis(10)),
            "no such process"
        );
    }

    #[test]
    fn a_console_child_has_no_visible_window() {
        assert!(!has_visible_window(std::process::id()));
    }
}
