//! Find the fastest settings, in a model's settings: loads the model each way it can run,
//! times the same chat replies on each, and offers the fastest (ADR 0021).

use std::path::{Path, PathBuf};

use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div, px};
use net::Cancel;
use runtime::Speed;
use store::{Model, Overrides, RunOn, SpeedRun, SpeedTrial};

use super::FALLBACK_CONTEXT;
use crate::chat_page::load_as_given;
use crate::format;
use crate::shell::{Shell, secondary};
use crate::text::{decimal, tr};
use crate::widgets::{ButtonKind, button, text_button, unavailable};

/// The fastest way has to write this much faster than the model's settings before the
/// panel offers it: less is within what a second run would show.
const MARGIN: f64 = 1.10;

/// The longest context a run uses, so that it stays short (ADR 0021).
const MAX_CONTEXT: u32 = 8192;

/// Earlier runs listed under the last one.
const EARLIER_SHOWN: usize = 4;

/// One way of running a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Way {
    processor: bool,
    helper: bool,
}

impl Way {
    fn of(trial: &SpeedTrial) -> Self {
        Self {
            processor: trial.processor,
            helper: trial.helper,
        }
    }

    fn label(self) -> &'static str {
        match (self.processor, self.helper) {
            (false, false) => tr("Graphics card"),
            (true, false) => tr("Processor only"),
            (false, true) => tr("Graphics card with helper"),
            (true, true) => tr("Processor only with helper"),
        }
    }

    fn short(self) -> &'static str {
        match (self.processor, self.helper) {
            (false, false) => tr("card"),
            (true, false) => tr("processor"),
            (false, true) => tr("card with helper"),
            (true, true) => tr("processor with helper"),
        }
    }

    fn loading(self) -> &'static str {
        match (self.processor, self.helper) {
            (false, false) => tr("Loading it on the graphics card"),
            (true, false) => tr("Loading it on the processor"),
            (false, true) => tr("Loading it on the graphics card with its helper"),
            (true, true) => tr("Loading it on the processor with its helper"),
        }
    }
}

/// A run going on.
#[derive(Debug)]
pub(crate) struct Bench {
    model_id: i64,
    cancel: Cancel,
    /// What it is doing, for the panel.
    step: SharedString,
    /// The ways done so far.
    done: Vec<SpeedTrial>,
    failed: Vec<(Way, SharedString)>,
}

/// A model's runs, newest first, and what the last one could not measure.
#[derive(Debug, Default)]
pub(crate) struct Measured {
    runs: Vec<SpeedRun>,
    failed: Vec<(Way, SharedString)>,
    /// The last run could not be kept in the database.
    not_kept: bool,
}

/// The way the model runs with its own settings now.
fn current_way(processor: bool, helper: bool) -> Way {
    Way { processor, helper }
}

/// The fastest way of `trials`, if it writes clearly faster than `current` did.
fn suggestion(trials: &[SpeedTrial], current: Way) -> Option<Way> {
    let best = trials.iter().max_by(|a, b| a.write.total_cmp(&b.write))?;
    let now = trials.iter().find(|t| Way::of(t) == current)?;
    (Way::of(best) != current && best.write >= now.write * MARGIN).then(|| Way::of(best))
}

/// The ways still to try, given what was measured so far: the card and the processor,
/// then the faster with the helper, then the model's own way if it was not among them.
fn next_way(
    done: &[Way],
    has_card: bool,
    has_helper: bool,
    current: Way,
    speeds: &[SpeedTrial],
) -> Option<Way> {
    let plain = [
        has_card.then_some(Way {
            processor: false,
            helper: false,
        }),
        Some(Way {
            processor: true,
            helper: false,
        }),
    ];
    if let Some(way) = plain.into_iter().flatten().find(|w| !done.contains(w)) {
        return Some(way);
    }
    if has_helper {
        let faster = speeds
            .iter()
            .filter(|t| !t.helper)
            .max_by(|a, b| a.write.total_cmp(&b.write))
            .map(|t| t.processor);
        if let Some(processor) = faster {
            let way = Way {
                processor,
                helper: true,
            };
            if !done.contains(&way) {
                return Some(way);
            }
        }
    }
    let usable = (has_card || current.processor) && (has_helper || !current.helper);
    (usable && !done.contains(&current)).then_some(current)
}

