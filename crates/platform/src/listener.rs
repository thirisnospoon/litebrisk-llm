//! A hidden window that hears from Windows while another program is in front: the shortcut
//! that brings the app up, and what the user does with a notification (ADR 0029).
//!
//! It has no thread and no timer. Its messages arrive through the message loop of the thread
//! that made it, so it costs nothing until Windows has something to say.

use std::cell::Cell;
use std::{fmt, io};

use windows::Win32::Foundation::{
    ERROR_HOTKEY_ALREADY_REGISTERED, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
    UnregisterHotKey, VIRTUAL_KEY, VK_F11, VK_SPACE,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_RESPECT_QUIET_TIME, NIM_ADD, NIM_DELETE,
    NIN_BALLOONUSERCLICK, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW, HICON,
    HWND_MESSAGE, IDI_APPLICATION, LoadIconW, RegisterClassW, SetWindowLongPtrW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WM_HOTKEY, WM_LBUTTONUP, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("Litebrisk LLM listener");
/// What the notification icon sends its window.
const WM_NOTIFICATION: u32 = WM_APP + 1;
const ICON: u32 = 1;

/// What the user did outside the app's own window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Pressed the shortcut.
    Shortcut,
    /// Clicked the notification or its icon.
    Notification,
}

/// Keys that work in every program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    modifiers: HOT_KEY_MODIFIERS,
    key: VIRTUAL_KEY,
}

impl Shortcut {
    pub const CTRL_ALT_SPACE: Self = Self {
        modifiers: HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0),
        key: VK_SPACE,
    };
    pub const CTRL_SHIFT_SPACE: Self = Self {
        modifiers: HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_SHIFT.0),
        key: VK_SPACE,
    };
    pub const CTRL_SHIFT_F11: Self = Self {
        modifiers: HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_SHIFT.0),
        key: VK_F11,
    };
}

type OnEvent = Box<dyn Fn(Event)>;

/// Stays on the thread that made it, which must run a message loop.
pub struct Listener {
    window: HWND,
    /// The window points at this; it goes after the window does.
    _on_event: Box<OnEvent>,
    shortcut: Cell<Option<(i32, Shortcut)>>,
    icon_shown: Cell<bool>,
}

impl Listener {
    /// `on_event` runs in the middle of whatever the thread is doing with Windows, so it
    /// should only pass the event on.
    pub fn new(on_event: impl Fn(Event) + 'static) -> io::Result<Self> {
        // SAFETY: asks for the program's own module, which stays loaded.
        let module: HINSTANCE = unsafe { GetModuleHandleW(None) }?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: module,
            lpszClassName: CLASS,
            ..Default::default()
        };
        // SAFETY: `class` is complete and lives for the call; `window_proc` has the signature
        // Windows expects. A second listener finds the class there, and a class that could not
        // be made fails the next call.
        unsafe { RegisterClassW(&raw const class) };
        // SAFETY: the class registered above, a message-only parent, and no menu or data.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS,
                CLASS,
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(module),
                None,
            )
        }?;
        let on_event: Box<OnEvent> = Box::new(Box::new(on_event));
        // SAFETY: the window made above. The box is not moved or freed before the window is
        // destroyed, in `drop`.
        unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, (&raw const *on_event) as isize) };
        Ok(Self {
            window,
            _on_event: on_event,
            shortcut: Cell::new(None),
            icon_shown: Cell::new(false),
        })
    }

    /// Makes `wanted` the shortcut, or none. `false` when another program has these keys; the
    /// earlier shortcut then stays.
    pub fn set_shortcut(&self, wanted: Option<Shortcut>) -> io::Result<bool> {
        let held = self.shortcut.get();
        if held.map(|(_, keys)| keys) == wanted {
            return Ok(true);
        }
        let new = match wanted {
            Some(keys) => {
                let id = if held.is_some_and(|(id, _)| id == 1) {
                    2
                } else {
                    1
                };
                // SAFETY: the listener's own window, on its thread, and an id not in use.
                let asked = unsafe {
                    RegisterHotKey(
                        Some(self.window),
                        id,
                        keys.modifiers | MOD_NOREPEAT,
                        keys.key.0.into(),
                    )
                };
                match asked {
                    Ok(()) => Some((id, keys)),
                    Err(e) if e.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() => {
                        return Ok(false);
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            None => None,
        };
        if let Some((id, _)) = held {
            // SAFETY: an id this window registered.
            let _ = unsafe { UnregisterHotKey(Some(self.window), id) };
        }
        self.shortcut.set(new);
        Ok(true)
    }

    /// Shows a notification with an icon near the clock, in place of an earlier one. Windows
    /// holds it back while the user does not want to be disturbed. The icon stays until
    /// `clear_notification`.
    pub fn notify(&self, title: &str, text: &str) -> io::Result<()> {
        self.clear_notification();
        let mut data = self.icon_data();
        data.uFlags = NIF_ICON | NIF_INFO | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = WM_NOTIFICATION;
        data.hIcon = app_icon();
        data.dwInfoFlags = NIIF_RESPECT_QUIET_TIME;
        copy_text(title, &mut data.szTip);
        copy_text(title, &mut data.szInfoTitle);
        copy_text(text, &mut data.szInfo);
        // SAFETY: `data` is complete, its texts end in zero, and it lives for the call.
        if !unsafe { Shell_NotifyIconW(NIM_ADD, &raw const data) }.as_bool() {
            // Says no without a reason, for example while Explorer is not running.
            return Err(io::Error::other("Windows did not take the notification"));
        }
        self.icon_shown.set(true);
        Ok(())
    }

    /// Takes the notification and its icon away, if there is one.
    pub fn clear_notification(&self) {
        if self.icon_shown.replace(false) {
            let data = self.icon_data();
            // SAFETY: `data` names the icon and lives for the call. It fails when Explorer was
            // restarted and lost the icon, which is as good.
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &raw const data) };
        }
    }

    fn icon_data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: ICON,
            ..Default::default()
        }
    }
}

