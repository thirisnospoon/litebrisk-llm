//! A per-user install on Windows (docs/adr/0011-installer-and-updates.md): the Apps &
//! features entry under `HKEY_CURRENT_USER`, shortcuts in Start and on the Desktop, and
//! the few file operations an installer needs. Nothing here needs administrator rights.
//!
//! The setup writes this, an update keeps the version current, the uninstaller removes it.
//! What to call things comes from the caller in a [`Product`], so this crate names nothing.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IPersistFile,
};
use windows::Win32::System::LibraryLoader::{
    BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegGetValueW,
    RegSetValueExW,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHCNE_ASSOCCHANGED,
    SHCNF_IDLIST, SHChangeNotify, SHGetKnownFolderPath, ShellLink,
};
use windows::core::{GUID, Interface, PCWSTR};

/// How the product is named to Windows.
#[derive(Debug, Clone, Copy)]
pub struct Product {
    /// The name in Apps & features, the install folder and the shortcuts.
    pub name: &'static str,
    /// The executable in the install folder.
    pub exe: &'static str,
    pub publisher: &'static str,
    /// The project's home page.
    pub url: &'static str,
}

/// What an install sets up besides the files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub start_menu: bool,
    pub desktop: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            start_menu: true,
            desktop: false,
        }
    }
}

/// An install registered for this user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub dir: PathBuf,
    pub version: String,
    pub options: Options,
}

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

fn uninstall_key(product: &Product) -> String {
    format!(r"{UNINSTALL}\{}", product.name)
}

/// Where a new install goes: `%LOCALAPPDATA%\Programs\<name>`.
pub fn default_dir(product: &Product) -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(|d| PathBuf::from(d).join("Programs").join(product.name))
}

/// The install registered for this user, when its executable is still there.
pub fn installed(product: &Product) -> Option<Installed> {
    let key = uninstall_key(product);
    let dir = PathBuf::from(get_string(HKEY_CURRENT_USER, &key, "InstallLocation")?);
    if !dir.join(product.exe).is_file() {
        return None;
    }
    let flag = |name: &str, default: bool| {
        get_dword(HKEY_CURRENT_USER, &key, name).map_or(default, |v| v != 0)
    };
    let defaults = Options::default();
    Some(Installed {
        version: get_string(HKEY_CURRENT_USER, &key, "DisplayVersion").unwrap_or_default(),
        options: Options {
            start_menu: flag("StartMenuShortcut", defaults.start_menu),
            desktop: flag("DesktopShortcut", defaults.desktop),
        },
        dir,
    })
}

/// Whether the running executable is the registered install, not a portable copy or a
/// build.
pub fn is_installed_exe(product: &Product) -> bool {
    let (Ok(exe), Some(installed)) = (std::env::current_exe(), installed(product)) else {
        return false;
    };
    exe.parent()
        .is_some_and(|dir| same_dir(dir, &installed.dir))
}

/// Whether two paths name the same folder, as Windows compares names.
pub fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_lowercase()
    };
    norm(a) == norm(b)
}

/// Registers the files in `dir` as `version`: the Apps & features entry and the shortcuts
/// `options` ask for. Run again to change the options; shortcuts no longer wanted go.
pub fn register(
    product: &Product,
    dir: &Path,
    version: &str,
    options: Options,
    size_kb: u64,
) -> io::Result<()> {
    let exe = dir.join(product.exe);
    let exe_text = exe.display().to_string();
    let uninstaller = dir.join("uninstall.exe").display().to_string();
    let key = Key::create(&uninstall_key(product))?;
    key.set("DisplayName", product.name)?;
    key.set("DisplayVersion", version)?;
    key.set("Publisher", product.publisher)?;
    key.set("DisplayIcon", &format!("{exe_text},0"))?;
    key.set("InstallLocation", &dir.display().to_string())?;
    key.set("UninstallString", &format!("\"{uninstaller}\""))?;
    key.set(
        "QuietUninstallString",
        &format!("\"{uninstaller}\" --silent"),
    )?;
    key.set("ModifyPath", &format!("\"{uninstaller}\" --modify"))?;
    key.set("URLInfoAbout", product.url)?;
    key.set("HelpLink", &format!("{}/issues", product.url))?;
    key.set_dword("EstimatedSize", u32::try_from(size_kb).unwrap_or(u32::MAX))?;
    key.set_dword("NoRepair", 1)?;
    key.set_dword("StartMenuShortcut", options.start_menu.into())?;
    key.set_dword("DesktopShortcut", options.desktop.into())?;
    shortcuts(product, Some((&exe, dir)), options)?;
    notify_shell();
    Ok(())
}

