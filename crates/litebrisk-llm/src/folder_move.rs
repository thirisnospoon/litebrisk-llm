//! Settings > Storage: moving the data folder to another place (ADR 0005).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::StreamExt;
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, PathPromptOptions, SharedString, Styled, div,
    px, relative,
};
use store::relocate::{self, Entry, MoveError};
use store::{Environment, SettingsWriter, Source};

use crate::format;
use crate::shell::{Shell, secondary, title};
use crate::text::{count, tr};
use crate::widgets::{ButtonKind, button};

/// Room left on the target drive beyond the copy, so the move never fills it to the brim.
const SPARE: u64 = 256 << 20;
/// Progress reaches the window at most once per this many bytes.
const STEP: u64 = 32 << 20;

#[derive(Default)]
pub(crate) enum Moving {
    #[default]
    Idle,
    /// The size is known and the target checked; waiting for the user's yes.
    Confirm {
        target: PathBuf,
        files: Arc<Vec<Entry>>,
        total: u64,
    },
    Copying {
        target: PathBuf,
        /// Bytes copied and checked, of twice the total.
        done: u64,
        total: u64,
        cancel: Arc<AtomicBool>,
    },
    /// Copied and checked; the database and the switch are being done.
    Switching {
        target: PathBuf,
    },
    Failed(SharedString),
}

impl Moving {
    /// The window shows only the move while it runs, so nothing writes to the old folder.
    pub(crate) fn running(&self) -> bool {
        matches!(self, Moving::Copying { .. } | Moving::Switching { .. })
    }
}

fn failure(error: &MoveError) -> SharedString {
    tr!(
        "The folder was not moved: {error}.",
        error = format::sentence(&error.to_string())
    )
    .into()
}

/// Free space where `path` would be, from its nearest folder that exists.
fn free_space(path: &Path) -> Option<u64> {
    path.ancestors()
        .find(|p| p.is_dir())
        .and_then(|p| platform::disk::free_space(p).ok())
}

impl Shell {
    fn can_move(&self) -> bool {
        matches!(self.folder.source(), Source::Default | Source::Moved)
    }

