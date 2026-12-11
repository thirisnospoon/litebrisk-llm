//! Settings > Models: where models run, how much memory they may use and how long a
//! context they get (ADR 0009).

use domain::fit::{AUTO_CONTEXT, ContextChoice, Memory, default_limit};
use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div, px};
use platform::memory::SystemMemory;
use runtime::{Gpu, Target, VULKAN};
use store::{Model, RunOn, Settings};

use crate::format;
use crate::runtime_page::RuntimeState;
use crate::shell::{Shell, secondary, title};
use crate::widgets::{ButtonKind, button, segment};

const GIB: u64 = 1 << 30;
/// Below this no model in the picks runs with a useful context.
const MIN_LIMIT_GB: u32 = 2;
const CONTEXTS: [(Option<u32>, &str); 6] = [
    (None, "Automatic"),
    (Some(4096), "4K"),
    (Some(8192), "8K"),
    (Some(16_384), "16K"),
    (Some(32_768), "32K"),
    (Some(65_536), "64K"),
];

/// What models may use, from the settings, the memory Windows reports and the graphics
/// cards the planner found.
pub(crate) fn memory_for(settings: &Settings, system: SystemMemory, gpus: &[Gpu]) -> Memory {
    let total = system.total;
    let limit = settings.memory_limit_gb.map_or_else(
        || default_limit(total),
        |gb| (u64::from(gb) * GIB).clamp(GIB, total.max(GIB)),
    );
    let own = if settings.run_on == RunOn::Processor {
        0
    } else {
        gpus.iter()
            .filter(|g| !g.shared)
            .fold(0u64, |sum, g| sum.saturating_add(g.free))
    };
    Memory {
        total,
        available: system.available,
        limit,
        discrete_gpu: (own > 0).then_some(own),
    }
}

pub(crate) fn context_choice(settings: &Settings) -> ContextChoice {
    settings
        .context_tokens
        .map_or(ContextChoice::Auto, ContextChoice::Tokens)
}

fn whole_gb(bytes: u64) -> u32 {
    u32::try_from(bytes / GIB).unwrap_or(u32::MAX)
}

impl Shell {
    /// This computer's memory and the part models may use; `None` if Windows would not say.
    pub(crate) fn model_memory(&self) -> Option<Memory> {
        platform::memory::system()
            .ok()
            .map(|system| memory_for(&self.settings, system, &self.gpus))
    }

    pub(crate) fn cpu_only(&self) -> bool {
        self.settings.run_on == RunOn::Processor
    }

    /// What to plan `model` for under the current settings.
    pub(crate) fn plan_target(&self, model: &Model, memory: Memory) -> Target {
        let model_max = model.new.context_length.and_then(|n| u32::try_from(n).ok());
        Target {
            wanted: context_choice(&self.settings).wanted(model_max),
            memory,
            cpu_only: self.cpu_only(),
        }
    }

    fn model_settings_changed(&mut self, cx: &mut Context<Self>) {
        self.save_settings(cx);
        self.replan(cx);
        cx.notify();
    }

    fn set_run_on(&mut self, run_on: RunOn, cx: &mut Context<Self>) {
        if self.settings.run_on != run_on {
            self.settings.run_on = run_on;
            self.model_settings_changed(cx);
        }
    }

    fn set_memory_limit(&mut self, gb: Option<u32>, cx: &mut Context<Self>) {
        if self.settings.memory_limit_gb != gb {
            self.settings.memory_limit_gb = gb;
            self.model_settings_changed(cx);
        }
    }

    fn set_context(&mut self, tokens: Option<u32>, cx: &mut Context<Self>) {
        if self.settings.context_tokens != tokens {
            self.settings.context_tokens = tokens;
            self.model_settings_changed(cx);
        }
    }

