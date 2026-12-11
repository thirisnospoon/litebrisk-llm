//! The three models offered to someone who has none yet: what each costs this computer, and
//! downloading one (docs/adr/0008-model-downloads.md).

use std::path::PathBuf;

use domain::fit::{Memory, Verdict};
use futures::StreamExt;
use gpui::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, SharedString, Styled, div,
    prelude::FluentBuilder, px, relative,
};
use net::{Cancel, DownloadError, Progress};
use runtime::{ModelDownloadError, PICKS, Pick};
use store::{Added, Ownership};

use crate::format;
use crate::icons::icon;
use crate::model_settings::context_choice;
use crate::models_page::fit_summary;
use crate::runtime_page::RuntimeState;
use crate::shell::Shell;
use crate::theme::Theme;
use crate::widgets::{ButtonKind, button, text_button};

/// One download at a time: a second would only split the same connection.
#[derive(Default)]
pub(crate) struct Fetch {
    active: Option<Active>,
    /// The pick whose download last failed, and why, until the next attempt.
    failed: Option<(usize, SharedString)>,
}

struct Active {
    pick: usize,
    progress: Progress,
    cancel: Cancel,
    /// The file is in place and being added to the list.
    adding: bool,
}

impl Shell {
    fn pick_path_tail(pick: &Pick) -> String {
        format!(r"models\{}\{}\{}", pick.author, pick.repo, pick.file)
    }

    fn pick_listed(&self, pick: &Pick) -> Option<i64> {
        self.model_ending_with(&Self::pick_path_tail(pick))
            .map(|m| m.id)
    }

    pub(crate) fn downloading(&self) -> bool {
        self.fetch.active.is_some()
    }

