//! Updates from inside the app (docs/adr/0011-installer-and-updates.md): Settings > General,
//! the check at start when the user turned it on, and the notice in the status bar.
//!
//! Nothing is installed without a click. The check is one request for the signed manifest;
//! the zip is downloaded pinned to it and checked file by file before any file is replaced.

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::StreamExt;
use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement, SharedString, Styled, div,
    prelude::FluentBuilder, px, relative,
};
use net::{Cancel, DownloadError, FetchError, Hosts, Net, Progress};
use update::{Feed, Manifest, UpdateError};

use crate::format;
use crate::shell::{SettingsSection, Shell, secondary, title};
use crate::text::tr;
use crate::widgets::{ButtonKind, button, checkbox, text_button, unavailable};

/// A check at start runs once a day at most.
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Default)]
pub(crate) enum UpdateState {
    #[default]
    Idle,
    Checking,
    /// The last check the user asked for found nothing newer.
    UpToDate,
    Available(Manifest),
    Downloading {
        manifest: Manifest,
        progress: Progress,
        cancel: Cancel,
    },
    Installing(Manifest),
    /// The new files are in place; a restart runs them.
    Ready(Manifest),
    Failed {
        message: SharedString,
        /// The update could not be verified: the release page is the way forward.
        unverified: bool,
    },
}

#[derive(Default)]
pub(crate) struct Updates {
    pub(crate) state: UpdateState,
    /// Guards against a result arriving for a check or download that was replaced.
    generation: u64,
    /// The folder this copy can update; `None` for a build from source.
    dir: Option<PathBuf>,
    /// The status bar notice was put away for this run.
    hidden: bool,
}

