//! Settings > Local API and the app's side of it (docs/adr/0012-local-api.md): the key in
//! Credential Manager, the listener, and answering what the API asks for.

use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, Entity, IntoElement, ParentElement,
    SharedString, Styled, Subscription, div, prelude::FluentBuilder, px,
};

use crate::shell::{Shell, secondary, title};
use crate::text::tr;
use crate::text_area::{Submitted, TextArea};
use crate::theme::Theme;
use crate::widgets::{ButtonKind, button, checkbox};

/// Where the key is kept in Windows Credential Manager.
const KEY_TARGET: &str = "Litebrisk LLM/local API key";
/// Ports below this belong to system services.
const LOWEST_PORT: u16 = 1024;

pub(crate) struct LocalApi {
    listening: Option<api::Listening>,
    /// The keyless listener on port 11434 (ADR 0017).
    compat: Option<api::Listening>,
    compat_problem: Option<SharedString>,
    key: Option<String>,
    key_shown: bool,
    /// Why the API is not listening although it is turned on, or why the last change failed.
    problem: Option<SharedString>,
    /// Requests holding the runtime right now.
    pub(crate) leases: usize,
    port_field: Entity<TextArea>,
    _port_entered: Subscription,
    /// Incremented on every start and stop, so that a key read for an old start is dropped.
    generation: u64,
}

impl LocalApi {
    pub(crate) fn new(theme: Theme, port: u16, cx: &mut Context<Shell>) -> Self {
        let port_field = cx.new(|cx| {
            let mut field = TextArea::new(api::DEFAULT_PORT.to_string().into(), theme, cx);
            field.set_text(&port.to_string(), cx);
            field
        });
        let entered = cx.subscribe(&port_field, |this, _, _: &Submitted, cx| {
            this.apply_api_port(cx);
        });
        Self {
            listening: None,
            compat: None,
            compat_problem: None,
            key: None,
            key_shown: false,
            problem: None,
            leases: 0,
            port_field,
            _port_entered: entered,
            generation: 0,
        }
    }

    pub(crate) fn set_theme(&self, theme: Theme, cx: &mut Context<Shell>) {
        self.port_field
            .update(cx, |field, cx| field.set_theme(theme, cx));
    }
}

/// The key from Credential Manager, or a new one stored there.
fn load_or_make_key(fresh: bool) -> Result<String, String> {
    if !fresh {
        match platform::credential::read(KEY_TARGET) {
            Ok(Some(bytes)) => {
                if let Ok(key) = String::from_utf8(bytes)
                    && key.starts_with("lbk-")
                {
                    return Ok(key);
                }
            }
            Ok(None) => {}
            Err(e) => {
                return Err(tr!(
                    "the key could not be read from Credential Manager ({e})",
                    e
                ));
            }
        }
    }
    let mut random = [0u8; 32];
    platform::secret::random(&mut random).map_err(|e| tr!("a key could not be made ({e})", e))?;
    let key = api::new_key(random);
    platform::credential::write(KEY_TARGET, key.as_bytes())
        .map_err(|e| tr!("the key could not be saved in Credential Manager ({e})", e))?;
    Ok(key)
}

impl Shell {
    fn api_port(&self) -> u16 {
        self.settings.api_port.unwrap_or(api::DEFAULT_PORT)
    }

    /// Closes the port while the data folder moves; `api_at_start` opens it again.
    pub(crate) fn stop_api_for_move(&mut self) {
        self.api.generation += 1;
        self.api.listening = None;
        self.api.compat = None;
    }

    pub(crate) fn api_at_start(&mut self, cx: &mut Context<Self>) {
        if self.settings.api_enabled {
            self.start_api(false, cx);
        }
        if self.settings.compat_api {
            self.listen_compat(cx);
        }
    }