    fn download_pick(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(pick) = PICKS.get(ix) else { return };
        if self.fetch.active.is_some() {
            return;
        }
        // A chat needs the runtime too; it is small next to a model, so it comes along.
        if matches!(self.runtime, RuntimeState::Missing { .. }) {
            self.install_runtime(cx);
        }
        let cancel = Cancel::new();
        let (report, mut reports) = futures::channel::mpsc::unbounded();
        let download = cx.background_executor().spawn(runtime::download_model(
            &self.net,
            &self.layout,
            pick,
            move |p| {
                let _ = report.unbounded_send(p);
            },
            &cancel,
        ));
        self.fetch.failed = None;
        self.fetch.active = Some(Active {
            pick: ix,
            progress: Progress {
                done: self.layout.model_downloaded(pick),
                total: pick.size,
            },
            cancel,
            adding: false,
        });
        cx.notify();

        // Progress arrives at most ten times a second; the stream ends with the download.
        cx.spawn(async move |this, cx| {
            while let Some(progress) = reports.next().await {
                let updated = this.update(cx, |this, cx| {
                    if let Some(active) = &mut this.fetch.active {
                        active.progress = progress;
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
            let result = download.await;
            let _ = this.update(cx, |this, cx| this.pick_downloaded(ix, result, cx));
        })
        .detach();
    }

    fn pick_downloaded(
        &mut self,
        ix: usize,
        result: Result<PathBuf, ModelDownloadError>,
        cx: &mut Context<Self>,
    ) {
        let path = match result {
            Ok(path) => path,
            Err(error) => {
                self.fetch.active = None;
                if !matches!(
                    error,
                    ModelDownloadError::Download(DownloadError::Cancelled)
                ) {
                    let message = format!("{}.", format::sentence(&error.to_string()));
                    self.fetch.failed = Some((ix, message.into()));
                }
                cx.notify();
                return;
            }
        };
        if let Some(active) = &mut self.fetch.active {
            active.adding = true;
        }
        let db = self.db.clone();
        let read = cx.background_executor().spawn(async move {
            store::inspect(&path).map(|mut new| {
                new.ownership = Ownership::Managed;
                new
            })
        });
        cx.spawn(async move |this, cx| {
            let added = match read.await {
                Ok(new) => db.add_model(new).await.map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            let _ = this.update(cx, |this, cx| {
                this.fetch.active = None;
                match added {
                    Ok(Added::New(model)) => {
                        let id = model.id;
                        this.add_row(model, cx);
                        this.use_model_for_new_chat(id, cx);
                    }
                    Ok(Added::AlreadyListed(model)) => this.use_model_for_new_chat(model.id, cx),
                    Err(error) => {
                        this.fetch.failed = Some((
                            ix,
                            format!(
                                "The model was downloaded but could not be added to the list: {}.",
                                format::sentence(&error)
                            )
                            .into(),
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The download in progress, for the status bar.
    pub(crate) fn download_status(&self) -> Option<SharedString> {
        let active = self.fetch.active.as_ref()?;
        let pick = PICKS.get(active.pick)?;
        let p = active.progress;
        let percent = (p.done.saturating_mul(100))
            .checked_div(p.total)
            .unwrap_or(0);
        Some(format!("Downloading {}: {percent}%", pick.name).into())
    }

    fn cancel_pick(&mut self) {
        if let Some(active) = &self.fetch.active {
            active.cancel.cancel();
        }
    }

    /// The pick to suggest first: the largest that runs well and leaves most of the memory
    /// for models free, so it answers quickly and the computer stays usable.
    fn recommended(&self, memory: Option<Memory>) -> Option<usize> {
        let memory = memory?;
        let choice = context_choice(&self.settings);
        PICKS
            .iter()
            .enumerate()
            .filter(|(_, pick)| {
                pick.size <= memory.limit / 5 * 2
                    && pick.assess(memory, choice).1.verdict == Verdict::RunsWell
            })
            .max_by_key(|(_, pick)| pick.size)
            .map(|(ix, _)| ix)
    }

    /// One card per model that fits, with what each needs and a button to get it.
    pub(crate) fn picks_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let memory = self.model_memory();
        let machine: SharedString = match memory {
            Some(m) => format!(
                "Models may use {} of this computer's {} of memory; {} is free now. Change it in Settings > Models.",
                format::bytes(m.limit),
                format::bytes(m.total),
                format::bytes(m.available)
            )
            .into(),
            None => "This computer's memory could not be read.".into(),
        };
        let choice = context_choice(&self.settings);
        let fits = |pick: &Pick| {
            memory.is_none_or(|m| pick.assess(m, choice).1.verdict != Verdict::WillNotFit)
        };
        let too_large = PICKS.iter().filter(|pick| !fits(pick)).count();
        let recommended = self.recommended(memory);
        div()
            .w_full()
            .max_w(px(680.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Pick a model to start"),
            )
            .child(div().text_color(t.text_muted).child(
                "Models run on this computer, offline. Nothing you type leaves it. \
                         You can add or remove models later.",
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(t.text_muted)
                    .child(icon("lightbulb", 14., t.text_muted))
                    .child(div().flex_1().min_w_0().child(machine)),
            )
            .children(
                PICKS
                    .iter()
                    .enumerate()
                    .filter(|(_, pick)| fits(pick))
                    .map(|(ix, pick)| self.pick_card(ix, pick, memory, recommended, &t, cx)),
            )
            .when(too_large > 0, |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.text_muted)
                        .child(if too_large == 1 {
                            "One larger model needs more memory than this computer can give it."
                                .to_owned()
                        } else {
                            format!(
                                "{too_large} larger models need more memory than this computer can give them."
                            )
                        }),
                )
            })
            .child(
                div()
                    .pt(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(button(
                        "picks-import",
                        "Import a GGUF file",
                        ButtonKind::Secondary,
                        &t,
                        cx.listener(|this, _, _, cx| this.pick_models(cx)),
                    ))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.text_muted)
                            .child("Already have a model file? It stays where it is."),
                    ),
            )
            .into_any_element()
    }

    /// The picks not downloaded yet, for the bottom of My models.
    pub(crate) fn more_models(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let memory = self.model_memory();
        let recommended = self.recommended(memory);
        let cards: Vec<AnyElement> = PICKS
            .iter()
            .enumerate()
            .filter(|(_, pick)| self.pick_listed(pick).is_none())
            .map(|(ix, pick)| self.pick_card(ix, pick, memory, recommended, &t, cx))
            .collect();
        if cards.is_empty() {
            return None;
        }
        Some(
            div()
                .pt(px(8.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Download a model"),
                )
                .children(cards)
                .into_any_element(),
        )
    }

    fn pick_card(
        &self,
        ix: usize,
        pick: &'static Pick,
        memory: Option<Memory>,
        recommended: Option<usize>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let choice = context_choice(&self.settings);
        let fit = memory.map(|m| {
            let (estimate, assessment) = pick.assess(m, choice);
            fit_summary(&estimate, m, &assessment, t)
        });
        let active = self.fetch.active.as_ref().filter(|a| a.pick == ix);
        let busy_elsewhere = self.fetch.active.is_some() && active.is_none();
        let listed = self.pick_listed(pick);
        let action: AnyElement = if let Some(active) = active {
            let p = active.progress;
            let share = if p.total == 0 {
                0.
            } else {
                p.done as f32 / p.total as f32
            };
            let line: SharedString = if active.adding {
                "Checking the file\u{2026}".into()
            } else {
                format!("{} of {}", format::bytes(p.done), format::bytes(p.total)).into()
            };
            div()
                .w(px(200.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .h(px(6.))
                        .rounded(px(3.))
                        .overflow_hidden()
                        .bg(t.press)
                        .child(div().h_full().w(relative(share)).bg(t.fill)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(t.text_muted)
                                .child(line),
                        )
                        .when(!active.adding, |d| {
                            d.child(text_button(
                                ("pick-cancel", ix),
                                None,
                                "Cancel",
                                t,
                                cx.listener(|this, _, _, _| this.cancel_pick()),
                            ))
                        }),
                )
                .into_any_element()
        } else if let Some(id) = listed {
            button(
                ("pick-use", ix),
                "Start a chat",
                ButtonKind::Primary,
                t,
                cx.listener(move |this, _, _, cx| this.use_model_for_new_chat(id, cx)),
            )
            .into_any_element()
        } else {
            let resumes = self.layout.model_downloaded(pick) > 0;
            let label = if resumes {
                format!("Resume download ({})", format::bytes(pick.size))
            } else {
                format!("Download {}", format::bytes(pick.size))
            };
            button(
                ("pick-download", ix),
                label,
                if recommended == Some(ix) {
                    ButtonKind::Primary
                } else {
                    ButtonKind::Secondary
                },
                t,
                cx.listener(move |this, _, _, cx| this.download_pick(ix, cx)),
            )
            .when(busy_elsewhere, |b| b.opacity(0.5))
            .into_any_element()
        };
        let failed = self
            .fetch
            .failed
            .as_ref()
            .filter(|(i, _)| *i == ix)
            .map(|(_, message)| {
                div()
                    .text_size(px(12.))
                    .text_color(t.error)
                    .child(message.clone())
            });
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(16.))
            .rounded(px(8.))
            .border_1()
            .border_color(t.divider)
            .bg(t.bg)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child(pick.name))
                                    .when(recommended == Some(ix), |d| {
                                        d.child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(t.ok)
                                                .child("Recommended for this computer"),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(t.text_muted)
                                            .child(format!("{} license", pick.license)),
                                    ),
                            )
                            .child(div().text_color(t.text_muted).child(pick.about)),
                    )
                    .child(action),
            )
            .children(fit)
            .children(failed)
            .into_any_element()
    }
}