    pub(crate) fn models_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        let group = || {
            div()
                .flex()
                .gap(px(2.))
                .p(px(2.))
                .rounded(px(8.))
                .border_1()
                .border_color(t.divider)
        };
        let run_on = |id: &'static str, label: &str, value: RunOn, cx: &mut Context<Self>| {
            segment(
                id,
                label,
                self.settings.run_on == value,
                t,
                cx.listener(move |this, _, _, cx| this.set_run_on(value, cx)),
            )
        };

        let mut page = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(title("Models"))
            .child(div().pt(px(8.)).child("Run models on"))
            .child(
                div().flex().child(
                    group()
                        .child(run_on("run-auto", "Automatic", RunOn::Auto, cx))
                        .child(run_on("run-cpu", "Processor only", RunOn::Processor, cx)),
                ),
            )
            .child(secondary(t, self.run_on_note()));
        if self.gpu_support_missing() && !self.settings.work_offline {
            page = page.child(div().flex().child(button(
                "install-gpu",
                format!(
                    "Install graphics card support ({})",
                    format::bytes(VULKAN.size)
                ),
                ButtonKind::Secondary,
                t,
                cx.listener(|this, _, _, cx| this.install_runtime(cx)),
            )));
        }

        let memory = self.model_memory();
        let default_gb = memory.map_or(0, |m| whole_gb(default_limit(m.total)));
        let total_gb = memory.map_or(0, |m| whole_gb(m.total));
        let custom = self.settings.memory_limit_gb;
        page = page
            .child(div().pt(px(16.)).child("Memory for models"))
            .child(
                div().flex().items_center().gap(px(12.)).child(
                    group()
                        .child(segment(
                            "limit-auto",
                            &format!(
                                "Automatic ({})",
                                format::bytes(memory.map_or(0, |m| default_limit(m.total)))
                            ),
                            custom.is_none(),
                            t,
                            cx.listener(|this, _, _, cx| this.set_memory_limit(None, cx)),
                        ))
                        .child(segment(
                            "limit-custom",
                            "Custom",
                            custom.is_some(),
                            t,
                            cx.listener(move |this, _, _, cx| {
                                if this.settings.memory_limit_gb.is_none() {
                                    this.set_memory_limit(Some(default_gb.max(MIN_LIMIT_GB)), cx);
                                }
                            }),
                        )),
                ),
            );
        if let Some(gb) = custom {
            let lower = gb.saturating_sub(1).max(MIN_LIMIT_GB);
            let higher = (gb + 1).min(total_gb.max(MIN_LIMIT_GB));
            page = page.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(button(
                        "limit-less",
                        "\u{2212}",
                        ButtonKind::Secondary,
                        t,
                        cx.listener(move |this, _, _, cx| this.set_memory_limit(Some(lower), cx)),
                    ))
                    .child(
                        div()
                            .min_w(px(56.))
                            .flex()
                            .justify_center()
                            .child(SharedString::from(format!("{gb} GB"))),
                    )
                    .child(button(
                        "limit-more",
                        "+",
                        ButtonKind::Secondary,
                        t,
                        cx.listener(move |this, _, _, cx| this.set_memory_limit(Some(higher), cx)),
                    )),
            );
        }
        if let Some(m) = memory {
            page = page.child(secondary(t, self.limit_note(m)));
        }

        let context =
            |id: &'static str, label: &str, value: Option<u32>, cx: &mut Context<Self>| {
                segment(
                    id,
                    label,
                    self.settings.context_tokens == value,
                    t,
                    cx.listener(move |this, _, _, cx| this.set_context(value, cx)),
                )
            };
        let mut contexts = group();
        for (i, (value, label)) in CONTEXTS.into_iter().enumerate() {
            contexts = contexts.child(context(CONTEXT_IDS[i], label, value, cx));
        }
        page.child(div().pt(px(16.)).child("Context length"))
            .child(div().flex().child(contexts))
            .child(secondary(
                t,
                SharedString::from(format!(
                    "How much of the chat the model keeps in mind. Automatic takes the longest \
                     that fits the memory for models, up to {}K tokens. Longer takes more \
                     memory; a model never gets more than it was trained for.",
                    AUTO_CONTEXT / 1024
                )),
            ))
            .child(secondary(t, "Changes apply the next time a model loads."))
            .into_any_element()
    }

    /// Whether this computer has a graphics card the installed runtime cannot use.
    pub(crate) fn gpu_support_missing(&self) -> bool {
        self.has_gpu
            && matches!(&self.runtime, RuntimeState::Installed(dir) if !dir.ends_with(VULKAN.dir_name()))
    }

    fn run_on_note(&self) -> SharedString {
        if self.cpu_only() {
            return "Models run on the processor only. Slower, and the graphics card stays free \
                    for other programs."
                .into();
        }
        let cards: Vec<&str> = self.gpus.iter().map(|g| g.name.as_str()).collect();
        if let Some(gpu) = self.gpus.first() {
            let how = if gpu.shared {
                "which shares this computer's memory"
            } else {
                "with memory of its own"
            };
            return format!(
                "Automatic uses {} ({how}) and the processor for what does not fit on it.",
                cards.join(" and ")
            )
            .into();
        }
        if self.gpu_support_missing() && !self.settings.work_offline {
            return "This computer has a graphics card, but the installed runtime is for the \
                    processor only."
                .into();
        }
        if !self.has_gpu {
            return "No graphics card was found, so models run on the processor.".into();
        }
        "Automatic uses the graphics card when the runtime can, and the processor otherwise.".into()
    }

    fn limit_note(&self, m: Memory) -> SharedString {
        let left = m.total.saturating_sub(m.limit);
        let mut note = format!(
            "Models may use {} of this computer's {}, which leaves {} for Windows and other \
             programs.",
            format::bytes(m.limit),
            format::bytes(m.total),
            format::bytes(left)
        );
        if !self.cpu_only() && self.gpus.iter().any(|g| g.shared) {
            note.push_str(
                " The graphics card borrows from the same memory, so this covers it too.",
            );
        } else if m.discrete_gpu.is_some() {
            note.push_str(" The graphics card's own memory comes on top.");
        }
        note.into()
    }
}

