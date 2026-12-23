//! The Hugging Face token for gated models (docs/adr/0013-hugging-face-token.md): kept in
//! Credential Manager, checked with Hugging Face before it is kept, and handed to `net`,
//! which sends it to huggingface.co only.

use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, ParentElement, SharedString, Styled,
    Subscription, div, px,
};
use hub::HubError;
use net::{Cancel, FetchError};

use crate::format;
use crate::shell::{Shell, secondary, title};
use crate::text::tr;
use crate::text_area::{Submitted, TextArea};
use crate::theme::Theme;
use crate::widgets::{ButtonKind, button, unavailable};

/// The generic credential the token is kept under.
const TOKEN_TARGET: &str = "Litebrisk LLM/Hugging Face token";
/// Hugging Face tokens are about 40 characters; anything far past that was not one.
const MAX_TOKEN: usize = 512;
const TOKENS_PAGE: &str = "https://huggingface.co/settings/tokens";

pub(crate) struct HfAccount {
    pub(crate) field: Entity<TextArea>,
    checking: bool,
    problem: Option<SharedString>,
    /// Bumped by every Save and Remove, so a late answer to an earlier one is dropped.
    generation: u64,
    cancel: Cancel,
    _submitted: Subscription,
}

impl HfAccount {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Shell>) -> Self {
        let field = cx.new(|cx| TextArea::new("hf_\u{2026}".into(), theme, cx));
        let submitted = cx.subscribe(&field, |this, _, _: &Submitted, cx| this.save_hf_token(cx));
        Self {
            field,
            checking: false,
            problem: None,
            generation: 0,
            cancel: Cancel::new(),
            _submitted: submitted,
        }
    }
}

/// What a token must look like before it is sent anywhere.
fn token_shape_ok(token: &str) -> bool {
    (8..=MAX_TOKEN).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic())
}