/// The version Apps & features shows, after an update in place.
pub fn set_version(product: &Product, version: &str) -> io::Result<()> {
    Key::create(&uninstall_key(product))?.set("DisplayVersion", version)
}

/// Removes the shortcuts and the Apps & features entry; the files stay for the caller. The
/// entry goes last, so an uninstall that stops half way can be run again from it.
pub fn unregister(product: &Product) -> io::Result<()> {
    let removed = shortcuts(
        product,
        None,
        Options {
            start_menu: false,
            desktop: false,
        },
    );
    let key = wide(&uninstall_key(product));
    // SAFETY: `key` is a NUL-terminated UTF-16 string that outlives the call.
    let deleted = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr())) };
    notify_shell();
    removed?;
    check(deleted).or_else(|e| {
        if deleted == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(e)
        }
    })
}

/// The size of the files under `dir` in KB, for Apps & features.
pub fn size_kb(dir: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            match entry.metadata() {
                Ok(m) if m.is_dir() => stack.push(entry.path()),
                Ok(m) => total += m.len(),
                Err(_) => {}
            }
        }
    }
    total / 1024
}

/// Asks Windows to delete `path` (a file or an empty folder) at the next restart. False when
/// Windows refused, which it does without administrator rights for some paths.
pub fn delete_on_reboot(path: &Path) -> bool {
    let p = wide_path(path);
    // SAFETY: `p` is NUL-terminated and outlives the call; a null target means delete.
    unsafe {
        MoveFileExW(
            PCWSTR(p.as_ptr()),
            PCWSTR::null(),
            MOVEFILE_DELAY_UNTIL_REBOOT,
        )
    }
    .is_ok()
}

/// Replaces the application manifest (resource 1 of type 24) of `exe` with `xml`. GPUI
/// embeds its own; the setup's adds "no elevation", which Windows would otherwise guess
/// wrong for a file whose name says setup.
pub fn set_manifest(exe: &Path, xml: &str) -> io::Result<()> {
    let p = wide_path(exe);
    // SAFETY: `p` is NUL-terminated and outlives the call.
    let update = unsafe { BeginUpdateResourceW(PCWSTR(p.as_ptr()), false) }?;
    // Integer resource ids are passed as pointers whose value is the id (MAKEINTRESOURCE);
    // 0x0409 is the language GPUI's manifest is compiled with, so this replaces it.
    let int_resource = |id: usize| PCWSTR(std::ptr::without_provenance(id));
    let len = u32::try_from(xml.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "manifest too large"))?;
    // SAFETY: `update` came from BeginUpdateResourceW above and is ended below on every
    // path; the data pointer and length describe `xml`, which outlives the call.
    let written = unsafe {
        UpdateResourceW(
            update,
            int_resource(24),
            int_resource(1),
            0x0409,
            Some(xml.as_ptr().cast()),
            len,
        )
    };
    // SAFETY: ends the update begun above, discarding it when the write failed.
    let ended = unsafe { EndUpdateResourceW(update, written.is_err()) };
    written?;
    ended?;
    Ok(())
}

/// Creates or removes the Start menu and Desktop shortcuts. `target` is the executable and
/// its folder; `None` only removes.
fn shortcuts(
    product: &Product,
    target: Option<(&Path, &Path)>,
    options: Options,
) -> io::Result<()> {
    let file = format!("{}.lnk", product.name);
    let mut first_error = None;
    for (folder, wanted) in [
        (&FOLDERID_Programs, options.start_menu),
        (&FOLDERID_Desktop, options.desktop),
    ] {
        let Some(dir) = known_folder(folder) else {
            continue;
        };
        let link = dir.join(&file);
        let result = match target {
            Some((exe, work)) if wanted => write_shortcut(&link, exe, work, product.name),
            _ => match std::fs::remove_file(&link) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
        };
        if let Err(e) = result {
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: `id` is a valid known-folder id; the returned string is freed below.
    let path = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?;
    // SAFETY: on success the API returns a NUL-terminated string it allocated.
    let text = unsafe { path.as_wide() };
    let dir = PathBuf::from(OsString::from_wide(text));
    // SAFETY: the string came from SHGetKnownFolderPath, which says to free it this way.
    unsafe { CoTaskMemFree(Some(path.0.cast())) };
    Some(dir)
}

/// A shell link through the shell's own `IShellLinkW`, which handles redirected folders and
/// any characters in the paths.
fn write_shortcut(link: &Path, exe: &Path, dir: &Path, description: &str) -> io::Result<()> {
    // SAFETY: initializes COM on this thread; balanced by the CoUninitialize below when it
    // succeeded (S_FALSE, already initialized, also needs the call).
    let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let result = (|| -> windows::core::Result<()> {
        // SAFETY: creates the shell's link object; COM is initialized above.
        let shell_link: IShellLinkW =
            unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
        let exe_w = wide_path(exe);
        let dir_w = wide_path(dir);
        let description_w = wide(description);
        // SAFETY: each string is NUL-terminated and outlives its call.
        unsafe { shell_link.SetPath(PCWSTR(exe_w.as_ptr())) }?;
        // SAFETY: as above.
        unsafe { shell_link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr())) }?;
        // SAFETY: as above.
        unsafe { shell_link.SetIconLocation(PCWSTR(exe_w.as_ptr()), 0) }?;
        // SAFETY: as above.
        unsafe { shell_link.SetDescription(PCWSTR(description_w.as_ptr())) }?;
        let file: IPersistFile = shell_link.cast()?;
        let link_w = wide_path(link);
        // SAFETY: `link_w` is NUL-terminated and outlives the call.
        unsafe { file.Save(PCWSTR(link_w.as_ptr()), true) }
    })();
    if init.is_ok() {
        // SAFETY: balances the successful CoInitializeEx above on the same thread.
        unsafe { CoUninitialize() };
    }
    result.map_err(io::Error::from)
}

