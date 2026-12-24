use std::num::NonZeroIsize;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{ITaskbarList3, TBPF_NOPROGRESS, TBPF_NORMAL, TaskbarList};
use windows::Win32::UI::WindowsAndMessaging::{
    FLASHW_TIMERNOFG, FLASHW_TRAY, FLASHWINFO, FlashWindowEx,
};

/// Shows `percent` on the taskbar button of `hwnd`; `None` clears it. Call it on the window's
/// thread, where COM is initialized.
pub fn set_progress(hwnd: NonZeroIsize, percent: Option<u8>) -> std::io::Result<()> {
    let window = HWND(hwnd.get() as *mut _);
    // SAFETY: creates a system object; without COM on this thread it returns an error.
    let list: ITaskbarList3 =
        unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) }?;
    // SAFETY: a method of the object above, required before the others.
    unsafe { list.HrInit() }?;
    let state = if percent.is_some() {
        TBPF_NORMAL
    } else {
        TBPF_NOPROGRESS
    };
    // SAFETY: a window that is gone makes it return an error.
    unsafe { list.SetProgressState(window, state) }?;
    if let Some(percent) = percent {
        // SAFETY: as above.
        unsafe { list.SetProgressValue(window, percent.min(100).into(), 100) }?;
    }
    Ok(())
}

/// Flashes the taskbar button of `hwnd` until the user comes to the window.
pub fn flash(hwnd: NonZeroIsize) {
    let info = FLASHWINFO {
        cbSize: size_of::<FLASHWINFO>() as u32,
        hwnd: HWND(hwnd.get() as *mut _),
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        uCount: u32::MAX,
        dwTimeout: 0,
    };
    // SAFETY: `info` is complete and lives for the call. The result is the window's earlier
    // state, not an error.
    let _ = unsafe { FlashWindowEx(&raw const info) };
}
