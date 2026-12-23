//! A model's own settings: the context length and where it runs, when they should differ
//! from Settings > Models for this model.

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder, px,
};
use store::{Overrides, RunOn};

use runtime::PICKS;

use super::fit::Fit;
use crate::format;
use crate::model_settings::CONTEXTS;
use crate::picks::Wanted;
use crate::shell::{Shell, secondary};
use crate::text::tr;
use crate::widgets::{segment, segments, text_button};

/// Qwen3 0.6B, offered as a helper for larger models with its tokenizer.
const HELPER_PICK: usize = 0;
/// Its tokenizer, as read from its header (`gguf::Header::vocab`).
const HELPER_PICK_VOCAB: &str = "gpt2/qwen2/151936/151387/151643/151645";

fn context_label(tokens: Option<u32>) -> String {
    CONTEXTS.iter().find(|(t, _)| *t == tokens).map_or_else(
        || {
            tokens.map_or_else(
                || tr("Automatic").to_owned(),
                |n| tr!("{count} tokens", count = n),
            )
        },
        |(_, label)| tr(label).to_owned(),
    )
}

fn run_on_label(run_on: RunOn) -> &'static str {
    match run_on {
        RunOn::Auto => tr("Automatic"),
        RunOn::Processor => tr("Processor only"),
    }
}

/// What the model sets for itself, for its row: "Own settings: 4K, processor only".
pub(super) fn summary(own: Overrides) -> Option<String> {
    let parts: Vec<String> = [
        own.context_tokens
            .map(|c| tr!("{context} context", context = context_label(c))),
        own.run_on.map(|r| run_on_label(r).to_lowercase()),
        own.helper_off.then(|| tr("no helper").to_owned()),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| tr!("Own settings: {settings}", settings = parts.join(", ")))
}

impl Shell {
    pub(super) fn toggle_tuning(&mut self, id: i64, cx: &mut Context<Self>) {
        self.models.tuning = (self.models.tuning != Some(id)).then_some(id);
        if self.models.tuning == Some(id) {
            self.models.by_hand = self
                .listed_model(id)
                .is_some_and(|m| !m.overrides.is_empty());
            self.load_speed_runs(id, cx);
        }
        cx.notify();
    }

    /// Keeps what model `id` runs with apart from the app's settings, and plans it anew.
    pub(crate) fn set_model_overrides(
        &mut self,
        id: i64,
        overrides: Overrides,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.models.rows.iter_mut().find(|r| r.model.id == id) else {
            return;
        };
        if row.model.overrides == overrides {
            return;
        }
        row.model.overrides = overrides;
        // Only this model plans differently. A plan in flight is dropped by the new
        // generation when it returns, so its row is asked again too.
        self.models.plan_generation += 1;
        for row in &mut self.models.rows {
            if row.model.id == id || matches!(row.fit, Fit::Checking) {
                row.fit = Fit::Pending;
            }
        }
        let saved = self.db.set_model_overrides(id, overrides);
        cx.spawn(async move |this, cx| {
            if let Err(error) = saved.await {
                let _ = this.update(cx, |this, cx| {
                    this.models.messages.push(
                        tr!("The model's settings could not be saved: {error}.", error).into(),
                    );
                    cx.notify();
                });
            }
        })
        .detach();
        self.estimate_next(cx);
        cx.notify();
    }

