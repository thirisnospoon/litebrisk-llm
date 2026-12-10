//! Whether each model fits this computer, from llama.cpp's planner (ADR 0004).

use std::path::PathBuf;

use domain::fit::{Assessment, Device, Estimate, Memory, Reason, Usage, Verdict, assess};
use gpui::{Context, Div, Hsla, ParentElement, SharedString, Styled, div, px, relative};

use super::{FileState, Row};
use crate::format;
use crate::runtime_page::RuntimeState;
use crate::shell::Shell;
use crate::theme::Theme;
use store::Model;

/// The context length estimates are made for: the conservative start a chat gets.
const DEFAULT_CONTEXT: u32 = 4096;

/// The context a chat on `model` runs with, which is also the one its fit is estimated for.
pub(crate) fn context(model: &Model) -> u32 {
    model.new.context_length.map_or(DEFAULT_CONTEXT, |n| {
        u32::try_from(n).map_or(DEFAULT_CONTEXT, |n| n.min(DEFAULT_CONTEXT))
    })
}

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
    /// Estimates the next model that has no estimate, one at a time, while My models is
    /// open. Each planner run takes about half a second of one core.
    pub(crate) fn estimate_next(&mut self, cx: &mut Context<Self>) {
        if self.models.estimating || !self.showing_models() {
            return;
        }
        let RuntimeState::Installed(runtime) = &self.runtime else {
            return;
        };
        let Some(row) = self
            .models
            .rows
            .iter_mut()
            .find(|r| matches!(r.fit, Fit::Pending) && r.file == FileState::Present)
        else {
            return;
        };
        row.fit = Fit::Checking;
        let id = row.model.id;
        let path = PathBuf::from(&row.model.new.path);
        let context = context(&row.model);
        let runtime = runtime.clone();
        self.models.estimating = true;
        let work = cx.background_executor().spawn(async move {
            let memory = platform::memory::system();
            (memory, runtime::estimate(&runtime, &path, context))
        });
        cx.spawn(async move |this, cx| {
            let (memory, estimate) = work.await;
            let _ = this.update(cx, |this, cx| {
                this.models.estimating = false;
                // The row may have been removed meanwhile.
                if let Some(row) = this.models.rows.iter_mut().find(|r| r.model.id == id) {
                    row.fit = match (memory, estimate) {
                        (Ok(m), Ok(estimate)) => {
                            let memory = Memory {
                                total: m.total,
                                available: m.available,
                            };
                            Fit::Known {
                                assessment: assess(&estimate, memory),
                                estimate,
                                memory,
                            }
                        }
                        (_, Err(error)) => {
                            Fit::Failed(format!("{}.", format::sentence(&error.to_string())).into())
                        }
                        (Err(error), _) => Fit::Failed(
                            format!("This computer's memory could not be read: {error}.").into(),
                        ),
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
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().flex_none().text_color(color).child(label))
        .child(
            div()
                .min_w_0()
                .text_size(px(12.))
                .text_color(t.text_muted)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(reason),
        )
}

fn reason(a: &Assessment, e: &Estimate) -> SharedString {
    let b = format::bytes;
    let ctx = format::tokens(e.context);
    match a.reason {
        Reason::Fits { needed, total } => format!(
            "Estimated: needs about {} of {} memory with a {ctx}-token context.",
            b(needed),
            b(total)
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

/// One line per memory pool. System memory gets a bar against what the computer has; the
/// pools are never added together.
fn usage_lines(e: &Estimate, memory: Memory, t: &Theme) -> Vec<Div> {
    e.devices
        .iter()
        .filter(|d| d.usage.total() > 0)
        .map(|d| match &d.device {
            Device::Host => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(bar(d.usage, memory.total, t))
                .child(small(t.text_muted, format!("Memory: {}", parts(d.usage)))),
            Device::Gpu(name) => small(
                t.text_muted,
                format!("Graphics card ({name}): {}", parts(d.usage)),
            ),
        })
        .collect()
}

fn parts(u: Usage) -> String {
    format!(
        "weights {}, context {}, overhead {}",
        format::bytes(u.weights),
        format::bytes(u.context),
        format::bytes(u.compute)
    )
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
