//! The work behind the pages: install, change and uninstall. Each reports a fraction and a
//! line for the progress bar, and runs on a background thread.

use std::path::{Path, PathBuf};

use platform::install::{self, Options};
use update::{PRODUCT, apply, payload};

pub(crate) const VERSION: &str = update::CURRENT;

pub(crate) type Report<'a> = &'a (dyn Fn(f32, &str) + Sync);

/// Installs the zip this executable carries into `dir` (a new folder, or an install that is
/// updated in place) and registers it with `options`.
pub(crate) fn install(dir: &Path, options: Options, report: Report<'_>) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let at = payload::find(&exe).ok_or("this program has no Litebrisk LLM inside it")?;
    report(0.05, "Preparing the folder");
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let zip = dir.join(".litebrisk-llm-setup.zip");
    report(0.15, "Unpacking Litebrisk LLM");
    payload::extract(&exe, at, &zip).map_err(|e| format!("cannot write {}: {e}", zip.display()))?;
    report(0.40, "Copying files");
    let installed = apply::install(&zip, dir, None);
    let _ = std::fs::remove_file(&zip);
    installed.map_err(|e| e.to_string())?;
    apply::clean_old(dir);
    report(0.80, "Adding the uninstaller");
    let uninstaller = dir.join("uninstall.exe");
    if uninstaller.exists() {
        // An older uninstaller may be the file running a Modify: move it aside first.
        let aside = dir.join(format!("uninstall.exe{}", apply::OLD_SUFFIX));
        let _ = std::fs::remove_file(&aside);
        let _ = std::fs::rename(&uninstaller, &aside);
    }
    payload::copy_head(&exe, at.0, &uninstaller)
        .map_err(|e| format!("cannot write the uninstaller: {e}"))?;
    report(0.90, "Adding Litebrisk LLM to Start");
    install::register(&PRODUCT, dir, VERSION, options, install::size_kb(dir))
        .map_err(|e| format!("cannot register Litebrisk LLM with Windows: {e}"))?;
    report(1.0, "Done");
    Ok(())
}

/// Applies new shortcut options to the installed copy (Apps & features > Modify).
pub(crate) fn modify(
    dir: &Path,
    version: &str,
    options: Options,
    report: Report<'_>,
) -> Result<(), String> {
    report(0.4, "Updating the shortcuts");
    install::register(&PRODUCT, dir, version, options, install::size_kb(dir))
        .map_err(|e| format!("cannot update the shortcuts: {e}"))?;
    report(1.0, "Done");
    Ok(())
}

/// Removes the shortcuts, the Apps & features entry and the installed files. The data
/// folder is never touched.
pub(crate) fn uninstall(dir: &Path, report: Report<'_>) -> Result<(), String> {
    report(0.2, "Removing the shortcuts");
    // The files go even when a shortcut could not: stopping here would leave an install
    // that Apps & features no longer lists.
    let unregistered = install::unregister(&PRODUCT);
    report(0.5, "Deleting files");
    let removed = apply::uninstall(dir);
    report(1.0, "Done");
    let mut problems = Vec::new();
    if let Err(e) = unregistered {
        problems.push(format!("Some shortcuts could not be removed: {e}."));
    }
    if removed.left > 0 {
        problems.push(format!(
            "{} file(s) were in use and could not be deleted: close Litebrisk LLM, then delete {}.",
            removed.left,
            dir.display()
        ));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join(" "))
    }
}

/// The data folder the installed copy uses, if it exists: the one a move pointed to, or
/// the default (ADR 0005). Read only; nothing is created.
pub(crate) fn data_folder() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let pointer = var("LOCALAPPDATA").map(|d| d.join(PRODUCT.name).join("location"));
    let moved = pointer
        .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() < 32 * 1024))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|text| PathBuf::from(text.trim()))
        .filter(|p| p.is_absolute());
    moved
        .or_else(|| var("USERPROFILE").map(|d| d.join(PRODUCT.name)))
        .filter(|p| p.is_dir())
}

/// An uninstaller running from the folder it deletes copies itself to the temporary folder
/// and runs from there. Returns the copy to start, when that is needed.
pub(crate) fn relaunch_copy(dir: &Path) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    if !exe.parent().is_some_and(|p| install::same_dir(p, dir)) {
        return None;
    }
    let copy = std::env::temp_dir().join(format!(
        "litebrisk-llm-uninstall-{}.exe",
        std::process::id()
    ));
    std::fs::copy(&exe, &copy).ok()?;
    Some(copy)
}

/// Starts the installed app.
pub(crate) fn launch(dir: &Path) {
    let _ = std::process::Command::new(dir.join(update::PRODUCT.exe))
        .current_dir(dir)
        .spawn();
}

/// `4.2 GB`, `380 MB`.
pub(crate) fn size(kb: u64) -> String {
    let mb = kb as f64 / 1024.0;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{mb:.0} MB")
    }
}
