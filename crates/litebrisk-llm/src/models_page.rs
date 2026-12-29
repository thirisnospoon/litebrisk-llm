//! My models: the model files on this computer, and importing more.

mod fit;
mod speed;
mod tune;

pub(crate) use fit::{FALLBACK_CONTEXT, fit_summary};

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use std::time::Duration;

use domain::helper::{Candidate, pick_helper};
use gpui::{
    AnyElement, AppContext, Context, Entity, ExternalPaths, FontWeight, InteractiveElement,
    IntoElement, ParentElement, PathPromptOptions, SharedString, Styled, Subscription, Window, div,
    prelude::FluentBuilder, px,
};
use store::{Added, Db, MAX_LABEL, Model, Ownership, Projector};

use self::fit::Fit;
use crate::format;
use crate::icons::icon;
use crate::scrollbar::scroll_area;
use crate::shell::{Shell, secondary};
use crate::text::{count, tr};
use crate::text_area::{Submitted, TextArea};
use crate::widgets::{ButtonKind, button, icon_button, text_button};

/// What the list knows about a model's file right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileState {
    Present,
    Missing,
    /// The size differs from when it was added: replaced or still being written.
    Changed,
}

#[derive(Debug, Clone)]
struct Row {
    model: Model,
    file: FileState,
    fit: Fit,
    /// The file next to the model that lets it read images (ADR 0014).
    projector: Option<Projector>,
}

/// The list as shown, and the imports in flight.
#[derive(Default)]
pub(crate) struct ModelList {
    rows: Vec<Row>,
    /// Each model's measured writing speed, tokens per second, by model id.
    speeds: Vec<(i64, f64)>,
    /// The model being renamed, the field with the new name, and its Enter.
    renaming: Option<(i64, Entity<TextArea>, Subscription)>,
    loaded: bool,
    importing: usize,
    /// A planner run is in flight; they run one at a time.
    estimating: bool,
    /// Incremented when the settings that plans depend on change, so that a plan made for
    /// the old ones is dropped.
    plan_generation: u64,
    /// What the last imports or removals had to say: errors and files already listed.
    messages: Vec<SharedString>,
    /// The downloaded model whose Delete was pressed once.
    confirm_delete: Option<i64>,
    /// The model whose own settings are open.
    tuning: Option<i64>,
    /// Its settings by hand are unfolded.
    by_hand: bool,
    /// The speed run going on, and each model's runs once its settings were opened
    /// (ADR 0021).
    bench: Option<speed::Bench>,
    measured: HashMap<i64, speed::Measured>,
}