    /// What would stop a move now: something writing into the folder.
    fn move_blocker(&self) -> Option<&'static str> {
        if self.downloading() {
            return Some(tr(
                "A model is downloading. Wait for it to finish or pause it first.",
            ));
        }
        if matches!(
            self.runtime,
            crate::runtime_page::RuntimeState::Installing { .. }
        ) {
            return Some(tr(
                "llama.cpp is being installed. Wait for it to finish first.",
            ));
        }
        if self.update_downloading() {
            return Some(tr("An update is downloading. Wait for it to finish first."));
        }
        if self.replying() {
            return Some(tr(
                "A reply is being written. Stop it or wait for it first.",
            ));
        }
        None
    }

    fn pick_move_target(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr("Move here").into()),
        });
        let folder = self.folder.clone();
        cx.spawn(async move |this, cx| {
            let parent = match picked.await {
                Ok(Ok(Some(mut paths))) if !paths.is_empty() => paths.swap_remove(0),
                _ => return,
            };
            let survey = cx.background_executor().spawn(async move {
                let target = relocate::target(&folder, &parent)?;
                let files = relocate::survey(folder.root())?;
                let database = std::fs::metadata(folder.database_file()).map_or(0, |m| m.len());
                let total = files.iter().map(|f| f.size).sum::<u64>() + database;
                Ok::<_, MoveError>((target, files, total))
            });
            let surveyed = survey.await;
            let _ = this.update(cx, |this, cx| {
                this.moving = match surveyed {
                    Ok((target, files, total)) => match free_space(&target) {
                        Some(free) if free < total.saturating_add(SPARE) => Moving::Failed(
                            tr!(
                                "{drive} has {free} free; the folder needs {needed}.",
                                drive = target.display(),
                                free = format::bytes(free),
                                needed = format::bytes(total.saturating_add(SPARE))
                            )
                            .into(),
                        ),
                        _ => Moving::Confirm {
                            target,
                            files: Arc::new(files),
                            total,
                        },
                    },
                    Err(error) => Moving::Failed(failure(&error)),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn start_move(&mut self, cx: &mut Context<Self>) {
        if let Some(reason) = self.move_blocker() {
            self.moving = Moving::Failed(reason.into());
            cx.notify();
            return;
        }
        let Moving::Confirm {
            target,
            files,
            total,
        } = std::mem::take(&mut self.moving)
        else {
            return;
        };
        // Nothing may read from or write to the folder while it is copied: the model and
        // the local API stop, and the window shows only the move.
        self.finish_deletions(cx);
        self.stop_measuring();
        self.stop_server(cx);
        self.stop_api_for_move();
        let cancel = Arc::new(AtomicBool::new(false));
        self.moving = Moving::Copying {
            target: target.clone(),
            done: 0,
            total,
            cancel: cancel.clone(),
        };
        cx.notify();

        let root = self.folder.root().to_path_buf();
        let (progress, mut steps) = futures::channel::mpsc::unbounded();
        let copy = cx.background_executor().spawn({
            let target = target.clone();
            async move {
                let mut shown = 0;
                relocate::copy(&root, &target, &files, &cancel, |done| {
                    if done - shown >= STEP {
                        shown = done;
                        let _ = progress.unbounded_send(done);
                    }
                })
            }
        });
        cx.spawn(async move |this, cx| {
            while let Some(done) = steps.next().await {
                let updated = this.update(cx, |this, cx| {
                    if let Moving::Copying { done: shown, .. } = &mut this.moving {
                        *shown = done;
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let copied = copy.await;
            let _ = this.update(cx, |this, cx| this.copied(copied, target, cx));
        })
        .detach();
    }

    fn copied(&mut self, copied: Result<(), MoveError>, target: PathBuf, cx: &mut Context<Self>) {
        if let Err(error) = copied {
            self.move_failed(&error, &target, cx);
            return;
        }
        self.moving = Moving::Switching {
            target: target.clone(),
        };
        cx.notify();
        let old = self.folder.root().to_path_buf();
        let database = self.db.copy_to(&target.join("app.sqlite3"), &old, &target);
        let settings = self.settings.clone();
        cx.spawn(async move |this, cx| {
            let switched = async {
                database.await.map_err(|e| MoveError::Io {
                    path: PathBuf::from("app.sqlite3"),
                    error: std::io::Error::other(e.to_string()),
                })?;
                // What is in memory is newest; the file copied may lag a save in flight.
                SettingsWriter::new(target.join("settings.json"))
                    .save(1, &settings)
                    .map_err(|e| MoveError::Io {
                        path: PathBuf::from("settings.json"),
                        error: std::io::Error::other(e.to_string()),
                    })?;
                relocate::switch(&Environment::current(), &old, &target)
            }
            .await;
            let _ = this.update(cx, |this, cx| match switched {
                Ok(()) => this.restart_moved(cx),
                Err(error) => this.move_failed(&error, &target, cx),
            });
        })
        .detach();
    }

    fn move_failed(&mut self, error: &MoveError, target: &Path, cx: &mut Context<Self>) {
        relocate::abandon(target);
        self.moving = match error {
            MoveError::Cancelled => Moving::Idle,
            _ => Moving::Failed(failure(error)),
        };
        self.api_at_start(cx);
        cx.notify();
    }

    /// Starts the app again from the new folder and closes this copy. The new copy waits
    /// for this one to end, then deletes the old folder.
    fn restart_moved(&mut self, cx: &mut Context<Self>) {
        let started = std::env::current_exe().and_then(|exe| {
            std::process::Command::new(exe)
                .arg("--after-move")
                .arg(std::process::id().to_string())
                .spawn()
        });
        match started {
            Ok(_) => cx.quit(),
            Err(e) => {
                // The pointer is switched; the next start uses the new folder whatever happens.
                self.moving = Moving::Failed(
                    tr!(
                        "The folder was copied, but Litebrisk LLM could not start again ({e}). \
                         Close it and start it again to finish the move.",
                        e
                    )
                    .into(),
                );
                cx.notify();
            }
        }
    }

    fn cancel_move(&mut self) {
        if let Moving::Copying { cancel, .. } = &self.moving {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// After a move, deletes the old folder in the background and says where the data is
    /// now, and what stayed behind.
    pub(crate) fn finish_move(&mut self, cx: &mut Context<Self>) {
        let folder = self.folder.clone();
        let finished = cx
            .background_executor()
            .spawn(async move { relocate::finish(&folder) });
        cx.spawn(async move |this, cx| {
            let Some(finished) = finished.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let here = this.folder.root().display().to_string();
                this.notice = Some(
                    if finished.kept == 0 {
                        tr!(
                            "The data folder is now {here}. The old folder was deleted.",
                            here
                        )
                    } else {
                        let files = count!(finished.kept, "1 file", "{n} files");
                        tr!(
                            "The data folder is now {here}. The app did not write {files}, so \
                             they stayed in {old}.",
                            here,
                            files,
                            old = finished.old.display()
                        )
                    }
                    .into(),
                );
                cx.notify();
            });
        })
        .detach();
    }

    /// The part of Settings > Storage about moving the folder.
    pub(crate) fn move_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(16.))
            .child(tr("Move"));
        if !self.can_move() {
            return section
                .child(secondary(
                    t,
                    tr(
                        "This folder is set by the LITEBRISK_LLM_DATA variable or by a portable \
                         copy, so it moves with them, not from here.",
                    ),
                ))
                .into_any_element();
        }
        section = section.child(secondary(
            t,
            tr(
                "Copies everything to another folder or drive, checks the copy, then starts \
                 again from there and deletes the old folder. Imported models outside it stay \
                 where they are.",
            ),
        ));
        match &self.moving {
            Moving::Confirm { target, total, .. } => {
                section = section
                    .child(tr!(
                        "Move {size} to {folder}? A loaded model stops while the folder is copied.",
                        size = format::bytes(*total),
                        folder = target.display()
                    ))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(button(
                                "move-yes",
                                tr("Move"),
                                ButtonKind::Primary,
                                t,
                                cx.listener(|this, _, _, cx| this.start_move(cx)),
                            ))
                            .child(button(
                                "move-no",
                                tr("Cancel"),
                                ButtonKind::Secondary,
                                t,
                                cx.listener(|this, _, _, cx| {
                                    this.moving = Moving::Idle;
                                    cx.notify();
                                }),
                            )),
                    );
            }
            state => {
                if let Moving::Failed(message) = state {
                    section = section.child(div().text_color(t.error).child(message.clone()));
                }
                section = section.child(div().flex().child(button(
                    "move-pick",
                    tr("Move to another folder"),
                    ButtonKind::Secondary,
                    t,
                    cx.listener(|this, _, _, cx| this.pick_move_target(cx)),
                )));
            }
        }
        section.into_any_element()
    }

    /// The window while the folder is copied.
    pub(crate) fn move_screen(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        let (target, line, fraction, cancel) = match &self.moving {
            Moving::Copying {
                target,
                done,
                total,
                ..
            } => {
                let whole = total.saturating_mul(2).max(1);
                let fraction = (*done as f64 / whole as f64).clamp(0., 1.);
                (
                    target,
                    tr!(
                        "Copying and checking: {done} of {total}",
                        done = format::bytes(done / 2),
                        total = format::bytes(*total)
                    ),
                    fraction,
                    true,
                )
            }
            Moving::Switching { target } => (
                target,
                tr("Copying the database and switching to the new folder").to_owned(),
                1.,
                false,
            ),
            _ => return div().into_any_element(),
        };
        let mut screen = div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(32.))
            .child(title(tr("Moving the data folder")))
            .child(secondary(t, tr!("To {folder}", folder = target.display())))
            .child(line)
            .child(
                div()
                    .w(px(360.))
                    .h(px(6.))
                    .rounded(px(3.))
                    .bg(t.divider)
                    .child(
                        div()
                            .h_full()
                            .rounded(px(3.))
                            .bg(t.fill)
                            .w(relative(fraction as f32)),
                    ),
            )
            .child(secondary(
                t,
                tr(
                    "Litebrisk LLM starts again from the new folder when the copy is checked. \
                     Until then the old folder stays in use, so cancelling or a crash loses \
                     nothing.",
                ),
            ));
        if cancel {
            screen = screen.child(div().flex().child(button(
                "move-cancel",
                tr("Cancel"),
                ButtonKind::Secondary,
                t,
                cx.listener(|this, _, _, cx| {
                    this.cancel_move();
                    cx.notify();
                }),
            )));
        }
        screen.into_any_element()
    }
}
