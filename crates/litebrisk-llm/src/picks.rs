//! The models the app offers, what each costs this computer, and downloading a model file,
//! one of these or one found in Discover (docs/adr/0008-model-downloads.md).

use std::path::PathBuf;

use domain::fit::{Memory, Verdict};
use futures::StreamExt;
use gpui::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px, relative,
};
use net::{Cancel, DownloadError, Progress};
use runtime::{ModelDownloadError, PICKS, Pick, Source};
use store::{Added, Ownership};

use crate::format;
use crate::icons::icon;
use crate::model_settings::context_choice;
use crate::models_page::fit_summary;
use crate::runtime_page::RuntimeState;
use crate::shell::Shell;
use crate::text::{count, tr};
use crate::theme::Theme;
use crate::widgets::{ButtonKind, button, text_button, tooltip, unavailable};

/// One download at a time: a second would only split the same connection.
#[derive(Default)]
pub(crate) struct Fetch {
    active: Option<Active>,
    /// The download that last failed, and why, until the next attempt.
    failed: Option<(Wanted, SharedString)>,
}

/// A model file to download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Wanted {
    Pick(usize),
    /// A model found in Discover; `name` is what the status bar calls it.
    Found {
        /// The file llama.cpp is given: the only one, or the first part.
        first: Box<Source>,
        /// The other parts of a model split into several files (ADR 0025).
        rest: Vec<Source>,
        name: String,
        /// The file for reading images, when the repository has one (ADR 0014).
        projector: Option<Box<Source>>,
    },
}

impl Wanted {
    /// The file the list knows the model by.
    fn first(&self) -> Option<Source> {
        match self {
            Wanted::Pick(ix) => PICKS.get(*ix).map(Pick::source),
            Wanted::Found { first, .. } => Some((**first).clone()),
        }
    }

    /// The model's files in the order they are downloaded. The first part comes last, so
    /// once it is in `models\` the model is whole.
    fn model(&self) -> Vec<Source> {
        let mut files = match self {
            Wanted::Pick(_) => Vec::new(),
            Wanted::Found { rest, .. } => rest.clone(),
        };
        files.extend(self.first());
        files
    }

    fn projector(&self) -> Option<Source> {
        match self {
            Wanted::Pick(_) => None,
            Wanted::Found { projector, .. } => projector.as_deref().cloned(),
        }
    }

    /// Everything to download, the projector first.
    fn files(&self) -> Vec<Source> {
        self.projector().into_iter().chain(self.model()).collect()
    }

    fn name(&self) -> &str {
        match self {
            Wanted::Pick(ix) => PICKS.get(*ix).map_or(tr("the model"), |p| p.name),
            Wanted::Found { name, .. } => name,
        }
    }
}

struct Active {
    wanted: Wanted,
    progress: Progress,
    cancel: Cancel,
    /// The file is in place and being added to the list.
    adding: bool,
}