/// Explorer refreshes Start and the Desktop without a restart.
fn notify_shell() {
    // SAFETY: no items are passed; the event means "associations changed".
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn wide_path(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn check(code: WIN32_ERROR) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code.0 as i32))
    }
}

/// An open registry key under `HKEY_CURRENT_USER`, closed on drop.
struct Key(HKEY);

impl Key {
    fn create(sub: &str) -> io::Result<Self> {
        let sub = wide(sub);
        let mut key = HKEY::default();
        // SAFETY: `sub` is NUL-terminated and outlives the call; `key` is a writable HKEY
        // that `Key` closes.
        check(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(sub.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_WRITE,
                None,
                &mut key,
                None,
            )
        })?;
        Ok(Self(key))
    }

    fn set(&self, name: &str, value: &str) -> io::Result<()> {
        let name = wide(name);
        let data: Vec<u8> = wide(value).iter().flat_map(|u| u.to_le_bytes()).collect();
        // SAFETY: the key is open; `name` is NUL-terminated and `data` is a NUL-terminated
        // UTF-16 string as REG_SZ wants, both outliving the call.
        check(unsafe { RegSetValueExW(self.0, PCWSTR(name.as_ptr()), None, REG_SZ, Some(&data)) })
    }

    fn set_dword(&self, name: &str, value: u32) -> io::Result<()> {
        let name = wide(name);
        // SAFETY: the key is open; `name` is NUL-terminated and the data is four bytes.
        check(unsafe {
            RegSetValueExW(
                self.0,
                PCWSTR(name.as_ptr()),
                None,
                REG_DWORD,
                Some(&value.to_le_bytes()),
            )
        })
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key was opened by `Key::create` and is closed once, here.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

pub(crate) fn get_string(root: HKEY, sub: &str, name: &str) -> Option<String> {
    let (sub, name) = (wide(sub), wide(name));
    let mut buf = vec![0u16; 1024];
    let mut bytes = (buf.len() * 2) as u32;
    // SAFETY: the strings are NUL-terminated; `buf` is writable for `bytes` bytes, which the
    // call updates to what it wrote.
    check(unsafe {
        RegGetValueW(
            root,
            PCWSTR(sub.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    })
    .ok()?;
    let len = (bytes as usize / 2).min(buf.len());
    let text = &buf[..len];
    let text = text.split(|&u| u == 0).next().unwrap_or_default();
    Some(String::from_utf16_lossy(text))
}

pub(crate) fn get_dword(root: HKEY, sub: &str, name: &str) -> Option<u32> {
    let (sub, name) = (wide(sub), wide(name));
    let mut value = 0u32;
    let mut bytes = 4u32;
    // SAFETY: the strings are NUL-terminated; `value` is writable for four bytes.
    check(unsafe {
        RegGetValueW(
            root,
            PCWSTR(sub.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut bytes),
        )
    })
    .ok()?;
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_compare_as_windows_does() {
        assert!(same_dir(Path::new(r"C:\Apps\X\"), Path::new(r"c:\apps\x")));
        assert!(!same_dir(Path::new(r"C:\Apps\X"), Path::new(r"C:\Apps\XY")));
    }

    #[test]
    fn a_product_that_was_never_installed_is_not_found() {
        let product = Product {
            name: "Litebrisk test product that is never installed",
            exe: "nothing.exe",
            publisher: "test",
            url: "https://example.invalid",
        };
        assert_eq!(installed(&product), None);
        assert!(!is_installed_exe(&product));
        // Removing what is not there is not an error.
        unregister(&product).unwrap();
    }
}