    /// What the helper does for model `id`, or why it has none (ADR 0020), with the
    /// download of Qwen3 0.6B where that would give it one.
    fn helper_note(&self, id: i64, own: Overrides, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let Some(model) = self.listed_model(id) else {
            return div().into_any_element();
        };
        let line = |text: String| secondary(&t, text).into_any_element();
        if own.helper_off {
            return line(tr("Off: this model writes alone.").into());
        }
        if self.projector(id).is_some() {
            return line(tr("Models that read images run without a helper.").into());
        }
        let dropped = if self.chats.helper_dropped == Some(id) {
            tr(" The helper could not be loaded with it, so it runs alone until the app restarts.")
        } else {
            ""
        };
        if let Some(helper) = self.helper_for(model) {
            let name = helper.display_name();
            let text = match (self.planned_helper_bytes(id), self.planned_context(id)) {
                (Some(bytes), _) => tr!(
                    "{name} guesses the next words and this model checks them: the same answers, \
                     written faster. It adds {size} to the memory above.{dropped}",
                    name,
                    size = format::bytes(bytes),
                    dropped
                ),
                (None, Some(_)) => tr!(
                    "{name} could help it write faster, but there is not enough memory for both \
                     at this context.{dropped}",
                    name,
                    dropped
                ),
                (None, None) => tr!("{name} helps it write faster.{dropped}", name, dropped),
            };
            return line(text);
        }
        let small = &PICKS[HELPER_PICK];
        let offer = model.new.vocab.as_deref() == Some(HELPER_PICK_VOCAB)
            && model.new.size_bytes >= small.size.saturating_mul(5)
            && self.source_listed(&small.source()).is_none();
        if !offer {
            return line(
                tr(
                    "No helper: it takes a much smaller model of the same family, and none of \
                     yours is one.",
                )
                .into(),
            );
        }
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().flex_1().child(secondary(
                &t,
                tr!(
                    "{name} ({size}) can help this model write faster: it guesses the next words \
                     and this model checks them.",
                    name = small.name,
                    size = format::bytes(small.size)
                ),
            )))
            .child(self.download_action(&Wanted::Pick(HELPER_PICK), id as u64, false, &t, cx))
            .into_any_element()
    }

    pub(super) fn tuning_panel(
        &self,
        id: i64,
        own: Overrides,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.theme;
        let pick = |key: &'static str,
                    ix: usize,
                    label: &str,
                    chosen: bool,
                    to: Overrides,
                    cx: &mut Context<Self>| {
            segment(
                (key, (id as u64) << 8 | ix as u64),
                label,
                chosen,
                &t,
                cx.listener(move |this, _, _, cx| this.set_model_overrides(id, to, cx)),
            )
        };

        let app_context = tr!(
            "Same as app ({value})",
            value = context_label(self.settings.context_tokens)
        );
        let mut contexts = segments(&t).child(pick(
            "ctx",
            0,
            &app_context,
            own.context_tokens.is_none(),
            Overrides {
                context_tokens: None,
                ..own
            },
            cx,
        ));
        for (ix, (tokens, label)) in CONTEXTS.iter().enumerate() {
            contexts = contexts.child(pick(
                "ctx",
                ix + 1,
                tr(label),
                own.context_tokens == Some(*tokens),
                Overrides {
                    context_tokens: Some(*tokens),
                    ..own
                },
                cx,
            ));
        }

        let app_run_on = tr!(
            "Same as app ({value})",
            value = run_on_label(self.settings.run_on)
        );
        let mut run_on = segments(&t).child(pick(
            "run",
            0,
            &app_run_on,
            own.run_on.is_none(),
            Overrides {
                run_on: None,
                ..own
            },
            cx,
        ));
        for (ix, value) in [RunOn::Auto, RunOn::Processor].into_iter().enumerate() {
            run_on = run_on.child(pick(
                "run",
                ix + 1,
                run_on_label(value),
                own.run_on == Some(value),
                Overrides {
                    run_on: Some(value),
                    ..own
                },
                cx,
            ));
        }

        let mut helper = segments(&t);
        for (ix, (label, off)) in [(tr("Automatic"), false), (tr("Off"), true)]
            .into_iter()
            .enumerate()
        {
            helper = helper.child(pick(
                "helper",
                ix,
                label,
                own.helper_off == off,
                Overrides {
                    helper_off: off,
                    ..own
                },
                cx,
            ));
        }

        let by_hand = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_size(px(12.)).child(tr("Context")))
            .child(div().flex().flex_wrap().child(contexts))
            .child(div().text_size(px(12.)).child(tr("Run on")))
            .child(div().flex().flex_wrap().child(run_on))
            .child(div().text_size(px(12.)).child(tr("Helper model")))
            .child(div().flex().flex_wrap().child(helper))
            .child(self.helper_note(id, own, cx))
            .child(secondary(
                &t,
                tr(
                    "Only this model. Changes apply the next time it loads; the memory bar above \
                     shows the new estimate.",
                ),
            ))
            .when(!own.is_empty(), |d| {
                d.child(div().flex().child(text_button(
                    ("tune-reset", id as u64),
                    Some("rotate-ccw"),
                    tr("Use the app's settings"),
                    &t,
                    cx.listener(move |this, _, _, cx| {
                        this.set_model_overrides(id, Overrides::default(), cx)
                    }),
                )))
            });
        let open = self.models.by_hand;
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(4.))
            .child(self.speed_section(id, cx))
            .child(div().flex().child(text_button(
                ("tune-by-hand", id as u64),
                Some(if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                }),
                tr("Set by hand"),
                &t,
                cx.listener(|this, _, _, cx| {
                    this.models.by_hand = !this.models.by_hand;
                    cx.notify();
                }),
            )))
            .when(open, |d| d.child(by_hand))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_offered_is_qwen3_0_6b() {
        assert_eq!(PICKS[HELPER_PICK].name, "Qwen3 0.6B");
    }

    #[test]
    fn context_labels_name_the_choices() {
        assert_eq!(context_label(None), "Automatic");
        assert_eq!(context_label(Some(8192)), "8K");
        assert_eq!(context_label(Some(5000)), "5000 tokens");
    }

    #[test]
    fn a_summary_appears_only_for_own_settings() {
        assert_eq!(summary(Overrides::default()), None);
        let own = Overrides {
            context_tokens: Some(Some(4096)),
            run_on: Some(RunOn::Processor),
            helper_off: false,
        };
        assert_eq!(
            summary(own).as_deref(),
            Some("Own settings: 4K context, processor only")
        );
        let own = Overrides {
            helper_off: true,
            ..Overrides::default()
        };
        assert_eq!(summary(own).as_deref(), Some("Own settings: no helper"));
    }
}
