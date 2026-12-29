//! Litebrisk LLM: run large language models on your own computer.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod attachments;
mod chat_page;
mod chat_search;
mod commands;
mod discover;
mod folder_move;
mod format;
mod hf_account;
mod icons;
mod local_api;
mod markdown_view;
mod marks;
mod model_settings;
mod models_page;
mod motion;
mod outside;
mod picks;
mod projects_page;
mod readings;
mod remote_page;
mod report_page;
mod runtime_page;
mod scrollbar;
mod shell;
mod text;
mod text_area;
mod theme;
mod updates;
mod widgets;

use gpui::{
    App, AppContext, Application, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions,
    actions, px, size,
};
use store::{DataFolder, Db, Environment, FolderLock, Language, LockError, Settings};

use crate::shell::{Failure, Shell, Started, StartupError};
use crate::text::tr;

actions!(
    shell,
    [
        OpenSettings,
        NewChat,
        Rename,
        FindChats,
        ShowChats,
        ShowModels,
        ShowDiscover,
        FocusNext,
        FocusPrevious,
        Escape,
        ShowCommands
    ]
);

fn bindings() -> Vec<KeyBinding> {
    let mut all = vec![
        KeyBinding::new("f1", ShowCommands, None),
        KeyBinding::new("ctrl-,", OpenSettings, None),
        KeyBinding::new("ctrl-n", NewChat, None),
        KeyBinding::new("f2", Rename, None),
        KeyBinding::new("ctrl-k", FindChats, None),
        KeyBinding::new("ctrl-1", ShowChats, None),
        KeyBinding::new("ctrl-2", ShowModels, None),
        KeyBinding::new("ctrl-3", ShowDiscover, None),
        KeyBinding::new("tab", FocusNext, None),
        KeyBinding::new("shift-tab", FocusPrevious, None),
        KeyBinding::new("escape", Escape, None),
    ];
    all.extend(text_area::bindings());
    all.extend(chat_page::bindings());
    all
}

/// Finds the data folder, takes it for this copy of the app, reads the settings and opens
/// the database. All of it is local and quick, and the window cannot be drawn in the right
/// theme without the settings, so this runs before the window opens.
fn start() -> Result<Started, Failure> {
    text::use_language(Language::System);
    let folder_failure = |message: String| Failure {
        title: tr("Litebrisk LLM cannot open its data folder"),
        message: format!("{}.", format::sentence(&message)).into(),
        hint: tr(
            "Nothing was changed. Fix the problem above, for example by connecting the drive \
             that holds the folder, and start Litebrisk LLM again.",
        ),
    };
    let folder =
        DataFolder::resolve(&Environment::current()).map_err(|e| folder_failure(e.to_string()))?;
    let lock = acquire_lock(&folder).map_err(|e| match e {
        LockError::InUse => Failure {
            title: tr("Litebrisk LLM is already running"),
            message: tr!(
                "Another window of Litebrisk LLM is using the data folder {folder}.",
                folder = folder.root().display()
            )
            .into(),
            hint: tr("Switch to that window, or close it and start Litebrisk LLM again."),
        },
        LockError::Io(_) => folder_failure(e.to_string()),
    })?;
    let loaded =
        Settings::load(&folder.settings_file()).map_err(|e| folder_failure(e.to_string()))?;
    text::use_language(loaded.settings.language);
    motion::reduce(loaded.settings.reduce_motion);
    let db = Db::open(&folder.database_file()).map_err(|e| Failure {
        title: tr("Litebrisk LLM cannot open its database"),
        message: format!("{}.", format::sentence(&e.to_string())).into(),
        hint: tr("Nothing was changed. The database is app.sqlite3 in the data folder."),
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
    // A copy started only to read one attached document (ADR 0024): no window, no data folder.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == documents::CHILD_ARG)
    {
        std::process::exit(documents::child_main());
    }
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
            cx.bind_keys(bindings());
            let bounds = Bounds::centered(None, size(px(1100.0), px(720.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(720.0), px(480.0))),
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