fn trial_text(trial: &SpeedTrial, fastest: bool) -> String {
    let mut text = tr!(
        "{way}: writes {write} tok/s, reads {read} tok/s, first word after {seconds} s",
        way = Way::of(trial).label(),
        write = decimal(trial.write, 1),
        read = decimal(trial.read, 0),
        seconds = decimal(f64::from(trial.first_word_ms) / 1000.0, 1)
    );
    if let Some(memory) = trial.memory {
        text.push_str(&format!(", {}", format::bytes(memory)));
    }
    if let Some((guessed, kept)) = trial.guesses.filter(|g| g.0 > 0) {
        text.push_str(&tr!(
            ", {share}% of the helper's guesses kept",
            share = u64::from(kept) * 100 / u64::from(guessed)
        ));
    }
    if fastest {
        text.push_str(tr(" (fastest)"));
    }
    text
}

fn earlier_text(run: &SpeedRun, now: i64) -> String {
    let speeds: Vec<String> = run
        .trials
        .iter()
        .map(|t| format!("{} {}", Way::of(t).short(), decimal(t.write, 1)))
        .collect();
    tr!(
        "{when}, {version}: {speeds} tok/s",
        when = format::ago(now, run.ran_at),
        version = run.runtime,
        speeds = speeds.join(", ")
    )
}