    /// Answers what a listener asks of the app, until it stops.
    fn serve_asks(&self, mut receiver: mpsc::UnboundedReceiver<api::Ask>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            while let Some(ask) = receiver.next().await {
                if this
                    .update(cx, |this, cx| this.answer_api(ask, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn listen_compat(&mut self, cx: &mut Context<Self>) {
        self.api.compat = None;
        let (asks, receiver) = mpsc::unbounded::<api::Ask>();
        match api::start_compat(&self.net, api::COMPAT_PORT, asks) {
            Ok(listening) => {
                self.api.compat = Some(listening);
                self.api.compat_problem = None;
                self.serve_asks(receiver, cx);
            }
            Err(api::StartError::Port { port, reason }) => {
                self.api.compat_problem = Some(
                    tr!(
                        "Port {port} cannot be used: {reason}. Another local model server may be \
                         running; stop it, then turn this on again.",
                        port,
                        reason
                    )
                    .into(),
                );
            }
            Err(api::StartError::Unavailable(reason)) => {
                self.api.compat_problem =
                    Some(tr!("Port 11434 could not be opened: {reason}.", reason).into());
            }
        }
        cx.notify();
    }

    fn set_compat_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings.compat_api = on;
        self.api.compat_problem = None;
        if on {
            self.listen_compat(cx);
        } else {
            // Dropping the listener ends every request in flight.
            self.api.compat = None;
        }
        self.save_settings(cx);
        cx.notify();
    }

    /// Reads the key (or makes a new one, if `fresh`) off the UI thread, then listens.
    fn start_api(&mut self, fresh: bool, cx: &mut Context<Self>) {
        self.api.listening = None;
        self.api.generation += 1;
        let generation = self.api.generation;
        let key = cx
            .background_executor()
            .spawn(async move { load_or_make_key(fresh) });
        cx.spawn(async move |this, cx| {
            let key = key.await;
            let _ = this.update(cx, |this, cx| {
                if this.api.generation != generation || !this.settings.api_enabled {
                    return;
                }
                match key {
                    Ok(key) => {
                        this.api.key = Some(key);
                        this.listen(cx);
                    }
                    Err(reason) => {
                        this.api.problem = Some(
                            tr!(
                                "{error}. Try New key.",
                                error = crate::format::sentence(&reason)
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

    fn listen(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.api.key.clone() else {
            return;
        };
        self.api.listening = None;
        let port = self.api_port();
        let (asks, receiver) = mpsc::unbounded::<api::Ask>();
        match api::start(&self.net, api::Config { port, key }, asks) {
            Ok(listening) => {
                self.api.listening = Some(listening);
                self.api.problem = None;
                self.serve_asks(receiver, cx);
            }
            Err(api::StartError::Port { port, reason }) => {
                self.api.problem = Some(
                    tr!(
                        "Port {port} cannot be used: {reason}. Pick another port below.",
                        port,
                        reason
                    )
                    .into(),
                );
            }
            Err(api::StartError::Unavailable(reason)) => {
                self.api.problem =
                    Some(tr!("The local API could not start: {reason}.", reason).into());
            }
        }
        cx.notify();
    }

    fn set_api_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings.api_enabled = on;
        self.api.problem = None;
        if on {
            self.start_api(false, cx);
        } else {
            self.api.generation += 1;
            // Dropping the listener ends every request in flight.
            self.api.listening = None;
        }
        self.save_settings(cx);
        cx.notify();
    }

    fn new_api_key(&mut self, cx: &mut Context<Self>) {
        self.api.key = None;
        self.api.key_shown = true;
        self.api.problem = None;
        if self.settings.api_enabled {
            self.start_api(true, cx);
        }
        cx.notify();
    }

    fn apply_api_port(&mut self, cx: &mut Context<Self>) {
        let text = self.api.port_field.read(cx).text().trim().to_owned();
        let port = match text.parse::<u16>() {
            Ok(port) if port >= LOWEST_PORT => port,
            _ => {
                self.api.problem = Some(
                    tr!(
                        "The port must be a number from {LOWEST_PORT} to 65535.",
                        LOWEST_PORT
                    )
                    .into(),
                );
                cx.notify();
                return;
            }
        };
        self.settings.api_port = (port != api::DEFAULT_PORT).then_some(port);
        self.save_settings(cx);
        self.api.problem = None;
        if self.settings.api_enabled {
            self.listen(cx);
        }
        cx.notify();
    }

    /// The models callers may name, by id, in a fixed order.
    fn api_models(&self) -> Vec<(String, store::Model)> {
        let mut models: Vec<store::Model> = self.usable_models().cloned().collect();
        models.sort_by_key(|m| m.id);
        let ids = api::model_ids(models.iter().map(|m| m.new.path.as_str()));
        ids.into_iter().zip(models).collect()
    }

    fn answer_api(&mut self, ask: api::Ask, cx: &mut Context<Self>) {
        match ask {
            api::Ask::Models(reply) => {
                let entries = self
                    .api_models()
                    .into_iter()
                    .map(|(id, m)| api::ModelEntry {
                        id,
                        created: m.added_at,
                        size_bytes: m.new.size_bytes,
                        architecture: m.new.architecture,
                        size_label: m.new.size_label,
                        quantization: m.new.file_type,
                        context_length: m.new.context_length.and_then(|n| u32::try_from(n).ok()),
                    })
                    .collect();
                let _ = reply.send(entries);
            }
            api::Ask::Lease { model, reply } => {
                let models = self.api_models();
                let chosen = match model {
                    Some(asked) => {
                        let found = models
                            .into_iter()
                            .find(|(id, _)| id.eq_ignore_ascii_case(&asked));
                        match found {
                            Some(found) => found,
                            None => {
                                let _ = reply.send(Err(api::Refusal::UnknownModel(asked)));
                                return;
                            }
                        }
                    }
                    None => {
                        // The loaded model, else the one a new chat would start on.
                        let wanted = self
                            .loaded_model_id()
                            .or_else(|| self.preferred_model().map(|m| m.id));
                        let found = models
                            .iter()
                            .position(|(_, m)| Some(m.id) == wanted)
                            .or((!models.is_empty()).then_some(0));
                        match found {
                            Some(ix) => models
                                .into_iter()
                                .nth(ix)
                                .expect("the index was found in this list"),
                            None => {
                                let _ = reply.send(Err(api::Refusal::Unavailable(
                                    "there are no models yet; download one in the app".into(),
                                )));
                                return;
                            }
                        }
                    }
                };
                let (id, model) = chosen;
                self.lend_runtime(&model, id, reply, cx);
            }
        }
    }

    pub(crate) fn api_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        let on = self.settings.api_enabled;
        let listening = self.api.listening.as_ref().map(api::Listening::port);
        let address = listening.map(|port| format!("http://127.0.0.1:{port}/v1"));
        let key = self.api.key.clone();
        let label = |text: &'static str| {
            div()
                .w(px(72.))
                .flex_none()
                .text_color(t.text_muted)
                .child(text)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(title(tr("Local API")))
            .child(div().pt(px(8.)).child(tr(
                "Other programs on this computer, such as editors, scripts and chat apps, can \
                 use your models through an OpenAI-compatible API. What they send and receive is \
                 not saved in your chats.",
            )))
            .child(div().pt(px(8.)).flex().child(checkbox(
                "api-enabled",
                tr("Turn on the local API"),
                on,
                t,
                cx.listener(move |this, _, _, cx| this.set_api_enabled(!on, cx)),
            )))
            .when_some(self.api.problem.clone(), |d, problem| {
                d.child(
                    div()
                        .px(px(12.))
                        .py(px(8.))
                        .rounded(px(6.))
                        .bg(t.error_bg)
                        .text_color(t.error)
                        .child(problem),
                )
            })
            .when_some(address, |d, address| {
                let copied = address.clone();
                d.child(
                    div()
                        .pt(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(label(tr("Address")))
                        .child(div().min_w_0().child(SharedString::from(address)))
                        .child(button(
                            "api-copy-address",
                            tr("Copy"),
                            ButtonKind::Secondary,
                            t,
                            move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                            },
                        )),
                )
            })
            .when(on, |d| {
                let shown = match (&key, self.api.key_shown) {
                    (Some(key), true) => key.clone(),
                    (Some(key), false) => format!(
                        "{}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}",
                        &key[..8.min(key.len())]
                    ),
                    (None, _) => "\u{2026}".into(),
                };
                let copied = key.clone().unwrap_or_default();
                let key_shown = self.api.key_shown;
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(label(tr("Key")))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .font_family(crate::markdown_view::MONO_FONT)
                                .text_size(px(13.))
                                .child(SharedString::from(shown)),
                        )
                        .child(button(
                            "api-show-key",
                            if key_shown { tr("Hide") } else { tr("Show") },
                            ButtonKind::Secondary,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.api.key_shown = !this.api.key_shown;
                                cx.notify();
                            }),
                        ))
                        .child(button(
                            "api-copy-key",
                            tr("Copy"),
                            ButtonKind::Secondary,
                            t,
                            move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                            },
                        ))
                        .child(button(
                            "api-new-key",
                            tr("New key"),
                            ButtonKind::Secondary,
                            t,
                            cx.listener(|this, _, _, cx| this.new_api_key(cx)),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(label(tr("Port")))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .w(px(96.))
                                .px(px(8.))
                                .py(px(4.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(t.divider)
                                .child(self.api.port_field.clone()),
                        )
                        .child(button(
                            "api-apply-port",
                            tr("Change port"),
                            ButtonKind::Secondary,
                            t,
                            cx.listener(|this, _, _, cx| this.apply_api_port(cx)),
                        )),
                )
                .child(secondary(
                    t,
                    tr(
                        "Only programs on this computer can connect, and only with the key; web \
                         pages cannot. New key stops the old one from working.",
                    ),
                ))
                .child(secondary(
                    t,
                    tr(
                        "A request for another model loads it, unless a reply is being written. \
                         Requests that name no model use the loaded one.",
                    ),
                ))
            })
            .child(self.compat_section(cx))
            .into_any_element()
    }

    /// The keyless listener for programs that expect port 11434 (ADR 0017).
    fn compat_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        let on = self.settings.compat_api;
        div()
            .pt(px(24.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(title(tr("Port 11434")))
            .child(div().child(tr(
                "Some editor extensions and chat apps only know the /api/chat and /api/generate \
                 style on 127.0.0.1:11434 and send no key. The app can answer them too.",
            )))
            .child(div().pt(px(4.)).flex().child(checkbox(
                "compat-enabled",
                tr("Answer on port 11434, without a key"),
                on,
                t,
                cx.listener(move |this, _, _, cx| this.set_compat_enabled(!on, cx)),
            )))
            .child(secondary(
                t,
                tr(
                    "Any program on this computer can use your models through it, without \
                     asking. Web pages cannot. It answers with the models in My models only: it \
                     cannot download, change or delete them, and it sees no chats.",
                ),
            ))
            .when_some(self.api.compat_problem.clone(), |d, problem| {
                d.child(
                    div()
                        .px(px(12.))
                        .py(px(8.))
                        .rounded(px(6.))
                        .bg(t.error_bg)
                        .text_color(t.error)
                        .child(problem),
                )
            })
            .into_any_element()
    }
}