const CONTEXT_IDS: [&str; 6] = [
    "ctx-auto", "ctx-4k", "ctx-8k", "ctx-16k", "ctx-32k", "ctx-64k",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu(shared: bool, free_gb: u64) -> Gpu {
        Gpu {
            device: "Vulkan0".into(),
            name: "Card".into(),
            shared,
            free: free_gb * GIB,
        }
    }

    const LAPTOP: SystemMemory = SystemMemory {
        total: 28 * GIB,
        available: 20 * GIB,
    };

    #[test]
    fn the_limit_follows_the_setting() {
        let mut s = Settings::default();
        assert_eq!(memory_for(&s, LAPTOP, &[]).limit, 21 * GIB);
        s.memory_limit_gb = Some(12);
        assert_eq!(memory_for(&s, LAPTOP, &[]).limit, 12 * GIB);
        // Never more than the computer has, never less than 1 GB.
        s.memory_limit_gb = Some(500);
        assert_eq!(memory_for(&s, LAPTOP, &[]).limit, 28 * GIB);
        s.memory_limit_gb = Some(0);
        assert_eq!(memory_for(&s, LAPTOP, &[]).limit, GIB);
    }

    #[test]
    fn only_a_card_with_its_own_memory_adds_room() {
        let s = Settings::default();
        assert_eq!(memory_for(&s, LAPTOP, &[gpu(true, 17)]).discrete_gpu, None);
        assert_eq!(
            memory_for(&s, LAPTOP, &[gpu(false, 11)]).discrete_gpu,
            Some(11 * GIB)
        );
        let mut cpu = Settings::default();
        cpu.run_on = RunOn::Processor;
        assert_eq!(
            memory_for(&cpu, LAPTOP, &[gpu(false, 11)]).discrete_gpu,
            None
        );
    }

    #[test]
    fn every_context_choice_has_an_id() {
        assert_eq!(CONTEXTS.len(), CONTEXT_IDS.len());
        assert_eq!(context_choice(&Settings::default()), ContextChoice::Auto);
    }
}
