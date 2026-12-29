//! Whether each model fits this computer, from llama.cpp's planner (ADR 0004).

use std::path::PathBuf;

use domain::fit::{Assessment, Device, Estimate, Memory, Reason, Usage, Verdict, assess};
use gpui::{
    Context, Div, Hsla, InteractiveElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px, relative,
};

use super::{FileState, Row};
use store::Model;

use crate::format;
use crate::runtime_page::RuntimeState;
use crate::shell::Shell;
use crate::text::{decimal, tr};
use crate::theme::Theme;
use crate::widgets::tooltip;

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
        /// The helper planned with it and the bytes it adds, already in `estimate`
        /// (ADR 0020).
        helper: Option<(i64, u64)>,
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
        self.forget_remote_fits(cx);
        self.estimate_next(cx);
    }

    /// The helper model `id` was planned with, if it is still listed and present.
    pub(crate) fn planned_helper(&self, id: i64) -> Option<&Model> {
        let row = self.models.rows.iter().find(|r| r.model.id == id)?;
        let Fit::Known {
            helper: Some((helper, _)),
            ..
        } = &row.fit
        else {
            return None;
        };
        self.models
            .rows
            .iter()
            .find(|r| r.model.id == *helper && r.file == FileState::Present)
            .map(|r| &r.model)
    }

    /// What the planned helper of model `id` adds to its memory, in bytes.
    pub(crate) fn planned_helper_bytes(&self, id: i64) -> Option<u64> {
        let row = self.models.rows.iter().find(|r| r.model.id == id)?;
        match &row.fit {
            Fit::Known {
                helper: Some((_, bytes)),
                ..
            } => Some(*bytes),
            _ => None,
        }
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
        let Some(ix) = self
            .models
            .rows
            .iter()
            .position(|r| matches!(r.fit, Fit::Pending) && r.file == FileState::Present)
        else {
            return;
        };
        let Some(target) = self.helper_target(&self.models.rows[ix].model) else {
            return;
        };
        let helper_id = target
            .helper
            .as_ref()
            .and_then(|_| self.helper_for(&self.models.rows[ix].model))
            .map(|m| m.id);
        let row = &mut self.models.rows[ix];
        row.fit = Fit::Checking;
        let id = row.model.id;
        let path = PathBuf::from(&row.model.new.path);
        let generation = self.models.plan_generation;
        self.models.estimating = true;
        let work = cx
            .background_executor()
            .spawn(async move { runtime::plan_with_helper(&runtime, &path, target) });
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
                            helper: helper_id.zip(plan.helper),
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
                tr("? Unknown"),
                t.text_muted,
                tr(
                    "Known once llama.cpp, which runs models, is installed: open a chat to \
                     install it.",
                )
                .into(),
            ),
            (Fit::Pending | Fit::Checking, _) => {
                return Some(small(t.text_muted, tr("Checking whether it fits...")));
            }
            (Fit::Failed(message), _) => (tr("? Unknown"), t.text_muted, message.clone()),
            (
                Fit::Known {
                    estimate,
                    memory,
                    assessment,
                    ..
                },
                _,
            ) => {
                return Some(
                    fit_summary(
                        ("model-fit", row.model.id as u64),
                        estimate,
                        *memory,
                        assessment,
                        self.model_speed(row.model.id),
                        t,
                    )
                    .when_some(tight_now(assessment), |d, advice| {
                        d.child(small(t.text_muted, advice))
                    }),
                );
            }
        };
        Some(verdict_line(label, color, reason, t))
    }
}

/// The verdict, a memory bar per pool with the estimate against the room for models, and a
/// short line only when there is something to do about it. The breakdown into weights,
/// context and overhead is in each bar's tooltip. `id` tells the tooltips apart.
pub(crate) fn fit_summary(
    id: (&'static str, u64),
    estimate: &Estimate,
    memory: Memory,
    assessment: &Assessment,
    speed: Option<f64>,
    t: &Theme,
) -> Div {
    let (label, color) = verdict(assessment.verdict, t);
    let shown = pools(estimate, memory);
    let named = shown.len() > 1;
    let line = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(12.))
        .child(div().flex_none().text_color(color).child(label))
        .children(
            shown
                .into_iter()
                .enumerate()
                .map(|(i, (pool, usage, room))| {
                    div()
                        .id((id.0, id.1 * 4 + i as u64))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .when(named, |d| d.child(small(t.text_muted, pool)))
                        .child(bar(usage, room, t))
                        .child(small(
                            t.text_muted,
                            format!("\u{2248} {}", amount(usage.total(), room)),
                        ))
                        .tooltip(tooltip(breakdown(pool, usage, estimate), *t))
                }),
        )
        .when_some(speed, |d, speed| {
            d.child(small(
                t.text_muted,
                tr!("{speed} tok/s measured", speed = decimal(speed, 0)),
            ))
        });
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(line)
        .when_some(advice(assessment), |d, advice| {
            d.child(small(t.text_muted, advice))
        })
}