impl Shell {
    /// Reads the list from the database, then checks each file in the background.
    pub(crate) fn load_models(&mut self, cx: &mut Context<Self>) {
        let models = self.db.models();
        cx.spawn(async move |this, cx| {
            let result = models.await;
            let rows = match result {
                Ok(models) => {
                    cx.background_executor()
                        .spawn(async move { models.into_iter().map(check_file).collect() })
                        .await
                }
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        this.models.loaded = true;
                        this.models
                            .messages
                            .push(tr!("The model list could not be read: {error}.", error).into());
                        cx.notify();
                    });
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.models.rows = rows;
                this.models.loaded = true;
                cx.notify();
                this.estimate_next(cx);
                this.read_header_facts(cx);
            });
        })
        .detach();
        self.load_speeds(cx);
    }

    /// Reads each model's measured speed; after a reply, the new one counts.
    pub(crate) fn load_speeds(&mut self, cx: &mut Context<Self>) {
        let speeds = self.db.model_speeds();
        cx.spawn(async move |this, cx| {
            // Without them the cards just show no speed.
            if let Ok(speeds) = speeds.await {
                let _ = this.update(cx, |this, cx| {
                    this.models.speeds = speeds;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Model `id`'s measured speed, if it has written any replies.
    pub(crate) fn model_speed(&self, id: i64) -> Option<f64> {
        self.models
            .speeds
            .iter()
            .find(|(model, _)| *model == id)
            .map(|(_, speed)| *speed)
    }

    /// Models listed before the app read what their templates allow about thinking, or
    /// their tokenizer: read both from each header once and record them.
    fn read_header_facts(&mut self, cx: &mut Context<Self>) {
        let unread: Vec<(i64, String)> = self
            .models
            .rows
            .iter()
            .filter(|r| {
                (r.model.new.thinking.is_none() || r.model.new.vocab.is_none())
                    && r.file == FileState::Present
            })
            .map(|r| (r.model.id, r.model.new.path.clone()))
            .collect();
        if unread.is_empty() {
            return;
        }
        let db = self.db.clone();
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    unread
                        .into_iter()
                        .filter_map(|(id, path)| {
                            let read = store::inspect(Path::new(&path)).ok()?;
                            Some((id, read.thinking?, read.vocab?))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            for (id, thinking, vocab) in &read {
                // Not recorded means it is read again next start; nothing else depends on it.
                let _ = db
                    .set_model_header_facts(*id, *thinking, vocab.clone())
                    .await;
            }
            let _ = this.update(cx, |this, cx| {
                let pairs_changed = !read.is_empty();
                for (id, thinking, vocab) in read {
                    if let Some(row) = this.models.rows.iter_mut().find(|r| r.model.id == id) {
                        row.model.new.thinking = Some(thinking);
                        row.model.new.vocab = Some(vocab);
                    }
                }
                // A model may now have a helper, or be one.
                if pairs_changed {
                    this.replan(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_rename(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.models.rows.iter().find(|r| r.model.id == id) else {
            return;
        };
        let current = row.model.display_name().to_owned();
        let own = row.model.new.name.clone();
        let theme = self.theme;
        let field = cx.new(|cx| {
            let mut field = TextArea::new(SharedString::from(own), theme, cx);
            field.set_text(&current, cx);
            field.select_everything(cx);
            field
        });
        let enter = cx.subscribe(&field, |this, _, _: &Submitted, cx| this.finish_rename(cx));
        window.focus(field.read(cx).focus_handle());
        self.models.renaming = Some((id, field, enter));
        cx.notify();
    }

    /// Ends renaming without saving. Returns whether there was anything to end.
    pub(crate) fn cancel_rename(&mut self, cx: &mut Context<Self>) -> bool {
        let renaming = self.models.renaming.take().is_some();
        if renaming {
            cx.notify();
        }
        renaming
    }

    fn finish_rename(&mut self, cx: &mut Context<Self>) {
        let Some((id, field, _)) = self.models.renaming.take() else {
            return;
        };
        let text = field.read(cx).text().to_owned();
        let saved = self.db.set_model_label(id, &text);
        cx.spawn(async move |this, cx| {
            let result = saved.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(label) => {
                        if let Some(row) = this.models.rows.iter_mut().find(|r| r.model.id == id) {
                            row.model.label = label;
                        }
                    }
                    Err(error) => this
                        .models
                        .messages
                        .push(tr!("The name could not be saved: {error}.", error).into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn pick_models(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(tr("Import").into()),
        });
        cx.spawn(async move |this, cx| {
            let paths = match picked.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.models.messages.push(
                            tr!(
                                "The file dialog could not open: {error}.",
                                error = format!("{error:#}")
                            )
                            .into(),
                        );
                        cx.notify();
                    });
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| this.import(paths, cx));
        })
        .detach();
    }

    /// Adds model files to the list where they are. Each file is read in the background;
    /// the list changes as each one finishes.
    pub(crate) fn import(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.models.messages.clear();
        // The parts of one model, picked together, are one model.
        let mut seen = HashSet::new();
        let models = paths
            .into_iter()
            .filter(|path| seen.insert(gguf::model_files(path).swap_remove(0)));
        for path in models.collect::<Vec<_>>() {
            self.models.importing += 1;
            let db = self.db.clone();
            cx.spawn(async move |this, cx| {
                let outcome = import_one(db, path, cx.background_executor()).await;
                let _ = this.update(cx, |this, cx| {
                    this.models.importing -= 1;
                    match outcome {
                        Ok((Added::New(model), projector)) => this.add_row(model, projector, cx),
                        Ok((Added::AlreadyListed(model), projector)) => {
                            if this.usable_models().any(|m| *m == model) {
                                this.models.messages.push(
                                    tr!("{name} is already in the list.", name = model.new.name)
                                        .into(),
                                );
                            } else {
                                this.refresh_row(model, projector, cx);
                            }
                        }
                        Err(message) => this.models.messages.push(message.into()),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Puts a model that was just added to the database into the list, in name order.
    pub(crate) fn add_row(
        &mut self,
        model: Model,
        projector: Option<Projector>,
        cx: &mut Context<Self>,
    ) {
        let at = self
            .models
            .rows
            .partition_point(|r| r.model.new.name <= model.new.name);
        let pairs = self.shares_vocab(&model);
        self.models.rows.insert(
            at,
            Row {
                model,
                file: FileState::Present,
                fit: Fit::Pending,
                projector,
            },
        );
        // Another model may now have it as a helper (ADR 0020).
        if pairs {
            self.replan(cx);
        }
        self.estimate_next(cx);
    }

    /// Shows a listed model whose file was found again, or found replaced, as it is now.
    pub(crate) fn refresh_row(
        &mut self,
        model: Model,
        projector: Option<Projector>,
        cx: &mut Context<Self>,
    ) {
        self.drop_row(model.id, cx);
        self.add_row(model, projector, cx);
    }

    /// Whether another listed model has `model`'s tokenizer, so that one may help the
    /// other.
    fn shares_vocab(&self, model: &Model) -> bool {
        let Some(vocab) = model.new.vocab.as_deref().filter(|v| !v.is_empty()) else {
            return false;
        };
        self.models
            .rows
            .iter()
            .any(|r| r.model.id != model.id && r.model.new.vocab.as_deref() == Some(vocab))
    }

    /// Takes model `id` off the list, planning again the models it may have helped.
    fn drop_row(&mut self, id: i64, cx: &mut Context<Self>) {
        let pairs = self.listed_model(id).is_some_and(|m| self.shares_vocab(m));
        self.models.rows.retain(|r| r.model.id != id);
        if pairs {
            self.replan(cx);
        }
    }

    /// The projector found next to model `id`, if it reads images.
    pub(crate) fn projector(&self, id: i64) -> Option<&Projector> {
        self.models
            .rows
            .iter()
            .find(|r| r.model.id == id)?
            .projector
            .as_ref()
    }

    /// The model that helps `model` write faster, among those present (ADR 0020); `None`
    /// when there is none or the user turned it off for this model.
    pub(crate) fn helper_for(&self, model: &Model) -> Option<&Model> {
        if model.overrides.helper_off {
            return None;
        }
        self.helper_pick(model)
    }

    /// The model that would help `model`, whether or not the user turned helpers off for it.
    pub(crate) fn helper_pick(&self, model: &Model) -> Option<&Model> {
        fn candidate(m: &Model, reads_images: bool) -> Candidate<'_> {
            Candidate {
                id: m.id,
                vocab: m.new.vocab.as_deref().unwrap_or(""),
                size_bytes: m.new.size_bytes,
                reads_images,
            }
        }
        let candidate = |m| candidate(m, self.projector(m.id).is_some());
        let present: Vec<Candidate<'_>> = self
            .models
            .rows
            .iter()
            .filter(|r| r.file == FileState::Present)
            .map(|r| candidate(&r.model))
            .collect();
        let pick = pick_helper(&candidate(model), &present)?;
        self.listed_model(pick.id)
    }

    /// Whether a listed model was downloaded from the repository `author/repo`.
    pub(crate) fn repo_listed(&self, author: &str, repo: &str) -> bool {
        let part = format!(r"\models\{author}\{repo}\").to_lowercase();
        self.models
            .rows
            .iter()
            .any(|r| r.model.new.path.to_lowercase().contains(&part))
    }

    /// The memory estimate for a model, once the planner gave one.
    pub(crate) fn estimate_for(&self, id: i64) -> Option<&domain::fit::Estimate> {
        let row = self.models.rows.iter().find(|r| r.model.id == id)?;
        match &row.fit {
            Fit::Known { estimate, .. } => Some(estimate),
            _ => None,
        }
    }

    /// Every model listed, its file present or not.
    pub(crate) fn listed_model(&self, id: i64) -> Option<&Model> {
        self.models
            .rows
            .iter()
            .map(|r| &r.model)
            .find(|m| m.id == id)
    }

    /// Models whose file is where it was and as it was.
    pub(crate) fn usable_models(&self) -> impl Iterator<Item = &Model> {
        self.models
            .rows
            .iter()
            .filter(|r| r.file == FileState::Present)
            .map(|r| &r.model)
    }

    /// The model a chat starts on when none was picked: the first that will likely run.
    pub(crate) fn preferred_model(&self) -> Option<&Model> {
        self.models
            .rows
            .iter()
            .filter(|r| r.file == FileState::Present)
            // max_by_key keeps the last of equals; the list is sorted by name.
            .rev()
            .max_by_key(|r| r.fit.rank())
            .map(|r| &r.model)
    }

    /// The listed models that cannot run because their file is gone or was replaced.
    pub(crate) fn lost_models(&self) -> impl Iterator<Item = &Model> {
        self.models
            .rows
            .iter()
            .filter(|r| r.file != FileState::Present)
            .map(|r| &r.model)
    }

    pub(crate) fn models_loaded(&self) -> bool {
        self.models.loaded
    }

    fn remove_model(&mut self, id: i64, cx: &mut Context<Self>) {
        let removed = self.db.remove_model(id);
        cx.spawn(async move |this, cx| {
            let result = removed.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        this.drop_row(id, cx);
                        this.model_removed(id, cx);
                    }
                    Err(error) => this
                        .models
                        .messages
                        .push(tr!("The model could not be removed: {error}.", error).into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Takes a model the app downloaded off the list and deletes its file. A model that is
    /// loaded is unloaded first, since Windows does not delete a file a process has open.
    fn delete_model(&mut self, id: i64, cx: &mut Context<Self>) {
        self.models.confirm_delete = None;
        let Some(row) = self.models.rows.iter().find(|r| r.model.id == id) else {
            return;
        };
        let path = PathBuf::from(&row.model.new.path);
        // Only files under models\ are ever deleted, whatever the database says.
        let inside = self
            .layout
            .models
            .canonicalize()
            .is_ok_and(|root| path.starts_with(&root) || path.starts_with(&self.layout.models));
        if row.model.new.ownership != Ownership::Managed || !inside {
            self.remove_model(id, cx);
            return;
        }
        // The projector the app downloaded with it goes with the last model of its folder.
        let projector = row
            .projector
            .as_ref()
            .filter(|p| p.path.parent() == path.parent() && !self.download_needs(&p.path))
            .filter(|p| {
                !self.models.rows.iter().any(|r| {
                    r.model.id != id && Path::new(&r.model.new.path).parent() == p.path.parent()
                })
            })
            .map(|p| p.path.clone());
        self.unload_model(id, cx);
        let removed = self.db.remove_model(id);
        let layout = self.layout.clone();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let (gone, message) = match removed.await {
                Ok(()) => {
                    // The runtime may take a moment to let go of the file after it is told
                    // to stop.
                    let (files, timers) = (gguf::model_files(&path), background.clone());
                    let model = path.clone();
                    let outcome = background
                        .spawn(async move {
                            let mut outcome = Ok(());
                            for file in &files {
                                outcome = outcome.and(delete_file(file, &timers).await);
                            }
                            // By now the runtime has let go of the projector too. One left
                            // behind is small, and is used again only by a model in the
                            // same folder.
                            if let Some(projector) = &projector {
                                let _ = std::fs::remove_file(projector);
                            }
                            layout.drop_empty_folders(&model);
                            outcome
                        })
                        .await;
                    let message = match outcome {
                        Err(e) => Some(tr!(
                            "The model was taken off the list, but its file could not be deleted \
                             ({e}). Delete it in File Explorer: {path}",
                            e,
                            path = path.display()
                        )),
                        Ok(()) => None,
                    };
                    (true, message)
                }
                Err(error) => (
                    false,
                    Some(tr!("The model could not be deleted: {error}.", error)),
                ),
            };
            let _ = this.update(cx, |this, cx| {
                if gone {
                    this.drop_row(id, cx);
                    this.model_removed(id, cx);
                }
                if let Some(message) = message {
                    this.models.messages.push(message.into());
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn models_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let list = &self.models;
        let managed = || {
            list.rows
                .iter()
                .filter(|r| r.model.new.ownership == Ownership::Managed)
        };
        // Models of one folder share its projector; it counts once.
        let projectors: HashMap<&Path, u64> = managed()
            .filter_map(|r| r.projector.as_ref())
            .map(|p| (p.path.as_path(), p.size))
            .collect();
        let downloaded: u64 = managed().map(|r| r.model.new.size_bytes).sum::<u64>()
            + projectors.values().sum::<u64>();
        let summary: SharedString = match list.rows.len() {
            0 => tr("Models you download or add appear here.").into(),
            n => {
                let models = count!(n, "1 model", "{n} models");
                if downloaded == 0 {
                    models.into()
                } else {
                    tr!(
                        "{models}, {size} downloaded",
                        models,
                        size = format::bytes(downloaded)
                    )
                    .into()
                }
            }
        };
        let status = (list.importing > 0).then(|| {
            count!(
                list.importing,
                "Reading 1 file\u{2026}",
                "Reading {n} files\u{2026}"
            )
        });

        let header = div()
            .flex()
            .items_start()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr("My models")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.text_muted)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(summary),
                    ),
            )
            .when_some(status, |d, s| {
                d.child(div().pt(px(4.)).text_color(t.text_muted).child(s))
            })
            .child(button(
                "import",
                tr("Add a model file"),
                ButtonKind::Secondary,
                &t,
                cx.listener(|this, _, _, cx| this.pick_models(cx)),
            ));

        let messages = list.messages.iter().map(|m| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(8.))
                .bg(t.error_bg)
                .text_color(t.error)
                .child(icon("triangle-alert", 16., t.error))
                .child(div().flex_1().min_w_0().child(m.clone()))
        });
        let dismiss = (!list.messages.is_empty()).then(|| {
            div().flex().child(text_button(
                "messages-dismiss",
                Some("x"),
                tr("Dismiss"),
                &t,
                cx.listener(|this, _, _, cx| {
                    this.models.messages.clear();
                    cx.notify();
                }),
            ))
        });

        let rows = list.loaded.then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(list.rows.iter().map(|row| self.model_row(row, cx)))
        });
        let more = list.loaded.then(|| {
            div()
                .pt(px(8.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(button(
                    "models-discover",
                    tr("Find more models"),
                    if list.rows.is_empty() {
                        ButtonKind::Primary
                    } else {
                        ButtonKind::Secondary
                    },
                    &t,
                    cx.listener(|this, _, _, cx| this.show_discover(cx)),
                ))
                .child(secondary(
                    &t,
                    tr(
                        "Discover searches Hugging Face and shows whether each file fits before \
                         you download it.",
                    ),
                )
                .flex_1()
                .min_w_0())
        });

        scroll_area("models-page", &self.theme, |d| {
            d.flex()
                .flex_col()
                .items_center()
                .px(px(32.))
                .py(px(24.))
                .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(t.selected))
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                    this.import(paths.paths().to_vec(), cx);
                }))
                .child(
                    div()
                        .w_full()
                        .max_w(px(820.))
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child(header)
                        .children(messages)
                        .children(dismiss)
                        .children(rows)
                        .children(more),
                )
        })
        .into_any_element()
    }

    /// The model's name, the user's if they gave one with the file's own beside it, and
    /// the way to rename it; or the field while it is being renamed.
    fn model_title(&self, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let id = row.model.id;
        if let Some((_, field, _)) = self.models.renaming.as_ref().filter(|r| r.0 == id) {
            return div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(t.focus_ring)
                        .bg(t.bg)
                        .child(field.clone()),
                )
                .child(button(
                    ("rename-save", id as u64),
                    tr("Save"),
                    ButtonKind::Primary,
                    &t,
                    cx.listener(|this, _, _, cx| this.finish_rename(cx)),
                ))
                .child(button(
                    ("rename-cancel", id as u64),
                    tr("Cancel"),
                    ButtonKind::Secondary,
                    &t,
                    cx.listener(|this, _, _, cx| {
                        this.cancel_rename(cx);
                    }),
                ))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.text_muted)
                        .whitespace_nowrap()
                        .child(tr!(
                            "Up to {MAX_LABEL} characters; empty for its own name",
                            MAX_LABEL
                        )),
                )
                .into_any_element();
        }
        let own = row.model.new.name.clone();
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .child(
                div()
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(row.model.display_name().to_owned()),
            )
            .when(row.model.label.is_some(), |d| {
                d.child(
                    div()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(t.text_muted)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(own),
                )
            })
            .child(
                icon_button(
                    ("rename", id as u64),
                    "pencil",
                    tr("Rename"),
                    &t,
                    cx.listener(move |this, _, window, cx| this.start_rename(id, window, cx)),
                )
                .flex_none(),
            )
            .into_any_element()
    }

    fn model_row(&self, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let m = &row.model.new;
        let id = row.model.id;
        let managed = m.ownership == Ownership::Managed;
        let own = tune::summary(row.model.overrides);
        let helper = self
            .planned_helper(id)
            .map(|h| tr!("Writes faster with {helper}", helper = h.display_name()));
        let details = [
            m.size_label.as_deref(),
            m.file_type.as_deref(),
            Some(&format::bytes(m.size_bytes)),
            row.projector.is_some().then_some(tr("Reads images")),
            (!managed).then_some(tr("Imported, stays where it is")),
            helper.as_deref(),
            own.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" \u{00b7} ");
        // A downloaded file lives in the data folder, behind Show in folder; an imported
        // one's place is worth seeing, and so is a file that is gone or changed.
        let file_line = match row.file {
            FileState::Present if managed => None,
            FileState::Present => Some((t.text_muted, m.path.clone())),
            FileState::Missing => Some((t.error, tr!("File not found: {path}", path = m.path))),
            FileState::Changed => Some((
                t.warning,
                tr!("The file changed since it was added: {path}", path = m.path),
            )),
        };
        let path = PathBuf::from(&m.path);
        let confirming = self.models.confirm_delete == Some(id);
        let actions: AnyElement = if confirming {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.text_muted)
                        .child(tr!("Delete {size}?", size = format::bytes(m.size_bytes))),
                )
                .child(button(
                    ("delete-yes", id as u64),
                    tr("Delete"),
                    ButtonKind::Danger,
                    &t,
                    cx.listener(move |this, _, _, cx| this.delete_model(id, cx)),
                ))
                .child(button(
                    ("delete-no", id as u64),
                    tr("Keep"),
                    ButtonKind::Secondary,
                    &t,
                    cx.listener(|this, _, _, cx| {
                        this.models.confirm_delete = None;
                        cx.notify();
                    }),
                ))
                .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .when(row.file == FileState::Present, |d| {
                    d.child(button(
                        ("chat-on", id as u64),
                        tr("New chat"),
                        ButtonKind::Secondary,
                        &t,
                        cx.listener(move |this, _, _, cx| this.use_model_for_new_chat(id, cx)),
                    ))
                })
                .child(icon_button(
                    ("tune", id as u64),
                    "settings-2",
                    tr("Settings for this model"),
                    &t,
                    cx.listener(move |this, _, _, cx| this.toggle_tuning(id, cx)),
                ))
                .when(row.file != FileState::Missing, |d| {
                    d.child(icon_button(
                        ("reveal", id as u64),
                        "folder",
                        tr("Show in folder"),
                        &t,
                        move |_, _, cx| reveal(&path, cx),
                    ))
                })
                .child(if managed {
                    icon_button(
                        ("remove", id as u64),
                        "trash-2",
                        tr("Delete model"),
                        &t,
                        cx.listener(move |this, _, _, cx| {
                            this.models.confirm_delete = Some(id);
                            cx.notify();
                        }),
                    )
                } else {
                    icon_button(
                        ("remove", id as u64),
                        "x",
                        tr("Remove from list (the file stays)"),
                        &t,
                        cx.listener(move |this, _, _, cx| this.remove_model(id, cx)),
                    )
                })
                .into_any_element()
        };
        div()
            .id(("model", id as u64))
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(16.))
            .rounded(px(8.))
            .border_1()
            .border_color(t.divider)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .child(icon("box", 18., t.text_muted).mt(px(2.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(self.model_title(row, cx))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(t.text_muted)
                                    .child(details),
                            )
                            .when_some(file_line, |d, (color, text)| {
                                d.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(color)
                                        // A problem is read whole, with the path in it.
                                        .when(row.file == FileState::Present, |d| {
                                            d.overflow_hidden().whitespace_nowrap().text_ellipsis()
                                        })
                                        .child(text),
                                )
                            }),
                    )
                    .child(actions),
            )
            .when_some(self.fit_view(row), |d, fit| {
                d.child(div().pl(px(30.)).child(fit))
            })
            .when(self.models.tuning == Some(id), |d| {
                d.child(
                    div()
                        .pl(px(30.))
                        .child(self.tuning_panel(id, row.model.overrides, cx)),
                )
            })
            .into_any_element()
    }
}

fn reveal(path: &Path, cx: &mut gpui::App) {
    cx.reveal_path(path);
}

async fn import_one(
    db: Db,
    path: PathBuf,
    background: &gpui::BackgroundExecutor,
) -> Result<(Added, Option<Projector>), String> {
    let (new, projector) = background
        .spawn(async move {
            store::inspect(&path).map(|new| {
                let projector = store::find_projector(Path::new(&new.path));
                (new, projector)
            })
        })
        .await
        .map_err(|error| format!("{}.", format::sentence(&error.to_string())))?;
    let added = db
        .add_model(new)
        .await
        .map_err(|error| tr!("The model could not be added: {error}.", error))?;
    Ok((added, projector))
}

/// Deletes `file`, trying again for two seconds while something holds it open.
async fn delete_file(file: &Path, timers: &gpui::BackgroundExecutor) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::remove_file(file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) if tries < 20 => tries += 1,
            outcome => return outcome,
        }
        timers.timer(Duration::from_millis(100)).await;
    }
}

fn check_file(model: Model) -> Row {
    let file = match store::model_size(Path::new(&model.new.path)) {
        Ok(size) if size == model.new.size_bytes => FileState::Present,
        Ok(_) => FileState::Changed,
        Err(_) => FileState::Missing,
    };
    let projector = (file == FileState::Present)
        .then(|| store::find_projector(Path::new(&model.new.path)))
        .flatten();
    Row {
        model,
        file,
        fit: Fit::Pending,
        projector,
    }
}
