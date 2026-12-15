//! Measure speed in a model's settings: how fast it reads and writes on the graphics card
//! and on the processor, and which to run it on (ADR 0015).

use gpui::prelude::FluentBuilder;
use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div, px};
use net::Cancel;
use runtime::Speed;
use store::{Overrides, RunOn};

use super::FALLBACK_CONTEXT;
use crate::chat_page::load_as_given;
use crate::shell::{Shell, secondary};
use crate::widgets::text_button;

/// The processor has to write this much faster before the panel suggests it: below that
/// the difference is within what a second run would show.
const PROCESSOR_MARGIN: f64 = 1.15;

/// A measurement running.
#[derive(Debug)]
pub(crate) struct Bench {
    model_id: i64,
    cancel: Cancel,
    /// What it is doing, for the panel.
    step: SharedString,
}

/// One way the model ran, and what came of it.
#[derive(Debug, Clone)]
pub(crate) struct Trial {
    on: RunOn,
    result: Result<Speed, SharedString>,
}

/// What the results suggest the model should run on, if not what it runs on now.
fn suggestion(trials: &[Trial], runs_on: RunOn) -> Option<RunOn> {
    let speed = |on| {
        trials
            .iter()
            .find(|t| t.on == on)
            .and_then(|t| t.result.as_ref().ok())
            .map(|s| s.write)
    };
    let (card, processor) = (speed(RunOn::Auto)?, speed(RunOn::Processor)?);
    match runs_on {
        RunOn::Auto if processor >= card * PROCESSOR_MARGIN => Some(RunOn::Processor),
        RunOn::Processor if card > processor => Some(RunOn::Auto),
        _ => None,
    }
}

fn way(on: RunOn) -> &'static str {
    match on {
        RunOn::Auto => "Graphics card",
        RunOn::Processor => "Processor only",
    }
}

fn trial_text(trial: &Trial) -> String {
    match &trial.result {
        Ok(speed) => format!(
            "{}: reads {:.0} tok/s, writes {:.0} tok/s",
            way(trial.on),
            speed.read,
            speed.write
        ),
        Err(reason) => format!("{}: {reason}", way(trial.on)),
    }
}

impl Shell {
    /// The model whose speed is being measured.
    pub(crate) fn measuring(&self) -> Option<i64> {
        self.models.bench.as_ref().map(|b| b.model_id)
    }

    /// Stops the measurement, if one runs; its task stops the runtime.
    pub(crate) fn stop_measuring(&mut self) {
        if let Some(bench) = &self.models.bench {
            bench.cancel.cancel();
        }
    }