impl Shell {
    /// At start: the token from Credential Manager, if there is one, goes to `net`.
    pub(crate) fn hf_at_start(&mut self, cx: &mut Context<Self>) {
        let read = cx
            .background_executor()
            .spawn(async { platform::credential::read(TOKEN_TARGET) });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                match read {
                    Ok(Some(bytes)) => match String::from_utf8(bytes) {
                        Ok(token) if token_shape_ok(&token) => this.net.set_token(Some(token)),
                        _ => {
                            this.hf.problem = Some(
                                tr("The saved Hugging Face token is not one; add it again.").into(),
                            );
                        }
                    },
                    Ok(None) => {
                        // The name stays only with a token behind it.
                        if this.settings.hf_user.take().is_some() {
                            this.save_settings(cx);
                        }
                    }
                    Err(error) => {
                        this.hf.problem = Some(
                            tr!(
                                "The Hugging Face token could not be read from Credential \
                                 Manager ({error}), so gated models cannot be downloaded.",
                                error
                            )
                            .into(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks Hugging Face whose token it is; keeps it only if Hugging Face accepts it.
    fn save_hf_token(&mut self, cx: &mut Context<Self>) {
        let token = self.hf.field.read(cx).text().trim().to_owned();
        if token.is_empty() || self.hf.checking {
            return;
        }
        if !token_shape_ok(&token) {
            self.hf.problem = Some(
                tr("That is not a Hugging Face token. Copy it again from huggingface.co.").into(),
            );
            cx.notify();
            return;
        }
        self.hf.generation += 1;
        let generation = self.hf.generation;
        self.hf.cancel.cancel();
        self.hf.cancel = Cancel::new();
        self.hf.checking = true;
        self.hf.problem = None;
        // The check needs the token in `net`; the one before comes back if it fails.
        let before = self.net.token();
        self.net.set_token(Some(token.clone()));
        let whoami = hub::whoami(&self.net, &self.hf.cancel);
        cx.spawn(async move |this, cx| {
            let answer = whoami.await;
            let kept = match &answer {
                Ok(_) => {
                    let token = token.clone();
                    Some(
                        cx.background_executor()
                            .spawn(async move {
                                platform::credential::write(TOKEN_TARGET, token.as_bytes())
                            })
                            .await,
                    )
                }
                Err(_) => None,
            };
            let _ = this.update(cx, |this, cx| {
                if this.hf.generation != generation {
                    return;
                }
                this.hf.checking = false;
                match (answer, kept) {
                    (Ok(name), Some(Ok(()))) => {
                        this.settings.hf_user = Some(name);
                        this.save_settings(cx);
                        this.hf.field.update(cx, |field, cx| field.set_text("", cx));
                        this.forget_remote_fits(cx);
                    }
                    (Ok(_), Some(Err(error))) => {
                        this.net.set_token(before);
                        this.hf.problem = Some(
                            tr!(
                                "The token could not be saved in Credential Manager ({error}).",
                                error
                            )
                            .into(),
                        );
                    }
                    (Err(error), _) => {
                        this.net.set_token(before);
                        this.hf.problem = Some(whoami_problem(&error));
                    }
                    (Ok(_), None) => this.net.set_token(before),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn remove_hf_token(&mut self, cx: &mut Context<Self>) {
        self.hf.generation += 1;
        let generation = self.hf.generation;
        self.hf.cancel.cancel();
        self.hf.checking = false;
        self.hf.problem = None;
        self.net.set_token(None);
        self.settings.hf_user = None;
        self.save_settings(cx);
        let deleted = cx
            .background_executor()
            .spawn(async { platform::credential::delete(TOKEN_TARGET) });
        cx.spawn(async move |this, cx| {
            if let Err(error) = deleted.await {
                let _ = this.update(cx, |this, cx| {
                    if this.hf.generation == generation {
                        this.hf.problem = Some(
                            tr!(
                                "The token is no longer used, but Credential Manager did not \
                                 delete it ({error}). It is listed there as \
                                 \u{201c}{TOKEN_TARGET}\u{201d}.",
                                error,
                                TOKEN_TARGET
                            )
                            .into(),
                        );
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// The account part of Settings > Network.
    pub(crate) fn hf_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let signed_in = self
            .settings
            .hf_user
            .clone()
            .filter(|_| self.net.has_token());
        let body: AnyElement = match signed_in {
            Some(name) => div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.))
                .child(tr!("Signed in to Hugging Face as {name}.", name))
                .child(secondary(
                    &t,
                    tr(
                        "Gated models download with this account once you accept their terms on \
                         huggingface.co. The token is kept in Windows Credential Manager and \
                         sent only to huggingface.co.",
                    ),
                ))
                .child(button(
                    "hf-remove",
                    tr("Remove token"),
                    ButtonKind::Secondary,
                    &t,
                    cx.listener(|this, _, _, cx| this.remove_hf_token(cx)),
                ))
                .into_any_element(),
            None => div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(secondary(
                    &t,
                    tr(
                        "Some models, such as Llama and Gemma, download only for a Hugging Face \
                         account whose owner accepted their terms. To use them, create a token \
                         with read access on huggingface.co and paste it here. It is kept in \
                         Windows Credential Manager and sent only to huggingface.co.",
                    ),
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .w(px(360.))
                                .px(px(10.))
                                .py(px(6.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(t.divider)
                                .bg(t.bg)
                                .line_height(px(20.))
                                .child(self.hf.field.clone()),
                        )
                        .child(if self.hf.checking {
                            unavailable(
                                "hf-save",
                                tr("Checking\u{2026}"),
                                tr("Asking Hugging Face whether the token works"),
                                &t,
                            )
                        } else {
                            button(
                                "hf-save",
                                tr("Save token"),
                                ButtonKind::Secondary,
                                &t,
                                cx.listener(|this, _, _, cx| this.save_hf_token(cx)),
                            )
                        })
                        .child(button(
                            "hf-tokens-page",
                            tr("Create a token"),
                            ButtonKind::Secondary,
                            &t,
                            |_, _, cx| cx.open_url(TOKENS_PAGE),
                        )),
                )
                .into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(16.))
            .child(title(tr("Hugging Face account")))
            .child(body)
            .children(
                self.hf
                    .problem
                    .clone()
                    .map(|p| div().text_size(px(12.)).text_color(t.error).child(p)),
            )
            .into_any_element()
    }
}

fn whoami_problem(error: &HubError) -> SharedString {
    match error {
        HubError::Refused => tr("Hugging Face did not accept this token. Check that it was \
                                 copied whole and has read access.")
        .into(),
        HubError::Fetch(FetchError::Offline) => {
            tr("Work offline is on, so the token cannot be checked. Turn it off above first.")
                .into()
        }
        other => tr!(
            "The token could not be checked: {error}.",
            error = format::sentence(&other.to_string())
        )
        .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::token_shape_ok;

    #[test]
    fn only_token_shaped_text_is_sent() {
        assert!(token_shape_ok("hf_abcdefghijklmnopqrstuvwxyz0123456789"));
        assert!(!token_shape_ok("short"));
        assert!(!token_shape_ok("hf_with space inside"));
        assert!(!token_shape_ok(
            "hf_\u{0442}\u{043e}\u{043a}\u{0435}\u{043d}xxxx"
        ));
        assert!(!token_shape_ok(&"a".repeat(600)));
    }
}
