//! Litebrisk LLM's setup for Windows (docs/adr/0011-installer-and-updates.md).
//!
//! `litebrisk-llm-<version>-setup.exe` carries the release zip and installs or updates the
//! app for the current user. The same executable without the zip, copied into the install
//! folder as `uninstall.exe`, removes it, or with `--modify` changes the shortcuts.
//! `--silent` does either without a window, with the current or default options;
//! `--dir <folder>` picks the folder of a new silent install.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ops;
mod ui;

use std::path::PathBuf;

use gpui::{
    App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use platform::install;
use update::PRODUCT;

use crate::ui::{Mode, Setup};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let value = |f: &str| {
        args.iter()
            .position(|a| a == f)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let exe = std::env::current_exe().ok();
    let carries = exe.as_deref().and_then(update::payload::find).is_some();
    let mode = if flag("--modify") {
        Mode::Modify
    } else if carries && !flag("--uninstall") {
        Mode::Install
    } else {
        Mode::Uninstall
    };
    let installed = install::installed(&PRODUCT);

    // The uninstaller cannot delete the folder it runs from, so it runs from a copy in the
    // temporary folder, which Windows deletes at the next restart.
    if mode == Mode::Uninstall {
        if let Some(dir) = installed.as_ref().map(|i| i.dir.clone())
            && let Some(copy) = ops::relaunch_copy(&dir)
            && std::process::Command::new(&copy)
                .args(&args)
                .spawn()
                .is_ok()
        {
            return;
        }
        if let Some(exe) = &exe
            && exe.starts_with(std::env::temp_dir())
        {
            install::delete_on_reboot(exe);
        }
    }

    if flag("--silent") {
        let quiet = |_: f32, _: &str| {};
        let result = match mode {
            Mode::Install => {
                let dir = value("--dir")
                    .map(PathBuf::from)
                    .or_else(|| installed.as_ref().map(|i| i.dir.clone()))
                    .or_else(|| install::default_dir(&PRODUCT));
                let options = installed.as_ref().map(|i| i.options).unwrap_or_default();
                match dir {
                    Some(dir) if platform::process::running_from(&dir, PRODUCT.exe).is_empty() => {
                        ops::install(&dir, options, &quiet)
                    }
                    Some(_) => Err("Litebrisk LLM is running".into()),
                    None => Err("no install folder".into()),
                }
            }
            Mode::Modify => Ok(()),
            Mode::Uninstall => match &installed {
                Some(i) => ops::uninstall(&i.dir, &quiet),
                None => Ok(()),
            },
        };
        std::process::exit(if result.is_ok() { 0 } else { 1 });
    }
    show(mode);
}

fn show(mode: Mode) {
    Application::new().run(move |cx: &mut App| {
        // 860 x 540, or smaller when the display is: the layout goes compact.
        let (mut width, mut height) = (860f32, 540f32);
        if let Some(display) = cx.primary_display() {
            let b = display.bounds().size;
            width = width.min(f32::from(b.width) - 40.).max(620.);
            height = height.min(f32::from(b.height) - 90.).max(430.);
        }
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(match mode {
                    Mode::Uninstall => "Uninstall Litebrisk LLM".into(),
                    _ => "Litebrisk LLM Setup".into(),
                }),
                appears_transparent: true,
                ..Default::default()
            }),
            is_resizable: false,
            ..Default::default()
        };
        if cx
            .open_window(options, |_, cx| cx.new(|cx| Setup::new(mode, cx)))
            .is_err()
        {
            cx.quit();
            return;
        }
        cx.on_window_closed(|cx| cx.quit()).detach();
        cx.activate(true);
    });
}