pub(crate) fn verdict(v: Verdict, t: &Theme) -> (&'static str, Hsla) {
    match v {
        Verdict::RunsWell => (tr("\u{2713} Runs well"), t.ok),
        Verdict::Reduced => (tr("! Runs with reduced settings"), t.warning),
        Verdict::WillNotFit => (tr("\u{00d7} Will not fit"), t.error),
        Verdict::Unknown => (tr("? Unknown"), t.text_muted),
    }
}

fn verdict_line(label: &'static str, color: Hsla, reason: SharedString, t: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(div().flex_none().text_color(color).child(label))
        .child(small(t.text_muted, reason))
}

/// Memory is short at this moment. It matters for a model that is about to be loaded, not
/// for one still to be downloaded.
fn tight_now(a: &Assessment) -> Option<String> {
    match a.reason {
        Reason::TightNow { available, .. } => Some(tr!(
            "Only {free} free now: close other programs before you load it.",
            free = format::bytes(available)
        )),
        _ => None,
    }
}

/// What to do, or what it costs, when it is not simply "fits"; nothing when it is.
fn advice(a: &Assessment) -> Option<String> {
    let b = format::bytes;
    match a.reason {
        Reason::Fits { .. } | Reason::OnGpu { .. } | Reason::TightNow { .. } => None,
        Reason::Split => Some(tr("Part of it runs on the processor, which is slower.").to_owned()),
        Reason::ShortContext { context } => Some(tr!(
            "Fits with a {context}-token context, so it keeps less of the chat in mind.",
            context = format::tokens(context)
        )),
        Reason::OverLimit { limit, .. } => Some(tr!(
            "More than the {limit} for models. Raise it in Settings > Models.",
            limit = b(limit)
        )),
        Reason::TooLarge { total, .. } => Some(tr!(
            "More than the {total} this computer has.",
            total = b(total)
        )),
        Reason::TooLargeEvenSplit => {
            Some(tr("Too large even with part of it on the processor.").to_owned())
        }
    }
}

/// The pools a model uses, with what it takes from each and the room there. A graphics
/// card that shares system memory is part of that one pool; a card with memory of its own
/// is a pool apart, never added to it.
fn pools(e: &Estimate, memory: Memory) -> Vec<(&'static str, Usage, u64)> {
    let sum = |usages: &mut dyn Iterator<Item = Usage>| {
        usages.fold(Usage::default(), |sum, u| Usage {
            weights: sum.weights.saturating_add(u.weights),
            context: sum.context.saturating_add(u.context),
            compute: sum.compute.saturating_add(u.compute),
        })
    };
    let Some(gpu_memory) = memory.discrete_gpu else {
        let label = if e.uses_gpu() {
            tr("Shared memory")
        } else {
            tr("Memory")
        };
        return vec![(
            label,
            sum(&mut e.devices.iter().map(|d| d.usage)),
            memory.limit,
        )];
    };
    let gpu = sum(&mut e
        .devices
        .iter()
        .filter(|d| matches!(d.device, Device::Gpu(_)))
        .map(|d| d.usage));
    let host = sum(&mut e
        .devices
        .iter()
        .filter(|d| d.device == Device::Host)
        .map(|d| d.usage));
    [
        (tr("Graphics card"), gpu, gpu_memory),
        (tr("Memory"), host, memory.limit),
    ]
    .into_iter()
    .filter(|(_, u, _)| u.total() > 0)
    .collect()
}

/// "4.6 / 24.0 GB", or both units when they differ.
fn amount(used: u64, room: u64) -> String {
    let (used, room) = (format::bytes(used), format::bytes(room));
    match (used.rsplit_once(' '), room.rsplit_once(' ')) {
        (Some((n, u1)), Some((_, u2))) if u1 == u2 => format!("{n} / {room}"),
        _ => format!("{used} / {room}"),
    }
}

fn breakdown(pool: &str, u: Usage, e: &Estimate) -> String {
    let parts = [
        (tr("Weights"), u.weights),
        (tr("Context"), u.context),
        (tr("Overhead"), u.compute),
    ]
    .into_iter()
    .filter(|(_, bytes)| *bytes > 0)
    .map(|(what, bytes)| format!("{what} {}", format::bytes(bytes)))
    .collect::<Vec<_>>()
    .join(", ");
    tr!(
        "{pool}, estimated: {parts}.\nFor a {context}-token context.",
        pool,
        parts,
        context = format::tokens(e.context)
    )
}

/// Weights, context and overhead as three shades of the accent over the pool's size. The
/// numbers beside it and in its tooltip carry the same information.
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
        .w(px(120.))
        .h(px(6.))
        .rounded(px(3.))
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