    pub(super) fn measure_speed(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.models.bench.is_some() {
            return;
        }
        if self.replying() {
            self.models
                .messages
                .push("A reply is being written. Measure the speed when it is done.".into());
            cx.notify();
            return;
        }
        let Some(model) = self.usable_models().find(|m| m.id == id).cloned() else {
            return;
        };
        let Some((mut launch, _)) = self.launch_for(&model) else {
            self.models
                .messages
                .push("The runtime is not installed yet.".into());
            cx.notify();
            return;
        };
        // Text only, the model alone (ADR 0020), and a context that loads anywhere.
        launch.projector = None;
        launch.helper = None;
        launch.context = model
            .new
            .context_length
            .and_then(|n| u32::try_from(n).ok())
            .map_or(FALLBACK_CONTEXT, |n| n.min(FALLBACK_CONTEXT));
        let ways = if !self.has_gpu && self.gpus.is_empty() {
            vec![RunOn::Processor]
        } else {
            vec![RunOn::Auto, RunOn::Processor]
        };
        let cancel = Cancel::new();
        self.models.bench = Some(Bench {
            model_id: id,
            cancel: cancel.clone(),
            step: "Stopping the loaded model".into(),
        });
        self.models.measured.remove(&id);
        self.stop_server(cx);
        cx.spawn(async move |this, cx| {
            let mut trials = Vec::new();
            for on in ways {
                if cancel.is_cancelled() {
                    break;
                }
                let step = match on {
                    RunOn::Auto => "Loading it on the graphics card",
                    RunOn::Processor => "Loading it on the processor",
                };
                let _ = this.update(cx, |this, cx| {
                    if let Some(bench) = &mut this.models.bench {
                        bench.step = step.into();
                    }
                    cx.notify();
                });
                let mut launch = launch.clone();
                launch.cpu_only = on == RunOn::Processor;
                let loaded = load_as_given(&this, cx, id, launch, &cancel).await;
                if cancel.is_cancelled() {
                    break;
                }
                let result = match loaded {
                    Err(reason) => Err(reason
                        .unwrap_or_else(|| "the runtime stopped while loading the model.".into())),
                    Ok(()) => {
                        let measuring = this.update(cx, |this, cx| {
                            if let Some(bench) = &mut this.models.bench {
                                bench.step = "Reading 500 tokens and writing 128".into();
                            }
                            cx.notify();
                            this.chats.slot = None;
                            this.running_server().map(|server| {
                                (
                                    runtime::measure_speed(&this.net, server, &cancel),
                                    server.on_processor(),
                                )
                            })
                        });
                        match measuring {
                            Ok(Some((_, true))) if on == RunOn::Auto => Err(
                                "the graphics card could not load it, so it ran on the processor."
                                    .into(),
                            ),
                            Ok(Some((measure, _))) => measure
                                .await
                                .map_err(|e| format!("the measurement failed: {e}.").into()),
                            _ => Err("the model was unloaded.".into()),
                        }
                    }
                };
                if cancel.is_cancelled() {
                    break;
                }
                trials.push(Trial { on, result });
            }
            let _ = this.update(cx, |this, cx| {
                this.models.bench = None;
                if !cancel.is_cancelled() {
                    this.models.measured.insert(id, trials);
                }
                this.stop_server(cx);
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
            .child(div().text_size(px(12.)).child("Speed"));
        match &self.models.bench {
            Some(bench) if bench.model_id == id => {
                return section
                    .child(secondary(&t, format!("{}…", bench.step)))
                    .child(div().flex().child(text_button(
                        ("speed-stop", id as u64),
                        Some("x"),
                        "Stop",
                        &t,
                        cx.listener(|this, _, _, cx| {
                            this.stop_measuring();
                            cx.notify();
                        }),
                    )))
                    .into_any_element();
            }
            _ => {}
        }
        let trials = self.models.measured.get(&id);
        if let Some(trials) = trials {
            for trial in trials {
                section = section.child(div().text_size(px(12.)).child(trial_text(trial)));
            }
        }
        let runs_on = self
            .usable_models()
            .find(|m| m.id == id)
            .map_or(RunOn::Auto, |m| {
                if self.cpu_only_for(m) {
                    RunOn::Processor
                } else {
                    RunOn::Auto
                }
            });
        let advice = trials.and_then(|trials| suggestion(trials, runs_on));
        let mut actions = div().flex().gap(px(8.));
        if let Some(on) = advice {
            let label = match on {
                RunOn::Processor => "Run on processor only: it writes faster here",
                RunOn::Auto => "Run on the graphics card: it writes faster here",
            };
            let own = self
                .usable_models()
                .find(|m| m.id == id)
                .map_or_else(Overrides::default, |m| m.overrides);
            actions = actions.child(text_button(
                ("speed-use", id as u64),
                Some("check"),
                label,
                &t,
                cx.listener(move |this, _, _, cx| {
                    this.set_model_overrides(
                        id,
                        Overrides {
                            run_on: Some(on),
                            ..own
                        },
                        cx,
                    );
                }),
            ));
        }
        let busy = self.models.bench.is_some();
        actions = actions.child(
            text_button(
                ("speed-start", id as u64),
                Some("gauge"),
                if trials.is_some() {
                    "Measure again"
                } else {
                    "Measure speed"
                },
                &t,
                cx.listener(move |this, _, _, cx| this.measure_speed(id, cx)),
            )
            .when(busy, |b| b.opacity(0.5)),
        );
        if trials.is_none() {
            section = section.child(secondary(
                &t,
                if !self.has_gpu && self.gpus.is_empty() {
                    "Loads the model and times a short reply. Takes up to a minute."
                } else {
                    "Loads the model on the graphics card, then on the processor, and times \
                     a short reply on each. Takes up to a minute."
                },
            ));
        }
        section.child(actions).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trial(on: RunOn, write: Option<f64>) -> Trial {
        Trial {
            on,
            result: write
                .map(|write| Speed { read: 100.0, write })
                .ok_or_else(|| "failed".into()),
        }
    }

    #[test]
    fn the_processor_is_suggested_only_when_clearly_faster() {
        let measured = |card, cpu| vec![trial(RunOn::Auto, card), trial(RunOn::Processor, cpu)];
        assert_eq!(
            suggestion(&measured(Some(10.0), Some(12.0)), RunOn::Auto),
            Some(RunOn::Processor)
        );
        assert_eq!(
            suggestion(&measured(Some(10.0), Some(11.0)), RunOn::Auto),
            None
        );
        assert_eq!(
            suggestion(&measured(Some(10.0), Some(12.0)), RunOn::Processor),
            None
        );
        assert_eq!(
            suggestion(&measured(Some(20.0), Some(12.0)), RunOn::Processor),
            Some(RunOn::Auto)
        );
        // A way that failed suggests nothing.
        assert_eq!(suggestion(&measured(None, Some(12.0)), RunOn::Auto), None);
        assert_eq!(
            suggestion(&[trial(RunOn::Processor, Some(5.0))], RunOn::Auto),
            None
        );
    }

    #[test]
    fn results_read_plainly() {
        assert_eq!(
            trial_text(&trial(RunOn::Auto, Some(35.4))),
            "Graphics card: reads 100 tok/s, writes 35 tok/s"
        );
        assert_eq!(
            trial_text(&trial(RunOn::Processor, None)),
            "Processor only: failed"
        );
    }
}
