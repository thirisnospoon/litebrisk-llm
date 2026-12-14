//! A model's own settings: the context length and where it runs, when they should differ
//! from Settings > Models for this model.

use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div, px};
use store::{Overrides, RunOn};

use super::fit::Fit;
use crate::model_settings::CONTEXTS;
use crate::shell::{Shell, secondary};
use crate::widgets::{segment, segments, text_button};

fn context_label(tokens: Option<u32>) -> String {
    CONTEXTS.iter().find(|(t, _)| *t == tokens).map_or_else(
        || tokens.map_or_else(|| "Automatic".to_owned(), |n| format!("{} tokens", n)),
        |(_, label)| (*label).to_owned(),
    )
}

fn run_on_label(run_on: RunOn) -> &'static str {
    match run_on {
        RunOn::Auto => "Automatic",
        RunOn::Processor => "Processor only",
    }
}

/// What the model sets for itself, for its row: "Own settings: 4K, processor only".
pub(super) fn summary(own: Overrides) -> Option<String> {
    let parts: Vec<String> = [
        own.context_tokens
            .map(|c| format!("{} context", context_label(c))),
        own.run_on.map(|r| run_on_label(r).to_lowercase()),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| format!("Own settings: {}", parts.join(", ")))
}

impl Shell {
    pub(super) fn toggle_tuning(&mut self, id: i64, cx: &mut Context<Self>) {
        self.models.tuning = (self.models.tuning != Some(id)).then_some(id);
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
                    this.models
                        .messages
                        .push(format!("The model's settings could not be saved: {error}.").into());
                    cx.notify();
                });
            }
        })
        .detach();
        self.estimate_next(cx);
        cx.notify();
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

        let app_context = format!(
            "Same as app ({})",
            context_label(self.settings.context_tokens)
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
                label,
                own.context_tokens == Some(*tokens),
                Overrides {
                    context_tokens: Some(*tokens),
                    ..own
                },
                cx,
            ));
        }

        let app_run_on = format!("Same as app ({})", run_on_label(self.settings.run_on));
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

        let mut panel = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(4.))
            .child(div().text_size(px(12.)).child("Context"))
            .child(div().flex().flex_wrap().child(contexts))
            .child(div().text_size(px(12.)).child("Run on"))
            .child(div().flex().flex_wrap().child(run_on))
            .child(secondary(
                &t,
                "Only this model. Changes apply the next time it loads; the memory bar above \
                 shows the new estimate.",
            ));
        panel = panel.child(self.speed_section(id, cx));
        if !own.is_empty() {
            panel = panel.child(div().flex().child(text_button(
                ("tune-reset", id as u64),
                Some("rotate-ccw"),
                "Use the app's settings",
                &t,
                cx.listener(move |this, _, _, cx| {
                    this.set_model_overrides(id, Overrides::default(), cx)
                }),
            )));
        }
        panel.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        };
        assert_eq!(
            summary(own).as_deref(),
            Some("Own settings: 4K context, processor only")
        );
    }
}