impl Updates {
    pub(crate) fn new() -> Self {
        Self {
            dir: update::updatable_dir(),
            ..Self::default()
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Shell {
    /// At start: removes what the last update replaced, and looks for a new version when
    /// the user turned that on and the last look is a day old.
    pub(crate) fn updates_at_start(&mut self, cx: &mut Context<Self>) {
        if let Some(dir) = self.updates.dir.clone() {
            cx.background_executor()
                .spawn(async move { update::apply::clean_old(&dir) })
                .detach();
        }
        let due = self
            .settings
            .updates_checked_at
            .is_none_or(|at| now().saturating_sub(at) >= CHECK_EVERY.as_secs());
        if self.settings.check_updates && !self.settings.work_offline && due {
            self.check_for_update(false, cx);
        }
    }

    /// The network updates go through: the app's, or in a debug build pointed at a test
    /// feed, one that may talk to the loopback address.
    fn update_net(&self) -> Net {
        if Feed::test_override().is_some() {
            let net = Net::new("Litebrisk-LLM-test", Hosts::LOCAL_TEST);
            net.set_offline(self.settings.work_offline);
            net
        } else {
            self.net.clone()
        }
    }

    pub(crate) fn check_for_update(&mut self, manual: bool, cx: &mut Context<Self>) {
        if matches!(
            self.updates.state,
            UpdateState::Checking
                | UpdateState::Downloading { .. }
                | UpdateState::Installing(_)
                | UpdateState::Ready(_)
        ) {
            return;
        }
        self.updates.generation += 1;
        let generation = self.updates.generation;
        self.updates.state = UpdateState::Checking;
        // Dropping the last handle of a Cancel cancels the request, so it lives as long as
        // the request does; so does the network a test feed gets.
        let (net, cancel) = (self.update_net(), Cancel::new());
        let work = update::latest(&net, &Feed::current(), update::CURRENT, &cancel);
        cx.spawn(async move |this, cx| {
            let result = work.await;
            drop((net, cancel));
            let _ = this.update(cx, |this, cx| {
                if this.updates.generation == generation {
                    this.update_checked(result, manual, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn update_checked(
        &mut self,
        result: Result<Option<Manifest>, UpdateError>,
        manual: bool,
        cx: &mut Context<Self>,
    ) {
        let answered = result.is_ok();
        self.updates.state = match result {
            Ok(Some(m)) if manual || self.settings.skipped_version.as_ref() != Some(&m.version) => {
                self.updates.hidden = false;
                UpdateState::Available(m)
            }
            Ok(_) if manual => UpdateState::UpToDate,
            Ok(_) => UpdateState::Idle,
            // A check at start that fails says nothing: the user did not ask for it now,
            // and the next start tries again.
            Err(_) if !manual => UpdateState::Idle,
            Err(e) => failed(&e),
        };
        // An answer counts as a look; a check that failed is tried again at the next start.
        if answered {
            self.settings.updates_checked_at = Some(now());
            self.save_settings(cx);
        }
        cx.notify();
    }

    fn set_check_updates(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings.check_updates = on;
        self.save_settings(cx);
        if on && !self.settings.work_offline {
            self.check_for_update(false, cx);
        }
        cx.notify();
    }

    fn skip_update(&mut self, cx: &mut Context<Self>) {
        if let UpdateState::Available(m) = &self.updates.state {
            self.settings.skipped_version = Some(m.version.clone());
            self.updates.state = UpdateState::Idle;
            self.save_settings(cx);
            cx.notify();
        }
    }

    fn download_update(&mut self, cx: &mut Context<Self>) {
        let UpdateState::Available(m) = &self.updates.state else {
            return;
        };
        let m = m.clone();
        self.updates.generation += 1;
        let generation = self.updates.generation;
        let cancel = Cancel::new();
        let downloads = self.folder_downloads();
        let part = downloads.join(format!("{}.part", m.zip_name));
        let net = self.update_net();
        // A new data folder has no downloads folder until something is downloaded.
        let made = cx.background_executor().spawn({
            let downloads = downloads.clone();
            async move { std::fs::create_dir_all(&downloads) }
        });
        self.updates.state = UpdateState::Downloading {
            manifest: m.clone(),
            progress: Progress { done: 0, total: 0 },
            cancel: cancel.clone(),
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            if let Err(error) = made.await {
                let failure = UpdateError::Apply(update::ApplyError::Disk {
                    path: downloads,
                    error,
                });
                let _ = this.update(cx, |this, cx| {
                    if this.updates.generation == generation {
                        this.update_downloaded(Err(failure), part, cx);
                    }
                });
                return;
            }
            let (tx, mut progress) = futures::channel::mpsc::unbounded();
            let download = update::download(
                &net,
                &Feed::current(),
                &m,
                part.clone(),
                move |p| {
                    let _ = tx.unbounded_send(p);
                },
                &cancel,
            );
            // The state holds the other handle; Cancel there stops the download.
            drop(cancel);
            let shown = this.clone();
            cx.spawn(async move |cx| {
                while let Some(p) = progress.next().await {
                    let updated = shown.update(cx, |this, cx| {
                        if let UpdateState::Downloading { progress, .. } = &mut this.updates.state {
                            *progress = p;
                            cx.notify();
                        }
                    });
                    if updated.is_err() {
                        break;
                    }
                }
            })
            .detach();
            let result = download.await;
            drop(net);
            let _ = this.update(cx, |this, cx| {
                if this.updates.generation == generation {
                    this.update_downloaded(result, part, cx);
                }
            });
        })
        .detach();
    }

    fn update_downloaded(
        &mut self,
        result: Result<(), UpdateError>,
        part: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let m = match std::mem::take(&mut self.updates.state) {
            UpdateState::Downloading { manifest, .. } => manifest,
            other => {
                self.updates.state = other;
                return;
            }
        };
        match result {
            Ok(()) => {}
            Err(UpdateError::Download(DownloadError::Cancelled)) => {
                self.updates.state = UpdateState::Available(m);
                cx.notify();
                return;
            }
            Err(e) => {
                self.updates.state = failed(&e);
                cx.notify();
                return;
            }
        }
        let Some(dir) = self.updates.dir.clone() else {
            return;
        };
        self.updates.state = UpdateState::Installing(m.clone());
        let generation = self.updates.generation;
        let install = cx.background_executor().spawn(async move {
            let result = update::apply::install(&part, &dir, Some(&m));
            let _ = std::fs::remove_file(&part);
            if result.is_ok() {
                update::registered(&dir, &m.version);
            }
            (result, m)
        });
        cx.spawn(async move |this, cx| {
            let (result, m) = install.await;
            let _ = this.update(cx, |this, cx| {
                if this.updates.generation == generation {
                    this.updates.state = match result {
                        Ok(_) => UpdateState::Ready(m),
                        Err(e) => failed(&UpdateError::Apply(e)),
                    };
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn update_downloading(&self) -> bool {
        matches!(self.updates.state, UpdateState::Downloading { .. })
    }

    fn cancel_update(&mut self) {
        if let UpdateState::Downloading { cancel, .. } = &self.updates.state {
            cancel.cancel();
        }
    }

    /// Starts the new version, which waits for this one to close, and closes this one.
    fn restart_updated(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = &self.updates.dir else {
            return;
        };
        // The environment is kept: LITEBRISK_LLM_DATA must point the new copy at the same folder.
        let started = std::process::Command::new(dir.join(update::PRODUCT.exe))
            .arg("--after-update")
            .arg(std::process::id().to_string())
            .current_dir(dir)
            .spawn();
        match started {
            Ok(_) => cx.quit(),
            Err(e) => {
                self.updates.state = UpdateState::Failed {
                    message: tr!(
                        "The new version is installed but could not be started ({e}). Close \
                         Litebrisk LLM and start it again.",
                        e
                    )
                    .into(),
                    unverified: false,
                };
                cx.notify();
            }
        }
    }

    /// The part of the status bar about an update, while there is one to act on.
    pub(crate) fn update_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = &self.theme;
        if self.updates.hidden {
            return None;
        }
        let text: SharedString = match &self.updates.state {
            UpdateState::Available(m) => {
                tr!("Litebrisk LLM {version} is available", version = m.version).into()
            }
            UpdateState::Downloading { progress, .. } => tr!(
                "Downloading the update: {percent}%",
                percent = progress
                    .done
                    .saturating_mul(100)
                    .checked_div(progress.total)
                    .unwrap_or(0)
            )
            .into(),
            UpdateState::Installing(_) => tr("Installing the update").into(),
            UpdateState::Ready(m) => {
                tr!("Litebrisk LLM {version} is installed", version = m.version).into()
            }
            _ => return None,
        };
        let ready = matches!(self.updates.state, UpdateState::Ready(_));
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(div().pr(px(4.)).child(text))
                .child(text_button(
                    "update-details",
                    None,
                    if ready {
                        tr("Restart now")
                    } else {
                        tr("Details")
                    },
                    t,
                    cx.listener(move |this, _, _, cx| {
                        if ready {
                            this.restart_updated(cx);
                        } else {
                            this.open_settings(SettingsSection::General, cx);
                        }
                    }),
                ))
                .when(
                    matches!(self.updates.state, UpdateState::Available(_)),
                    |d| {
                        d.child(text_button(
                            "update-later",
                            None,
                            tr("Later"),
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.updates.hidden = true;
                                cx.notify();
                            }),
                        ))
                    },
                )
                .into_any_element(),
        )
    }

    pub(crate) fn updates_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        let offline = self.settings.work_offline;
        let busy = matches!(
            self.updates.state,
            UpdateState::Checking
                | UpdateState::Downloading { .. }
                | UpdateState::Installing(_)
                | UpdateState::Ready(_)
        );
        let releases = |id: &'static str, kind| {
            button(
                id,
                tr("Open the release page"),
                kind,
                t,
                |_, _, cx: &mut App| cx.open_url(update::RELEASES_PAGE),
            )
        };
        let state: Option<AnyElement> =
            match &self.updates.state {
                UpdateState::Idle => None,
                UpdateState::Checking => {
                    Some(div().child(tr("Checking for updates…")).into_any_element())
                }
                UpdateState::UpToDate => Some(
                    div()
                        .text_color(t.ok)
                        .child(tr("You have the latest version."))
                        .into_any_element(),
                ),
                UpdateState::Available(m) => Some(self.available(m, cx)),
                UpdateState::Downloading {
                    manifest, progress, ..
                } => {
                    let share = if progress.total == 0 {
                        0.
                    } else {
                        (progress.done as f32 / progress.total as f32).clamp(0., 1.)
                    };
                    Some(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(tr!(
                                "Downloading Litebrisk LLM {version}: {done} of {total}",
                                version = manifest.version,
                                done = format::bytes(progress.done),
                                total = format::bytes(manifest.zip_size)
                            ))
                            .child(
                                div()
                                    .h(px(6.))
                                    .w_full()
                                    .rounded(px(3.))
                                    .overflow_hidden()
                                    .bg(t.divider)
                                    .child(div().h_full().w(relative(share)).bg(t.fill)),
                            )
                            .child(div().flex().child(button(
                                "update-cancel",
                                tr("Cancel"),
                                ButtonKind::Secondary,
                                t,
                                cx.listener(|this, _, _, _| this.cancel_update()),
                            )))
                            .into_any_element(),
                    )
                }
                UpdateState::Installing(m) => Some(
                    div()
                        .child(tr!(
                            "Checking and installing Litebrisk LLM {version}…",
                            version = m.version
                        ))
                        .into_any_element(),
                ),
                UpdateState::Ready(m) => Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(tr!(
                            "Litebrisk LLM {version} is installed. Restart to use it; chats and \
                             models stay as they are.",
                            version = m.version
                        ))
                        .child(div().flex().child(button(
                            "update-restart",
                            tr("Restart now"),
                            ButtonKind::Primary,
                            t,
                            cx.listener(|this, _, _, cx| this.restart_updated(cx)),
                        )))
                        .into_any_element(),
                ),
                UpdateState::Failed {
                    message,
                    unverified,
                } => Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .px(px(12.))
                                .py(px(8.))
                                .rounded(px(6.))
                                .bg(t.error_bg)
                                .text_color(t.error)
                                .child(message.clone()),
                        )
                        .when(*unverified, |d| {
                            d.child(secondary(
                            t,
                            tr("Nothing was changed. Download the release from GitHub and check \
                                it against SHA256SUMS."),
                        ))
                        .child(
                            div()
                                .flex()
                                .child(releases("update-releases-failed", ButtonKind::Secondary)),
                        )
                        })
                        .into_any_element(),
                ),
            };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(title(tr("Updates")))
            .child(div().pt(px(8.)).child(SharedString::from(tr!(
                "This is Litebrisk LLM {version}.",
                version = update::CURRENT
            ))))
            .child(div().pt(px(8.)).flex().child(checkbox(
                "check-updates",
                tr("Check for updates"),
                self.settings.check_updates,
                t,
                cx.listener(|this, _, _, cx| {
                    let on = !this.settings.check_updates;
                    this.set_check_updates(on, cx);
                }),
            )))
            .child(secondary(
                t,
                tr(
                    "Once a day at most, when Litebrisk LLM starts, it asks github.com for the \
                     latest version. Nothing is downloaded or installed until you click Update.",
                ),
            ))
            .child(
                div()
                    .pt(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(if offline || busy {
                        unavailable(
                            "check-now",
                            tr("Check now"),
                            if offline {
                                tr("Work offline is on")
                            } else {
                                tr("An update is already being checked or downloaded")
                            },
                            t,
                        )
                    } else {
                        button(
                            "check-now",
                            tr("Check now"),
                            ButtonKind::Secondary,
                            t,
                            cx.listener(|this, _, _, cx| this.check_for_update(true, cx)),
                        )
                    })
                    .when(offline, |d| {
                        d.child(secondary(t, tr("Work offline is on (Settings > Network).")))
                    }),
            )
            .children(state.map(|s| div().pt(px(8.)).child(s)))
            .into_any_element()
    }

    fn available(&self, m: &Manifest, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        let notes = note_lines(&m.notes);
        let can_update = self.updates.dir.is_some();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(16.))
            .rounded(px(8.))
            .border_1()
            .border_color(t.divider)
            .bg(t.panel)
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(tr!(
                "Litebrisk LLM {version} is available",
                version = m.version
            )))
            .child(secondary(
                t,
                tr!(
                    "Download: {size}. Your models, chats and settings stay as they are.",
                    size = format::bytes(m.zip_size)
                ),
            ))
            .when(!can_update, |d| {
                d.child(secondary(
                    t,
                    tr(
                        "This copy was not installed by the setup, so it cannot update itself. \
                         Download the new version from the release page.",
                    ),
                ))
            })
            .child(
                div()
                    .pt(px(8.))
                    .flex()
                    .gap(px(8.))
                    .when(can_update, |d| {
                        d.child(button(
                            "update-now",
                            tr("Update"),
                            ButtonKind::Primary,
                            t,
                            cx.listener(|this, _, _, cx| this.download_update(cx)),
                        ))
                    })
                    .when(!can_update, |d| {
                        d.child(button(
                            "update-releases",
                            tr("Open the release page"),
                            ButtonKind::Primary,
                            t,
                            |_, _, cx: &mut App| cx.open_url(update::RELEASES_PAGE),
                        ))
                    })
                    .child(button(
                        "update-skip",
                        tr("Skip this version"),
                        ButtonKind::Secondary,
                        t,
                        cx.listener(|this, _, _, cx| this.skip_update(cx)),
                    )),
            )
            .when(!notes.is_empty(), |d| {
                d.child(
                    div()
                        .pt(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .text_size(px(13.))
                        .children(notes.into_iter().map(|(heading, line)| {
                            div()
                                .when(heading, |d| {
                                    d.pt(px(4.)).font_weight(gpui::FontWeight::SEMIBOLD)
                                })
                                .child(SharedString::from(line))
                        })),
                )
            })
            .into_any_element()
    }
}

/// The release notes a paragraph at a time, and which of them are headings. The changelog they
/// come from is wrapped by hand.
fn note_lines(notes: &str) -> Vec<(bool, String)> {
    let mut lines: Vec<(bool, String)> = Vec::new();
    let mut open = false;
    for line in notes.lines().map(str::trim) {
        if line.is_empty() {
            open = false;
        } else if line.starts_with('#') {
            lines.push((true, line.trim_start_matches('#').trim().to_owned()));
            open = false;
        } else if let Some((_, last)) = lines.last_mut().filter(|_| open && !line.starts_with("- "))
        {
            last.push(' ');
            last.push_str(line);
        } else {
            lines.push((false, line.to_owned()));
            open = true;
        }
    }
    lines.truncate(40);
    lines
}

fn failed(e: &UpdateError) -> UpdateState {
    let message = match e {
        UpdateError::Fetch(FetchError::Offline) | UpdateError::Download(DownloadError::Offline) => {
            tr("Work offline is on, so updates cannot be checked.").to_owned()
        }
        UpdateError::Apply(update::ApplyError::Busy) => {
            tr("Another copy of Litebrisk LLM is installing an update. Try again when it is done.")
                .to_owned()
        }
        e if e.unverified() => tr!(
            "The update could not be verified ({error}), so it was not installed.",
            error = e.to_string().trim_end_matches('.')
        ),
        UpdateError::Fetch(e) => tr!(
            "Could not check for updates: {error}. Try again later.",
            error = e.to_string().trim_end_matches('.')
        ),
        e => tr!(
            "The update failed: {error}. Nothing was changed; try again later.",
            error = e.to_string().trim_end_matches('.')
        ),
    };
    UpdateState::Failed {
        message: message.into(),
        unverified: e.unverified(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_wrapped_by_hand_read_as_paragraphs() {
        let notes =
            "### Added\n\n- One change,\n  told in two lines.\n- Another.\n\n### Fixed\n- A bug.";
        assert_eq!(
            note_lines(notes),
            [
                (true, "Added".to_owned()),
                (false, "- One change, told in two lines.".to_owned()),
                (false, "- Another.".to_owned()),
                (true, "Fixed".to_owned()),
                (false, "- A bug.".to_owned()),
            ]
        );
    }
}