impl fmt::Debug for Listener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Listener")
            .field("shortcut", &self.shortcut)
            .field("icon_shown", &self.icon_shown)
            .finish_non_exhaustive()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.clear_notification();
        // SAFETY: the listener's own window, on its thread: the type cannot leave it. The
        // shortcut goes with the window.
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

/// The icon of the program, or the plain one for a program without.
fn app_icon() -> HICON {
    // SAFETY: asks for the program's own module, which stays loaded.
    let module = unsafe { GetModuleHandleW(None) }.ok();
    // Resource 1, as `app.rc` numbers it.
    let first = PCWSTR(std::ptr::without_provenance(1));
    // SAFETY: a resource number in place of a name, as Windows allows. Icons loaded this way
    // are shared and not freed.
    unsafe { LoadIconW(module.map(HINSTANCE::from), first) }
        // SAFETY: an icon of the system itself.
        .or_else(|_| unsafe { LoadIconW(None, IDI_APPLICATION) })
        .unwrap_or_default()
}

/// Copies what fits of `text`, ending in zero and never in half a character.
fn copy_text(text: &str, into: &mut [u16]) {
    into.fill(0);
    let mut at = 0;
    for c in text.chars() {
        let end = at + c.len_utf16();
        if end >= into.len() {
            break;
        }
        c.encode_utf16(&mut into[at..end]);
        at = end;
    }
}

fn event_of(message: u32, lparam: LPARAM) -> Option<Event> {
    match message {
        WM_HOTKEY => Some(Event::Shortcut),
        WM_NOTIFICATION => {
            let what = lparam.0 as u32;
            (what == NIN_BALLOONUSERCLICK || what == WM_LBUTTONUP).then_some(Event::Notification)
        }
        _ => None,
    }
}

extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(event) = event_of(message, lparam) {
        // SAFETY: a window of this class; its data is zero or what `new` stored.
        let on_event = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const OnEvent;
        // SAFETY: null, or the box of a listener whose window still exists.
        if let Some(on_event) = unsafe { on_event.as_ref() } {
            on_event(event);
        }
        return LRESULT(0);
    }
    // SAFETY: passes on what Windows gave.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, PostMessageW,
    };

    use super::*;

    /// Keys nobody uses, so that the test neither takes a shortcut from a program that is
    /// running nor finds it taken.
    const TEST_KEYS: Shortcut = Shortcut {
        modifiers: HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0 | MOD_SHIFT.0),
        key: VIRTUAL_KEY(0x87), // F24
    };
    const OTHER_KEYS: Shortcut = Shortcut {
        modifiers: TEST_KEYS.modifiers,
        key: VIRTUAL_KEY(0x86), // F23
    };

    fn quiet() -> Listener {
        Listener::new(|_| {}).unwrap()
    }

    #[test]
    fn keys_another_window_holds_are_reported_and_the_earlier_ones_stay() {
        let (first, second) = (quiet(), quiet());
        assert!(first.set_shortcut(Some(TEST_KEYS)).unwrap());
        assert!(second.set_shortcut(Some(OTHER_KEYS)).unwrap());
        assert!(!second.set_shortcut(Some(TEST_KEYS)).unwrap());
        assert!(
            !first.set_shortcut(Some(OTHER_KEYS)).unwrap(),
            "still held by the second"
        );
        assert!(second.set_shortcut(None).unwrap());
        assert!(first.set_shortcut(Some(OTHER_KEYS)).unwrap());
        assert!(
            second.set_shortcut(Some(TEST_KEYS)).unwrap(),
            "let go by the first"
        );
        drop(second);
        assert!(
            first.set_shortcut(Some(TEST_KEYS)).unwrap(),
            "let go with its window"
        );
    }

    #[test]
    fn the_messages_of_windows_become_events() {
        let heard = Rc::new(Cell::new(Vec::new()));
        let listener = Listener::new({
            let heard = heard.clone();
            move |event| {
                let mut events = heard.take();
                events.push(event);
                heard.set(events);
            }
        })
        .unwrap();
        for (message, lparam) in [
            (WM_HOTKEY, 0),
            (WM_NOTIFICATION, NIN_BALLOONUSERCLICK),
            (WM_NOTIFICATION, WM_LBUTTONUP),
            (WM_NOTIFICATION, 0x0200), // the mouse passing over the icon
        ] {
            let lparam = LPARAM(lparam as isize);
            // SAFETY: posts numbers to the listener's own window.
            unsafe { PostMessageW(Some(listener.window), message, WPARAM(0), lparam) }.unwrap();
        }
        let mut message = MSG::default();
        // SAFETY: `message` is written by the call and lives for it.
        while unsafe { PeekMessageW(&raw mut message, Some(listener.window), 0, 0, PM_REMOVE) }
            .as_bool()
        {
            // SAFETY: a message just taken from this thread's queue.
            unsafe { DispatchMessageW(&raw const message) };
        }
        assert_eq!(
            heard.take(),
            [Event::Shortcut, Event::Notification, Event::Notification]
        );
    }

    #[test]
    fn a_long_text_is_cut_between_characters() {
        let mut room = [7; 4];
        copy_text("ab", &mut room);
        assert_eq!(room, [97, 98, 0, 0]);
        copy_text("abcdef", &mut room);
        assert_eq!(room, [97, 98, 99, 0]);
        copy_text("ab😀", &mut room);
        assert_eq!(room, [97, 98, 0, 0]);
    }
}