fn fastest(trials: &[SpeedTrial]) -> Option<Way> {
    trials
        .iter()
        .max_by(|a, b| a.write.total_cmp(&b.write))
        .map(Way::of)
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn trial_of(way: Way, speed: Speed, memory: Option<u64>) -> SpeedTrial {
    SpeedTrial {
        processor: way.processor,
        helper: way.helper,
        write: speed.write,
        read: speed.read,
        first_word_ms: speed.first_word_ms,
        memory,
        guesses: speed.guesses,
    }
}

fn runtime_name(dir: &Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl Shell {
    /// The model whose speed is being measured.
    pub(crate) fn measuring(&self) -> Option<i64> {
        self.models.bench.as_ref().map(|b| b.model_id)
    }

    /// Stops the run, if one goes on; its task stops the runtime.
    pub(crate) fn stop_measuring(&mut self) {
        if let Some(bench) = &self.models.bench {
            bench.cancel.cancel();
        }
    }

    /// Reads model `id`'s earlier runs, once, for its settings panel.
    pub(super) fn load_speed_runs(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.models.measured.contains_key(&id) {
            return;
        }
        self.models.measured.insert(id, Measured::default());
        let runs = self.db.speed_runs(id);
        cx.spawn(async move |this, cx| {
            // Without them the panel shows no history; a new run still works.
            let Ok(runs) = runs.await else { return };
            let _ = this.update(cx, |this, cx| {
                // A run that finished while these were read is already first.
                if let Some(measured) = this.models.measured.get_mut(&id) {
                    let new: Vec<SpeedRun> = runs
                        .into_iter()
                        .filter(|r| !measured.runs.iter().any(|m| m.id == r.id))
                        .collect();
                    measured.runs.extend(new);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The way model `m` runs with its settings now.
    fn way_now(&self, m: &Model) -> Way {
        current_way(self.cpu_only_for(m), self.helper_for(m).is_some())
    }

    pub(super) fn measure_speed(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.models.bench.is_some() {
            return;
        }
        if self.replying() {
            self.models.messages.push(
                tr("A reply is being written. Find the fastest settings when it is done.").into(),
            );
            cx.notify();
            return;
        }
        let Some(model) = self.usable_models().find(|m| m.id == id).cloned() else {
            return;
        };
        let Some((mut launch, _)) = self.launch_for(&model) else {
            self.models
                .messages
                .push(tr("llama.cpp is not installed yet.").into());
            cx.notify();
            return;
        };
        // Text only, and the context the model is planned for, capped so a run stays short.
        launch.projector = None;
        launch.helper = None;
        launch.context = self
            .planned_context(id)
            .or_else(|| model.new.context_length.and_then(|n| u32::try_from(n).ok()))
            .unwrap_or(FALLBACK_CONTEXT)
            .min(MAX_CONTEXT);
        let helper: Option<PathBuf> = self.helper_pick(&model).map(|h| PathBuf::from(&h.new.path));
        let has_card = self.has_gpu || !self.gpus.is_empty();
        let current = self.way_now(&model);
        let (runtime, context) = (runtime_name(&launch.runtime), launch.context);
        let cancel = Cancel::new();
        self.models.bench = Some(Bench {
            model_id: id,
            cancel: cancel.clone(),
            step: tr("Stopping the loaded model").into(),
            done: Vec::new(),
            failed: Vec::new(),
        });
        self.stop_server(cx);
        cx.spawn(async move |this, cx| {
            let mut tried: Vec<Way> = Vec::new();
            let mut trials: Vec<SpeedTrial> = Vec::new();
            let mut failed: Vec<(Way, SharedString)> = Vec::new();
            while let Some(way) = next_way(&tried, has_card, helper.is_some(), current, &trials) {
                if cancel.is_cancelled() {
                    break;
                }
                tried.push(way);
                let _ = this.update(cx, |this, cx| {
                    if let Some(bench) = &mut this.models.bench {
                        bench.step = way.loading().into();
                    }
                    cx.notify();
                });
                let mut launch = launch.clone();
                launch.cpu_only = way.processor;
                launch.helper = helper.clone().filter(|_| way.helper);
                let loaded = load_as_given(&this, cx, id, launch, &cancel).await;
                if cancel.is_cancelled() {
                    break;
                }
                let result: Result<SpeedTrial, SharedString> = match loaded {
                    Err(reason) => Err(reason.unwrap_or_else(|| {
                        tr("llama.cpp stopped while loading the model.").into()
                    })),
                    Ok(()) => {
                        let measuring = this.update(cx, |this, cx| {
                            if let Some(bench) = &mut this.models.bench {
                                bench.step = tr("Writing three short replies").into();
                            }
                            cx.notify();
                            this.chats.slot = None;
                            this.running_server().map(|server| {
                                let memory = server
                                    .measured()
                                    .iter()
                                    .map(|d| d.usage.total())
                                    .sum::<u64>();
                                (
                                    runtime::measure_speed(&this.net, server, &cancel),
                                    server.on_processor(),
                                    server.helped(),
                                    (memory > 0).then_some(memory),
                                )
                            })
                        });
                        match measuring {
                            Ok(Some((_, true, _, _))) if !way.processor => Err(tr(
                                "the graphics card could not load it, so it ran on the processor.",
                            )
                            .into()),
                            Ok(Some((_, _, false, _))) if way.helper => {
                                Err(tr("the helper could not be loaded with it.").into())
                            }
                            Ok(Some((measure, _, _, memory))) => measure
                                .await
                                .map(|speed| trial_of(way, speed, memory))
                                .map_err(|e| tr!("the measurement failed: {e}.", e).into()),
                            _ => Err(tr("the model was unloaded.").into()),
                        }
                    }
                };
                if cancel.is_cancelled() {
                    break;
                }
                match result {
                    Ok(trial) => trials.push(trial),
                    Err(reason) => failed.push((way, reason)),
                }
                let _ = this.update(cx, |this, cx| {
                    if let Some(bench) = &mut this.models.bench {
                        bench.done = trials.clone();
                        bench.failed = failed.clone();
                    }
                    cx.notify();
                });
            }
            let finished = !cancel.is_cancelled();
            let kept = match this.update(cx, |this, cx| {
                this.models.bench = None;
                this.stop_server(cx);
                cx.notify();
                (finished && !trials.is_empty())
                    .then(|| this.db.add_speed_run(id, &runtime, context, trials.clone()))
            }) {
                Ok(Some(adding)) => Some(adding.await),
                _ => None,
            };
            if !finished {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                let measured = this.models.measured.entry(id).or_default();
                measured.failed = failed;
                measured.not_kept = false;
                match kept {
                    Some(Ok(Some(run))) => measured.runs.insert(0, run),
                    Some(_) => {
                        // Shown, though not kept: the panel says so.
                        measured.not_kept = true;
                        measured.runs.insert(
                            0,
                            SpeedRun {
                                id: 0,
                                model_id: id,
                                runtime: String::new(),
                                context,
                                ran_at: now(),
                                trials,
                            },
                        );
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The Speed part of a model's settings panel.
    pub(super) fn speed_section(&self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_size(px(12.)).child(tr("Speed")));
        if let Some(bench) = self.models.bench.as_ref().filter(|b| b.model_id == id) {
            for trial in &bench.done {
                section = section.child(div().text_size(px(12.)).child(trial_text(trial, false)));
            }
            for (way, reason) in &bench.failed {
                section = section.child(secondary(&t, format!("{}: {reason}", way.label())));
            }
            return section
                .child(secondary(&t, format!("{}…", bench.step)))
                .child(div().flex().child(text_button(
                    ("speed-stop", id as u64),
                    Some("x"),
                    tr("Stop"),
                    &t,
                    cx.listener(|this, _, _, cx| {
                        this.stop_measuring();
                        cx.notify();
                    }),
                )))
                .into_any_element();
        }
        let Some(model) = self.usable_models().find(|m| m.id == id) else {
            return section.into_any_element();
        };
        let measured = self.models.measured.get(&id);
        let last = measured.and_then(|m| m.runs.first());
        if let Some(run) = last {
            let best = fastest(&run.trials);
            for trial in &run.trials {
                let is_best = run.trials.len() > 1 && best == Some(Way::of(trial));
                section = section.child(div().text_size(px(12.)).child(trial_text(trial, is_best)));
            }
        }
        if let Some(measured) = measured {
            for (way, reason) in &measured.failed {
                section = section.child(secondary(&t, format!("{}: {reason}", way.label())));
            }
        }
        if let Some(run) = last {
            let when = format::ago(now(), run.ran_at);
            let mut note = if run.runtime.is_empty() {
                tr!(
                    "Measured {when} at a context of {context} tokens.",
                    when,
                    context = format::tokens(run.context)
                )
            } else {
                tr!(
                    "Measured {when} with {helper} at a context of {context} tokens.",
                    when,
                    helper = run.runtime,
                    context = format::tokens(run.context)
                )
            };
            if measured.is_some_and(|m| m.not_kept) {
                note.push_str(tr(" It could not be saved."));
            }
            section = section.child(secondary(&t, note));
        }
        let earlier: Vec<&SpeedRun> = measured
            .map(|m| m.runs.iter().skip(1).take(EARLIER_SHOWN).collect())
            .unwrap_or_default();
        if !earlier.is_empty() {
            section = section.child(secondary(&t, tr("Earlier runs:")));
            for run in earlier {
                section = section.child(secondary(&t, earlier_text(run, now())));
            }
        }
        let current = self.way_now(model);
        let advice = last.and_then(|run| suggestion(&run.trials, current));
        let mut actions = div().flex().gap(px(8.));
        if let Some(way) = advice {
            let own = model.overrides;
            actions = actions.child(text_button(
                ("speed-use", id as u64),
                Some("check"),
                tr!("Use {way}: it writes faster here", way = way.short()),
                &t,
                cx.listener(move |this, _, _, cx| {
                    this.set_model_overrides(
                        id,
                        Overrides {
                            // Only what changes: a model already on the right device keeps
                            // following the app's setting.
                            run_on: if way.processor == current.processor {
                                own.run_on
                            } else if way.processor {
                                Some(RunOn::Processor)
                            } else {
                                Some(RunOn::Auto)
                            },
                            helper_off: !way.helper,
                            ..own
                        },
                        cx,
                    );
                }),
            ));
        }
        let label = if last.is_some() {
            tr("Run again")
        } else {
            tr("Find the fastest settings")
        };
        actions = actions.child(if self.models.bench.is_some() {
            unavailable(
                ("speed-start", id as u64),
                label,
                tr("Another model is being measured. One at a time."),
                &t,
            )
        } else {
            button(
                ("speed-start", id as u64),
                label,
                ButtonKind::Secondary,
                &t,
                cx.listener(move |this, _, _, cx| this.measure_speed(id, cx)),
            )
        });
        if last.is_none() {
            let has_card = self.has_gpu || !self.gpus.is_empty();
            let helper = self.helper_pick(model).is_some();
            section = section.child(secondary(
                &t,
                match (has_card, helper) {
                    (true, true) => tr("Loads the model on the graphics card, on the processor, \
                                        and with its helper, and times three short replies each \
                                        way. Takes a few minutes."),
                    (true, false) => tr(
                        "Loads the model on the graphics card and on the processor, and times \
                         three short replies each way. Takes a few minutes.",
                    ),
                    (false, true) => tr(
                        "Loads the model alone and with its helper, and times three short \
                         replies each way. Takes a few minutes.",
                    ),
                    (false, false) => {
                        tr("Loads the model and times three short replies. Takes a minute or two.")
                    }
                },
            ));
        }
        section.child(actions).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: Way = Way {
        processor: false,
        helper: false,
    };
    const CPU: Way = Way {
        processor: true,
        helper: false,
    };
    const CARD_HELPED: Way = Way {
        processor: false,
        helper: true,
    };
    const CPU_HELPED: Way = Way {
        processor: true,
        helper: true,
    };

    fn trial(way: Way, write: f64) -> SpeedTrial {
        SpeedTrial {
            processor: way.processor,
            helper: way.helper,
            write,
            read: 120.0,
            first_word_ms: 1250,
            memory: Some(9_663_676_416),
            guesses: way.helper.then_some((300, 210)),
        }
    }

    #[test]
    fn the_ways_go_card_processor_then_the_faster_with_its_helper() {
        let mut done = Vec::new();
        let mut speeds = Vec::new();
        let step =
            |done: &[Way], speeds: &[SpeedTrial]| next_way(done, true, true, CARD_HELPED, speeds);
        assert_eq!(step(&done, &speeds), Some(CARD));
        done.push(CARD);
        speeds.push(trial(CARD, 6.4));
        assert_eq!(step(&done, &speeds), Some(CPU));
        done.push(CPU);
        speeds.push(trial(CPU, 4.0));
        assert_eq!(step(&done, &speeds), Some(CARD_HELPED));
        done.push(CARD_HELPED);
        assert_eq!(step(&done, &speeds), None);
    }

    #[test]
    fn the_models_own_way_is_tried_when_it_was_not_among_them() {
        let done = vec![CARD, CPU, CPU_HELPED];
        let speeds = vec![trial(CARD, 3.0), trial(CPU, 5.0), trial(CPU_HELPED, 6.0)];
        assert_eq!(
            next_way(&done, true, true, CARD_HELPED, &speeds),
            Some(CARD_HELPED)
        );
        // Without a card or a helper nothing more is tried.
        assert_eq!(
            next_way(&[CPU], false, false, CARD, &[trial(CPU, 5.0)]),
            None
        );
        // A failed card still leaves the helper on the processor.
        assert_eq!(
            next_way(&[CARD, CPU], true, true, CPU, &[trial(CPU, 5.0)]),
            Some(CPU_HELPED)
        );
    }

    #[test]
    fn only_a_clearly_faster_way_is_offered() {
        let run = [trial(CARD, 6.4), trial(CPU, 4.0), trial(CARD_HELPED, 9.0)];
        assert_eq!(suggestion(&run, CARD), Some(CARD_HELPED));
        assert_eq!(suggestion(&run, CARD_HELPED), None);
        let close = [trial(CARD, 6.4), trial(CARD_HELPED, 6.9)];
        assert_eq!(suggestion(&close, CARD), None);
        // The way the model runs now was not measured: nothing to compare with.
        assert_eq!(suggestion(&[trial(CPU, 9.0)], CARD), None);
    }

    #[test]
    fn results_read_plainly() {
        assert_eq!(
            trial_text(&trial(CARD_HELPED, 9.04), true),
            "Graphics card with helper: writes 9.0 tok/s, reads 120 tok/s, first word after \
             1.2 s, 9.0 GB, 70% of the helper's guesses kept (fastest)"
        );
        let run = SpeedRun {
            id: 1,
            model_id: 1,
            runtime: "b12977-vulkan".into(),
            context: 8192,
            ran_at: 0,
            trials: vec![trial(CARD, 6.4), trial(CPU, 4.0)],
        };
        assert_eq!(
            earlier_text(&run, 86_400 * 3),
            "3 days ago, b12977-vulkan: card 6.4, processor 4.0 tok/s"
        );
    }
}
