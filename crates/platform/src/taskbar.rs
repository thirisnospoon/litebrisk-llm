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

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
    };
    use windows::core::w;

    use super::*;

    #[test]
    fn a_window_takes_progress_and_lets_go_of_it() {
        // SAFETY: balanced by the call at the end, on the same thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .unwrap();
        // SAFETY: a system window class with no parent, menu or data; the window stays hidden.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("test"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                100,
                100,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let hwnd = NonZeroIsize::new(window.0 as isize).unwrap();
        set_progress(hwnd, Some(40)).unwrap();
        set_progress(hwnd, None).unwrap();
        // SAFETY: the window made above, on its own thread.
        unsafe { DestroyWindow(window) }.unwrap();
        // SAFETY: balances the call at the start; no COM object is left.
        unsafe { CoUninitialize() };
    }
}
