//! Litebrisk LLM: run large language models on your own computer.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod attachments;
mod chat_page;
mod chat_search;
mod discover;
mod folder_move;
mod format;
mod hf_account;
mod icons;
mod local_api;
mod markdown_view;
mod model_settings;
mod models_page;
mod picks;
mod projects_page;
mod readings;
mod remote_page;
mod report_page;
mod runtime_page;
mod shell;
mod text_area;
mod theme;
mod updates;
mod widgets;

use gpui::{
    App, AppContext, Application, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions,
    actions, px, size,
};
use store::{DataFolder, Db, Environment, FolderLock, LockError, Settings};

use crate::shell::{Failure, Shell, Started, StartupError};

actions!(
    shell,
    [
        OpenSettings,
        NewChat,
        FindChats,
        FocusNext,
        FocusPrevious,
        Escape
    ]
);

const FOLDER_PROBLEM: &str = "Litebrisk LLM cannot open its data folder";
const FOLDER_HINT: &str = "Nothing was changed. Fix the problem above, for example by connecting \
     the drive that holds the folder, and start Litebrisk LLM again.";

/// Finds the data folder, takes it for this copy of the app, reads the settings and opens
/// the database. All of it is local and quick, and the window cannot be drawn in the right
/// theme without the settings, so this runs before the window opens.
fn start() -> Result<Started, Failure> {
    let folder_failure = |message: String| Failure {
        title: FOLDER_PROBLEM,
        message: format!("{}.", format::sentence(&message)).into(),
        hint: FOLDER_HINT,
    };
    let folder =
        DataFolder::resolve(&Environment::current()).map_err(|e| folder_failure(e.to_string()))?;
    let lock = acquire_lock(&folder).map_err(|e| match e {
        LockError::InUse => Failure {
            title: "Litebrisk LLM is already running",
            message: format!(
                "Another window of Litebrisk LLM is using the data folder {}.",
                folder.root().display()
            )
            .into(),
            hint: "Switch to that window, or close it and start Litebrisk LLM again.",
        },
        LockError::Io(_) => folder_failure(e.to_string()),
    })?;
    let loaded =
        Settings::load(&folder.settings_file()).map_err(|e| folder_failure(e.to_string()))?;
    let db = Db::open(&folder.database_file()).map_err(|e| Failure {
        title: "Litebrisk LLM cannot open its database",
        message: format!("{}.", format::sentence(&e.to_string())).into(),
        hint: "Nothing was changed. The database is app.sqlite3 in the data folder.",
    })?;
    Ok(Started {
        notice: loaded.problem.map(|p| p.to_string().into()),
        settings: loaded.settings,
        folder,
        lock,
        db,
    })
}

/// Takes the data folder, waiting up to a second for a copy that is closing to let go of it,
/// so that closing the app and starting it again right away works.
fn acquire_lock(folder: &DataFolder) -> Result<FolderLock, LockError> {
    let mut tries = 0;
    loop {
        match FolderLock::acquire(folder) {
            Err(LockError::InUse) if tries < 10 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

fn main() {
    // Started by an update or a move of the data folder: the copy that did it is closing and
    // still holds the folder, so wait for it to end first.
    let args: Vec<String> = std::env::args().collect();
    if let Some(pid) = args
        .iter()
        .position(|a| a == "--after-update" || a == "--after-move")
        .and_then(|i| args.get(i + 1))
        .and_then(|p| p.parse::<u32>().ok())
    {
        platform::process::wait_for_exit(pid, std::time::Duration::from_secs(15));
    }
    let start = start();
    Application::new()
        .with_assets(icons::Assets)
        .run(move |cx: &mut App| {
            cx.bind_keys([
                KeyBinding::new("ctrl-,", OpenSettings, None),
                KeyBinding::new("ctrl-n", NewChat, None),
                KeyBinding::new("ctrl-k", FindChats, None),
                KeyBinding::new("tab", FocusNext, None),
                KeyBinding::new("shift-tab", FocusPrevious, None),
                KeyBinding::new("escape", Escape, None),
            ]);
            cx.bind_keys(text_area::bindings());
            let bounds = Bounds::centered(None, size(px(1100.0), px(720.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Litebrisk LLM".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let opened = match start {
                Ok(started) => cx
                    .open_window(options, |window, cx| {
                        cx.new(|cx| Shell::new(started, window, cx))
                    })
                    .map(|_| ()),
                Err(failure) => cx
                    .open_window(options, |window, cx| {
                        cx.new(|cx| StartupError::new(failure, window, cx))
                    })
                    .map(|_| ()),
            };
            if let Err(error) = opened {
                eprintln!("cannot open the main window: {error:#}");
                cx.quit();
            }
        });
}