impl Shell {
    /// The listed model downloaded from `source`, if any and its file is still in place.
    pub(crate) fn source_listed(&self, source: &Source) -> Option<i64> {
        // The stored path is canonical, so the data folder part of it may be spelled
        // differently, and Windows ignores case.
        let tail = format!(
            r"models\{}\{}\{}",
            source.author,
            source.repo,
            source.path.replace('/', r"\")
        )
        .to_lowercase();
        self.usable_models()
            .find(|m| m.new.path.to_lowercase().ends_with(&tail))
            .map(|m| m.id)
    }

    pub(crate) fn downloading(&self) -> bool {
        self.fetch.active.is_some()
    }

    pub(crate) fn start_download(&mut self, wanted: Wanted, cx: &mut Context<Self>) {
        let files = wanted.files();
        if files.is_empty() || self.fetch.active.is_some() {
            return;
        }
        // A chat needs the runtime too; it is small next to a model, so it comes along.
        if matches!(self.runtime, RuntimeState::Missing { .. }) {
            self.install_runtime(cx);
        }
        let cancel = Cancel::new();
        let (report, mut reports) = futures::channel::mpsc::unbounded();
        let total = files.iter().map(|f| f.size).sum();
        let downloaded = files.iter().map(|f| self.layout.model_downloaded(f)).sum();
        let download = cx.background_executor().spawn(runtime::download_model(
            &self.net,
            &self.layout,
            files,
            move |p: Progress| {
                let _ = report.unbounded_send(p);
            },
            &cancel,
        ));
        self.fetch.failed = None;
        self.fetch.active = Some(Active {
            wanted: wanted.clone(),
            progress: Progress {
                done: downloaded,
                total,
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
            let _ = this.update(cx, |this, cx| this.downloaded(wanted, result, cx));
        })
        .detach();
    }

    fn downloaded(
        &mut self,
        wanted: Wanted,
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
                    let message = match &error {
                        ModelDownloadError::Download(e) if e.is_refused() => {
                            if self.net.has_token() {
                                tr(
                                    "Hugging Face refused the download. Accept the model's terms \
                                     on its page on huggingface.co while signed in, then try \
                                     again.",
                                )
                                .to_owned()
                            } else {
                                tr("Hugging Face refused the download: this model needs an \
                                    account. Add a token in Settings > Network.")
                                .to_owned()
                            }
                        }
                        _ => format!("{}.", format::sentence(&error.to_string())),
                    };
                    self.fetch.failed = Some((wanted, message.into()));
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
                let projector = store::find_projector(&path);
                (new, projector)
            })
        });
        cx.spawn(async move |this, cx| {
            let (added, projector) = match read.await {
                Ok((new, projector)) => (
                    db.add_model(new).await.map_err(|e| e.to_string()),
                    projector,
                ),
                Err(e) => (Err(e.to_string()), None),
            };
            let _ = this.update(cx, |this, cx| {
                this.fetch.active = None;
                match added {
                    Ok(Added::New(model)) => {
                        let id = model.id;
                        this.add_row(model, projector, cx);
                        this.use_model_for_new_chat(id, cx);
                    }
                    Ok(Added::AlreadyListed(model)) => {
                        let id = model.id;
                        this.refresh_row(model, projector, cx);
                        this.use_model_for_new_chat(id, cx);
                    }
                    Err(error) => {
                        this.fetch.failed = Some((
                            wanted,
                            tr!(
                                "The model was downloaded but could not be added to the list: \
                                 {error}.",
                                error = format::sentence(&error)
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
        let percent = self.download_percent()?;
        Some(
            tr!(
                "Downloading {name}: {percent}%",
                name = active.wanted.name(),
                percent
            )
            .into(),
        )
    }

    pub(crate) fn download_percent(&self) -> Option<u8> {
        let p = self.fetch.active.as_ref()?.progress;
        let percent = p.done.saturating_mul(100).checked_div(p.total);
        Some(percent.unwrap_or(0).min(100) as u8)
    }

    /// Stops the download; what arrived stays, to resume or to delete.
    fn pause_download(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = &self.fetch.active {
            active.cancel.cancel();
            cx.notify();
        }
    }

    /// Deletes what an unfinished download left.
    fn discard(&mut self, wanted: Wanted, cx: &mut Context<Self>) {
        if self
            .fetch
            .active
            .as_ref()
            .is_some_and(|a| a.wanted == wanted)
        {
            return;
        }
        let layout = self.layout.clone();
        let (projector, files) = (wanted.projector(), wanted.model());
        let removed = cx.background_executor().spawn(async move {
            // A whole projector stays: another model in the folder may use it.
            if let Some(projector) = &projector {
                layout.discard_partial(projector)?;
            }
            files.iter().try_for_each(|f| layout.discard_download(f))
        });
        cx.spawn(async move |this, cx| {
            let result = removed.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    this.fetch.failed = Some((
                        wanted,
                        tr!("The partial download could not be deleted: {error}.", error).into(),
                    ));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The pick to suggest first: the largest that runs well and leaves most of the memory
    /// for models free, so it answers quickly and the computer stays usable.
    pub(crate) fn recommended(&self, memory: Option<Memory>) -> Option<usize> {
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
            Some(m) => tr!(
                "Models may use {limit} of this computer's {total} of memory; {free} is free \
                 now. Change it in Settings > Models.",
                limit = format::bytes(m.limit),
                total = format::bytes(m.total),
                free = format::bytes(m.available)
            )
            .into(),
            None => tr("This computer's memory could not be read.").into(),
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
                    .child(tr("Pick a model to start")),
            )
            .children(self.lost_note(cx))
            .child(div().text_color(t.text_muted).child(tr(
                "Models run on this computer, offline. Nothing you type leaves it. You can add \
                 or remove models later.",
            )))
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
                        .child(count!(
                            too_large,
                            "One larger model needs more memory than this computer can give it.",
                            "{n} larger models need more memory than this computer can give them."
                        )),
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
                        tr("Add a model file"),
                        ButtonKind::Secondary,
                        &t,
                        cx.listener(|this, _, _, cx| this.pick_models(cx)),
                    ))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.text_muted)
                            .child(tr("Already have a model file? It stays where it is.")),
                    ),
            )
            .into_any_element()
    }

    /// Why there is nothing to chat with although models are listed.
    fn lost_note(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let t = self.theme;
        let lost = self.lost_models().next()?;
        Some(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.))
                .child(div().w_full().text_color(t.warning).child(tr!(
                    "The file of {model} was moved, deleted or replaced, so it cannot answer.",
                    model = lost.display_name()
                )))
                .child(button(
                    "picks-lost",
                    tr("Open My models"),
                    ButtonKind::Secondary,
                    &t,
                    cx.listener(|this, _, _, cx| this.show_models(cx)),
                )),
        )
    }

    pub(crate) fn pick_card(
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
            fit_summary(("pick-fit", ix as u64), &estimate, m, &assessment, None, t)
        });
        let action =
            self.download_action(&Wanted::Pick(ix), ix as u64, recommended == Some(ix), t, cx);
        let failed = self.download_failure(&Wanted::Pick(ix), ix as u64, cx);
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
                                    .flex_wrap()
                                    .items_center()
                                    .gap_x(px(8.))
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child(pick.name))
                                    .when(recommended == Some(ix), |d| {
                                        d.child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(t.ok)
                                                .child(tr("Recommended for this computer")),
                                        )
                                    })
                                    .child(
                                        div().text_size(px(12.)).text_color(t.text_muted).child(
                                            tr!("{license} license", license = pick.license),
                                        ),
                                    ),
                            )
                            .child(div().text_color(t.text_muted).child(tr(pick.about))),
                    )
                    .child(action),
            )
            .children(fit)
            .children(failed)
            .into_any_element()
    }

    /// Why the last download of `wanted` failed, until the next attempt.
    pub(crate) fn download_failure(
        &self,
        wanted: &Wanted,
        key: u64,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let (_, message) = self.fetch.failed.as_ref().filter(|(w, _)| w == wanted)?;
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .text_size(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(self.theme.error)
                        .child(message.clone()),
                )
                .children(self.settings_link(("download-settings", key), message, cx)),
        )
    }

    /// What a model file offers: its download in progress with Pause, Start a
    /// chat once it is listed, or Download. `key` tells the buttons of one file from
    /// another's.
    pub(crate) fn download_action(
        &self,
        wanted: &Wanted,
        key: u64,
        primary: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(first) = wanted.first() else {
            return div().into_any_element();
        };
        let active = self.fetch.active.as_ref().filter(|a| a.wanted == *wanted);
        if let Some(active) = active {
            let p = active.progress;
            let share = if p.total == 0 {
                0.
            } else {
                p.done as f32 / p.total as f32
            };
            let line: SharedString = if active.adding {
                tr("Checking the file\u{2026}").into()
            } else {
                tr!(
                    "{done} of {total}",
                    done = format::bytes(p.done),
                    total = format::bytes(p.total)
                )
                .into()
            };
            return div()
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
                            d.child(
                                text_button(
                                    ("download-pause", key),
                                    None,
                                    tr("Pause"),
                                    t,
                                    cx.listener(|this, _, _, cx| this.pause_download(cx)),
                                )
                                .tooltip(tooltip(
                                    tr("Keeps what arrived. It can be resumed or deleted after."),
                                    *t,
                                )),
                            )
                        }),
                )
                .into_any_element();
        }
        if let Some(id) = self.source_listed(&first) {
            return button(
                ("download-use", key),
                tr("Start a chat"),
                ButtonKind::Primary,
                t,
                cx.listener(move |this, _, _, cx| this.use_model_for_new_chat(id, cx)),
            )
            .into_any_element();
        }
        let here = |f: &Source| self.layout.model_downloaded(f);
        // A whole projector may be another model's; alone it is no download to resume.
        let partial_projector = wanted
            .projector()
            .filter(|p| !self.layout.model_here(p))
            .map_or(0, |p| here(&p));
        let have = partial_projector + wanted.model().iter().map(here).sum::<u64>();
        let resumes = have > 0;
        let size = wanted.files().iter().map(|f| f.size).sum();
        let label = if resumes {
            tr!("Resume download ({size})", size = format::bytes(size))
        } else {
            tr!("Download {size}", size = format::bytes(size))
        };
        let start = wanted.clone();
        let download = if self.fetch.active.is_some() {
            unavailable(
                ("download-start", key),
                label,
                tr("Another model is downloading. One at a time."),
                t,
            )
        } else {
            button(
                ("download-start", key),
                label,
                if primary {
                    ButtonKind::Primary
                } else {
                    ButtonKind::Secondary
                },
                t,
                cx.listener(move |this, _, _, cx| this.start_download(start.clone(), cx)),
            )
        };
        let discard = wanted.clone();
        div()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(4.))
            .child(download)
            .when(resumes, |d| {
                d.child(text_button(
                    ("download-discard", key),
                    Some("trash-2"),
                    tr!("Delete the {size} downloaded", size = format::bytes(have)),
                    t,
                    cx.listener(move |this, _, _, cx| this.discard(discard.clone(), cx)),
                ))
            })
            .into_any_element()
    }
}
