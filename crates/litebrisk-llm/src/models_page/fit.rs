//! Whether each model fits this computer, from llama.cpp's planner (ADR 0004).

use std::path::PathBuf;

use domain::fit::{Assessment, Device, Estimate, Memory, Reason, Usage, Verdict, assess};
use gpui::{Context, Div, Hsla, ParentElement, SharedString, Styled, div, px, relative};

use super::{FileState, Row};
use crate::format;
use crate::runtime_page::RuntimeState;
use crate::shell::Shell;
use crate::theme::Theme;

/// The context a chat starts with when the planner could not say what fits.
pub(crate) const FALLBACK_CONTEXT: u32 = 4096;

impl Fit {
    /// How likely the model is to run, for picking a default: higher is better.
    pub(super) fn rank(&self) -> u8 {
        match self {
            Fit::Known { assessment, .. } => match assessment.verdict {
                Verdict::RunsWell => 4,
                Verdict::Reduced => 3,
                Verdict::Unknown => 2,
                Verdict::WillNotFit => 0,
            },
            Fit::Pending | Fit::Checking => 2,
            Fit::Failed(_) => 1,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) enum Fit {
    /// Not estimated yet.
    Pending,
    Checking,
    Known {
        estimate: Estimate,
        memory: Memory,
        assessment: Assessment,
    },
    Failed(SharedString),
}

impl Shell {
    /// Forgets every estimate, after a change to the settings or the runtime that plans
    /// differently, and starts estimating again.
    pub(crate) fn replan(&mut self, cx: &mut Context<Self>) {
        self.models.plan_generation += 1;
        for row in &mut self.models.rows {
            row.fit = Fit::Pending;
        }
        self.estimate_next(cx);
    }

    /// The context a chat on model `id` runs with: the one planned for it, if known.
    pub(crate) fn planned_context(&self, id: i64) -> Option<u32> {
        let row = self.models.rows.iter().find(|r| r.model.id == id)?;
        match &row.fit {
            Fit::Known { estimate, .. } => Some(estimate.context),
            _ => None,
        }
    }

    /// Estimates the next model that has no estimate, one at a time, while My models is
    /// open. Each plan takes four planner runs, about two seconds of one core.
    pub(crate) fn estimate_next(&mut self, cx: &mut Context<Self>) {
        if self.models.estimating || !self.showing_models() {
            return;
        }
        let RuntimeState::Installed(runtime) = &self.runtime else {
            return;
        };
        let runtime = runtime.clone();
        let Some(memory) = self.model_memory() else {
            return;
        };
        let Some(ix) = self
            .models
            .rows
            .iter()
            .position(|r| matches!(r.fit, Fit::Pending) && r.file == FileState::Present)
        else {
            return;
        };
        let target = self.plan_target(&self.models.rows[ix].model, memory);
        let row = &mut self.models.rows[ix];
        row.fit = Fit::Checking;
        let id = row.model.id;
        let path = PathBuf::from(&row.model.new.path);
        let generation = self.models.plan_generation;
        self.models.estimating = true;
        let work = cx
            .background_executor()
            .spawn(async move { runtime::plan(&runtime, &path, target) });
        cx.spawn(async move |this, cx| {
            let planned = work.await;
            let _ = this.update(cx, |this, cx| {
                this.models.estimating = false;
                // Settings changed meanwhile: this plan answers an old question.
                if this.models.plan_generation != generation {
                    this.estimate_next(cx);
                    return;
                }
                if let Ok(plan) = &planned
                    && !plan.gpus.is_empty()
                {
                    this.gpus.clone_from(&plan.gpus);
                }
                // The row may have been removed meanwhile.
                if let Some(row) = this.models.rows.iter_mut().find(|r| r.model.id == id) {
                    row.fit = match planned {
                        Ok(plan) => Fit::Known {
                            assessment: assess(&plan.estimate, plan.memory),
                            estimate: plan.estimate,
                            memory: plan.memory,
                        },
                        Err(error) => {
                            Fit::Failed(format!("{}.", format::sentence(&error.to_string())).into())
                        }
                    };
                }
                cx.notify();
                this.estimate_next(cx);
            });
        })
        .detach();
    }

    /// The short verdict for model `id`, once it is known.
    pub(crate) fn fit_label(&self, id: i64) -> Option<(&'static str, Hsla)> {
        let row = self.models.rows.iter().find(|r| r.model.id == id)?;
        match &row.fit {
            Fit::Known { assessment, .. } => Some(verdict(assessment.verdict, &self.theme)),
            _ => None,
        }
    }

    /// The verdict line and the memory bar under a model, if there is anything to show.
    pub(super) fn fit_view(&self, row: &Row) -> Option<Div> {
        let t = &self.theme;
        if row.file != FileState::Present {
            return None;
        }
        let (label, color, reason) = match (&row.fit, &self.runtime) {
            (_, RuntimeState::Checking) => return None,
            (Fit::Pending, RuntimeState::Missing { .. } | RuntimeState::Installing { .. }) => (
                "? Unknown",
                t.text_muted,
                "Install the runtime in Settings > Runtime to see whether this model fits.".into(),
            ),
            (Fit::Pending | Fit::Checking, _) => {
                return Some(small(t.text_muted, "Checking whether it fits..."));
            }
            (Fit::Failed(message), _) => ("? Unknown", t.text_muted, message.clone()),
            (
                Fit::Known {
                    estimate,
                    memory,
                    assessment,
                },
                _,
            ) => {
                return Some(fit_summary(estimate, *memory, assessment, t));
            }
        };
        Some(verdict_line(label, color, reason, t))
    }
}

/// The verdict line and one memory line per pool.
pub(crate) fn fit_summary(
    estimate: &Estimate,
    memory: Memory,
    assessment: &Assessment,
    t: &Theme,
) -> Div {
    let (label, color) = verdict(assessment.verdict, t);
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(verdict_line(label, color, reason(assessment, estimate), t))
        .children(usage_lines(estimate, memory, t))
}

pub(crate) fn verdict(v: Verdict, t: &Theme) -> (&'static str, Hsla) {
    match v {
        Verdict::RunsWell => ("\u{2713} Runs well", t.ok),
        Verdict::Reduced => ("! Runs with reduced settings", t.warning),
        Verdict::WillNotFit => ("\u{00d7} Will not fit", t.error),
        Verdict::Unknown => ("? Unknown", t.text_muted),
    }
}

fn verdict_line(label: &'static str, color: Hsla, reason: SharedString, t: &Theme) -> Div {
    // The reason wraps: it is the one line that says why, and its end is often the advice.
    div()
        .flex()
        .items_start()
        .gap(px(8.))
        .child(div().flex_none().text_color(color).child(label))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pt(px(2.))
                .text_size(px(12.))
                .text_color(t.text_muted)
                .child(reason),
        )
}

fn reason(a: &Assessment, e: &Estimate) -> SharedString {
    let b = format::bytes;
    let ctx = format::tokens(e.context);
    match a.reason {
        Reason::Fits { needed, limit } => format!(
            "Estimated: needs about {} of the {} for models, with a {ctx}-token context.",
            b(needed),
            b(limit)
        ),
        Reason::OnGpu { needed } => format!(
            "Estimated: runs on the graphics card and needs about {} of its memory with a \
             {ctx}-token context.",
            b(needed)
        ),
        Reason::TightNow { needed, available } => format!(
            "Estimated: needs about {} with a {ctx}-token context, and {} is free now. Close \
             other programs before you load it.",
            b(needed),
            b(available)
        ),
        Reason::Split => "Estimated: only part fits on the graphics card; the rest runs on the \
                          processor, which is slower."
            .to_owned(),
        Reason::ShortContext { context } => format!(
            "Estimated: fits with a {}-token context instead of {}, so it keeps less of the \
             chat in mind.",
            format::tokens(context),
            format::tokens(e.wanted)
        ),
        Reason::OverLimit { needed, limit } => format!(
            "Estimated: needs about {}, more than the {} for models. Raise it in Settings > \
             Models.",
            b(needed),
            b(limit)
        ),
        Reason::TooLarge { needed, total } => format!(
            "Estimated: needs about {} with a {ctx}-token context; this computer has {} of \
             memory.",
            b(needed),
            b(total)
        ),
        Reason::TooLargeEvenSplit => "Estimated: too large for the graphics card's memory, even \
                                      with part of it on the processor."
            .to_owned(),
    }
    .into()
}

/// One line per memory pool, with a bar against the memory for models. A graphics card
/// that shares system memory is part of that pool, so it is one line; a card with memory of
/// its own is a pool apart, never added to it.
fn usage_lines(e: &Estimate, memory: Memory, t: &Theme) -> Vec<Div> {
    if memory.discrete_gpu.is_none() {
        let all = e.devices.iter().fold(Usage::default(), |sum, d| Usage {
            weights: sum.weights.saturating_add(d.usage.weights),
            context: sum.context.saturating_add(d.usage.context),
            compute: sum.compute.saturating_add(d.usage.compute),
        });
        let label = if e.uses_gpu() {
            "Memory, shared with the graphics card"
        } else {
            "Memory"
        };
        return vec![
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(bar(all, memory.limit, t))
                .child(small(t.text_muted, format!("{label}: {}", parts(all)))),
        ];
    }
    e.devices
        .iter()
        .filter(|d| d.usage.total() > 0)
        .map(|d| match &d.device {
            Device::Host => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(bar(d.usage, memory.limit, t))
                .child(small(t.text_muted, format!("Memory: {}", parts(d.usage)))),
            Device::Gpu(name) => small(
                t.text_muted,
                format!("Graphics card ({name}): {}", parts(d.usage)),
            ),
        })
        .collect()
}

fn parts(u: Usage) -> String {
    [
        ("weights", u.weights),
        ("context", u.context),
        ("overhead", u.compute),
    ]
    .into_iter()
    .filter(|(_, bytes)| *bytes > 0)
    .map(|(what, bytes)| format!("{what} {}", format::bytes(bytes)))
    .collect::<Vec<_>>()
    .join(", ")
}

/// Weights, context and overhead as three shades of the accent over the pool's size. The
/// numbers beside it carry the same information, so the shades are not the only cue.
fn bar(u: Usage, capacity: u64, t: &Theme) -> Div {
    let scale = capacity.max(u.total()).max(1) as f32;
    let segment = |bytes: u64, alpha: f32| {
        div()
            .h_full()
            .w(relative(bytes as f32 / scale))
            .bg(t.fill.opacity(alpha))
    };
    div()
        .flex_none()
        .w(px(200.))
        .h(px(8.))
        .rounded(px(4.))
        .overflow_hidden()
        .flex()
        .bg(t.press)
        .child(segment(u.weights, 1.))
        .child(segment(u.context, 0.6))
        .child(segment(u.compute, 0.35))
}

fn small(color: Hsla, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(color)
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(text.into())
}
