//! Settings > Remote servers (docs/adr/0016-remote-servers.md): OpenAI-compatible servers
//! whose models chats can run on. The one place where what the user types leaves the
//! computer, so every server shows where it is.

use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, ParentElement, SharedString, Styled, div,
    prelude::FluentBuilder, px,
};
use net::Url;
use store::{RemoteModel, RemoteServer};

use crate::format;
use crate::shell::{Shell, secondary, title};
use crate::text::{count, tr};
use crate::text_area::TextArea;
use crate::theme::Theme;
use crate::widgets::{ButtonKind, button, unavailable};

/// API keys are rarely past 200 characters; anything far past that was not one.
const MAX_KEY: usize = 4096;

pub(crate) struct Remotes {
    pub(crate) servers: Vec<RemoteServer>,
    pub(crate) models: Vec<RemoteModel>,
    name: Entity<TextArea>,
    address: Entity<TextArea>,
    key: Entity<TextArea>,
    /// A server being added or refreshed; its id, or `None` for one being added.
    busy: Option<Option<i64>>,
    confirm_delete: Option<i64>,
    /// The server whose key is being changed, and the field for the new one.
    rekeying: Option<i64>,
    new_key: Entity<TextArea>,
    problem: Option<SharedString>,
}

impl Remotes {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Shell>) -> Self {
        Self {
            servers: Vec::new(),
            models: Vec::new(),
            name: cx.new(|cx| TextArea::new("My server".into(), theme, cx)),
            address: cx.new(|cx| TextArea::new("https://example.com/v1".into(), theme, cx)),
            key: cx.new(|cx| TextArea::new("Key, if the server needs one".into(), theme, cx)),
            busy: None,
            confirm_delete: None,
            rekeying: None,
            new_key: cx.new(|cx| TextArea::new("New key; leave empty for none".into(), theme, cx)),
            problem: None,
        }
    }

    pub(crate) fn set_theme(&mut self, theme: Theme, cx: &mut Context<Shell>) {
        for field in [&self.name, &self.address, &self.key, &self.new_key] {
            field.update(cx, |f, cx| f.set_theme(theme, cx));
        }
    }

    pub(crate) fn server(&self, id: i64) -> Option<&RemoteServer> {
        self.servers.iter().find(|s| s.id == id)
    }

    /// A remote model and its server.
    pub(crate) fn model(&self, id: i64) -> Option<(&RemoteModel, &RemoteServer)> {
        let model = self.models.iter().find(|m| m.id == id)?;
        Some((model, self.server(model.server_id)?))
    }
}

/// Where a server's key is kept in Windows Credential Manager.
pub(crate) fn key_target(server_id: i64) -> String {
    format!("Litebrisk LLM/remote server {server_id}")
}

/// The host a server's messages go to, as shown to the user.
pub(crate) fn host_of(server: &RemoteServer) -> String {
    Url::parse(&server.base_url)
        .ok()
        .and_then(|u| {
            let host = u.host_str()?.to_owned();
            Some(match u.port() {
                Some(port) => format!("{host}:{port}"),
                None => host,
            })
        })
        .unwrap_or_else(|| server.base_url.clone())
}

fn plausible_key(key: &str) -> bool {
    key.len() <= MAX_KEY && !key.chars().any(char::is_control)
}

/// What a failed model list means for the person adding the server.
fn list_problem(error: &runtime::ChatError) -> SharedString {
    match error {
        runtime::ChatError::Remote(e) if e.is_unauthorized() => {
            tr("The server refused the key. Check that it was copied whole.").into()
        }
        runtime::ChatError::Remote(net::RemoteError::Status { status: 404, .. }) => tr(
            "The server has no model list at this address. OpenAI-compatible addresses usually \
             end in /v1.",
        )
        .into(),
        _ => tr!(
            "The server's models could not be listed: {error}.",
            error = format::sentence(&error.to_string())
        )
        .into(),
    }
}

impl Shell {
    pub(crate) fn load_remotes(&mut self, cx: &mut Context<Self>) {
        let servers = self.db.remote_servers();
        let models = self.db.remote_models();
        cx.spawn(async move |this, cx| {
            let result = futures::try_join!(servers, models);
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((servers, models)) => {
                        this.remotes.servers = servers;
                        this.remotes.models = models;
                    }
                    Err(error) => {
                        this.remotes.problem = Some(
                            tr!("The remote servers could not be read: {error}.", error).into(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The key of `server`, read off the UI thread; `Ok(None)` when it has none.
    pub(crate) fn remote_key(
        &self,
        server: &RemoteServer,
        cx: &mut Context<Self>,
    ) -> gpui::Task<Result<Option<String>, SharedString>> {
        let target = key_target(server.id);
        let has_key = server.has_key;
        cx.background_executor().spawn(async move {
            if !has_key {
                return Ok(None);
            }
            match platform::credential::read(&target) {
                Ok(Some(bytes)) => String::from_utf8(bytes).map(Some).map_err(|_| {
                    tr(
                        "The server's key in Credential Manager is not text. Enter it again in \
                         Settings > Remote servers.",
                    )
                    .into()
                }),
                Ok(None) => Err(tr(
                    "The server's key is missing from Credential Manager. Enter it again in \
                     Settings > Remote servers.",
                )
                .into()),
                Err(error) => Err(tr!(
                    "The server's key could not be read from Credential Manager ({error}).",
                    error
                )
                .into()),
            }
        })
    }

    fn add_remote(&mut self, cx: &mut Context<Self>) {
        if self.remotes.busy.is_some() {
            return;
        }
        let name = self.remotes.name.read(cx).text().trim().to_owned();
        let address = self.remotes.address.read(cx).text().trim().to_owned();
        let key = self.remotes.key.read(cx).text().trim().to_owned();
        let base = match net::remote_base(&address) {
            Ok(base) => base,
            Err(problem) => {
                self.remotes.problem = Some(problem.into());
                cx.notify();
                return;
            }
        };
        if !plausible_key(&key) {
            self.remotes.problem = Some(tr("That does not look like a key.").into());
            cx.notify();
            return;
        }
        let name = if name.is_empty() {
            base.host_str().unwrap_or(tr("Server")).to_owned()
        } else {
            name
        };
        let key = (!key.is_empty()).then_some(key);
        self.remotes.busy = Some(None);
        self.remotes.problem = None;
        cx.notify();
        let listed = runtime::remote_models(&self.net, &base, key.clone());
        let db = self.db.clone();
        cx.spawn(async move |this, cx| {
            let outcome: Result<(), SharedString> = async {
                let models = listed.await.map_err(|e| list_problem(&e))?;
                if models.is_empty() {
                    return Err(tr("The server lists no models.").into());
                }
                let server = db
                    .add_remote_server(&name, base.to_string(), key.is_some(), models)
                    .await
                    .map_err(|e| SharedString::from(tr!("The server was not saved: {e}.", e)))?;
                if let Some(key) = key {
                    let target = key_target(server.id);
                    let saved = cx
                        .background_executor()
                        .spawn(async move { platform::credential::write(&target, key.as_bytes()) })
                        .await;
                    if let Err(error) = saved {
                        let _ = db.delete_remote_server(server.id).await;
                        return Err(tr!(
                            "The key could not be saved in Credential Manager ({error}), so the \
                             server was not added.",
                            error
                        )
                        .into());
                    }
                }
                Ok(())
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                this.remotes.busy = None;
                match outcome {
                    Ok(()) => {
                        for field in [
                            this.remotes.name.clone(),
                            this.remotes.address.clone(),
                            this.remotes.key.clone(),
                        ] {
                            field.update(cx, |f, cx| f.set_text("", cx));
                        }
                        this.load_remotes(cx);
                    }
                    Err(problem) => this.remotes.problem = Some(problem),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_remote(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(server) = self.remotes.server(id).cloned() else {
            return;
        };
        if self.remotes.busy.is_some() {
            return;
        }
        let Ok(base) = net::remote_base(&server.base_url) else {
            return;
        };
        self.remotes.busy = Some(Some(id));
        self.remotes.problem = None;
        cx.notify();
        let key = self.remote_key(&server, cx);
        let net = self.net.clone();
        let db = self.db.clone();
        cx.spawn(async move |this, cx| {
            let outcome: Result<(), SharedString> = async {
                let key = key.await?;
                let models = runtime::remote_models(&net, &base, key)
                    .await
                    .map_err(|e| list_problem(&e))?;
                if models.is_empty() {
                    return Err(tr("The server lists no models now; the list was kept.").into());
                }
                db.set_remote_models(id, models)
                    .await
                    .map_err(|e| tr!("The model list was not saved: {e}.", e).into())
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                this.remotes.busy = None;
                if let Err(problem) = outcome {
                    this.remotes.problem = Some(problem);
                }
                this.load_remotes(cx);
                this.load_chats(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Replaces the key of server `id` with the one typed, or forgets it when none was,
    /// once the server has answered with it.
    fn change_remote_key(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(server) = self.remotes.server(id) else {
            return;
        };
        if self.remotes.busy.is_some() {
            return;
        }
        let Ok(base) = net::remote_base(&server.base_url) else {
            return;
        };
        let key = self.remotes.new_key.read(cx).text().trim().to_owned();
        if !plausible_key(&key) {
            self.remotes.problem = Some(tr("That does not look like a key.").into());
            cx.notify();
            return;
        }
        let key = (!key.is_empty()).then_some(key);
        self.remotes.busy = Some(Some(id));
        self.remotes.problem = None;
        cx.notify();
        let listed = runtime::remote_models(&self.net, &base, key.clone());
        let db = self.db.clone();
        cx.spawn(async move |this, cx| {
            let outcome: Result<(), SharedString> = async {
                listed.await.map_err(|e| list_problem(&e))?;
                let has_key = key.is_some();
                let target = key_target(id);
                let stored = cx.background_executor().spawn(async move {
                    match key {
                        Some(key) => platform::credential::write(&target, key.as_bytes()),
                        None => platform::credential::delete(&target),
                    }
                });
                stored.await.map_err(|e| {
                    SharedString::from(tr!("Credential Manager refused the change ({e}).", e))
                })?;
                db.set_remote_has_key(id, has_key)
                    .await
                    .map_err(|e| tr!("The change was not saved: {e}.", e).into())
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                this.remotes.busy = None;
                match outcome {
                    Ok(()) => {
                        if this.remotes.rekeying == Some(id) {
                            this.close_rekeying(cx);
                        }
                        this.load_remotes(cx);
                    }
                    Err(problem) => this.remotes.problem = Some(problem),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn close_rekeying(&mut self, cx: &mut Context<Self>) {
        self.remotes.rekeying = None;
        self.remotes.new_key.update(cx, |f, cx| f.set_text("", cx));
        cx.notify();
    }

    fn delete_remote(&mut self, id: i64, cx: &mut Context<Self>) {
        self.remotes.confirm_delete = None;
        // A key being changed would be written after its server is gone.
        if self.remotes.busy == Some(Some(id)) {
            return;
        }
        if let Some(cancel) = self.remote_reply_on(id) {
            cancel.cancel();
        }
        let deleted = self.db.delete_remote_server(id);
        let target = key_target(id);
        cx.spawn(async move |this, cx| {
            let result = deleted.await;
            // The key goes once the server is gone: a server without its key is worse
            // than a key no server uses.
            let forgot = match result {
                Ok(()) => {
                    cx.background_executor()
                        .spawn(async move { platform::credential::delete(&target) })
                        .await
                }
                Err(_) => Ok(()),
            };
            let _ = this.update(cx, |this, cx| {
                match (result, forgot) {
                    (Err(error), _) => {
                        this.remotes.problem =
                            Some(tr!("The server could not be removed: {error}.", error).into());
                    }
                    (Ok(()), Err(error)) => {
                        this.remotes.problem = Some(
                            tr!(
                                "The server was removed, but Credential Manager did not delete \
                                 its key ({error}). Remove \"{name}\" there.",
                                error,
                                name = key_target(id)
                            )
                            .into(),
                        );
                    }
                    (Ok(()), Ok(())) => {}
                }
                this.load_remotes(cx);
                this.load_chats(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn remote_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let field = |area: &Entity<TextArea>, width: f32| {
            div()
                .flex()
                .flex_col()
                .w(px(width))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .border_1()
                .border_color(t.divider)
                .bg(t.bg)
                .line_height(px(20.))
                .child(area.clone())
        };
        let label = |text: &'static str| {
            div()
                .w(px(72.))
                .flex_none()
                .text_color(t.text_muted)
                .child(text)
        };
        let servers = self.remotes.servers.iter().map(|server| {
            let id = server.id;
            let count = self
                .remotes
                .models
                .iter()
                .filter(|m| m.server_id == id)
                .count();
            let refreshing = self.remotes.busy == Some(Some(id));
            let confirming = self.remotes.confirm_delete == Some(id);
            let row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(200.))
                        .flex()
                        .flex_col()
                        .child(server.name.clone())
                        .child(secondary(
                            &t,
                            format!(
                                "{} \u{b7} {} \u{b7} {}",
                                host_of(server),
                                count!(count, "1 model", "{n} models"),
                                if server.has_key {
                                    tr("with a key")
                                } else {
                                    tr("no key")
                                }
                            ),
                        )),
                )
                .child(if refreshing {
                    unavailable(
                        ("remote-refresh", id as u64),
                        tr("Refreshing\u{2026}"),
                        tr("Asking the server for its models"),
                        &t,
                    )
                } else {
                    button(
                        ("remote-refresh", id as u64),
                        tr("Refresh models"),
                        ButtonKind::Secondary,
                        &t,
                        cx.listener(move |this, _, _, cx| this.refresh_remote(id, cx)),
                    )
                })
                .when(!refreshing && self.remotes.rekeying != Some(id), |d| {
                    d.child(button(
                        ("remote-rekey", id as u64),
                        tr("Change key"),
                        ButtonKind::Secondary,
                        &t,
                        cx.listener(move |this, _, _, cx| {
                            this.close_rekeying(cx);
                            this.remotes.rekeying = Some(id);
                            this.remotes.confirm_delete = None;
                        }),
                    ))
                })
                .when(!refreshing, |d| {
                    d.child(if confirming {
                        button(
                            ("remote-delete-yes", id as u64),
                            tr("Remove server"),
                            ButtonKind::Danger,
                            &t,
                            cx.listener(move |this, _, _, cx| this.delete_remote(id, cx)),
                        )
                    } else {
                        button(
                            ("remote-delete", id as u64),
                            tr("Remove"),
                            ButtonKind::Secondary,
                            &t,
                            cx.listener(move |this, _, _, cx| {
                                this.remotes.confirm_delete = Some(id);
                                cx.notify();
                            }),
                        )
                    })
                });
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .py(px(8.))
                .border_b_1()
                .border_color(t.divider)
                .child(row)
                .when(confirming, |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(div().flex_1().child(secondary(
                                &t,
                                tr("Removing a server removes its key and models. Its chats \
                                    stay, with no model until you pick one."),
                            )))
                            .child(button(
                                ("remote-delete-no", id as u64),
                                tr("Keep"),
                                ButtonKind::Secondary,
                                &t,
                                cx.listener(|this, _, _, cx| {
                                    this.remotes.confirm_delete = None;
                                    cx.notify();
                                }),
                            )),
                    )
                })
                .when(self.remotes.rekeying == Some(id), |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(field(&self.remotes.new_key, 360.))
                            .child(if self.remotes.busy.is_some() {
                                unavailable(
                                    ("remote-rekey-save", id as u64),
                                    tr("Checking\u{2026}"),
                                    tr("Asking the server with this key"),
                                    &t,
                                )
                            } else {
                                button(
                                    ("remote-rekey-save", id as u64),
                                    tr("Save key"),
                                    ButtonKind::Primary,
                                    &t,
                                    cx.listener(move |this, _, _, cx| {
                                        this.change_remote_key(id, cx)
                                    }),
                                )
                            })
                            .when(!refreshing, |d| {
                                d.child(button(
                                    ("remote-rekey-cancel", id as u64),
                                    tr("Cancel"),
                                    ButtonKind::Secondary,
                                    &t,
                                    cx.listener(|this, _, _, cx| this.close_rekeying(cx)),
                                ))
                            }),
                    )
                })
        });
        let adding = self.remotes.busy == Some(None);
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(title(tr("Remote servers")))
            .child(div().pt(px(8.)).child(tr(
                "Chats can run on a model served by another computer or a service that speaks \
                 the OpenAI API: llama-server, LM Studio or vLLM on a stronger machine, or a \
                 hosted provider. What you type in those chats is sent to that server; chats on \
                 models in My models stay on this computer.",
            )))
            .child(secondary(
                &t,
                tr(
                    "Use https, or plain http to an IP address on your own network. Keys are \
                     kept in Windows Credential Manager and sent only to their server. Work \
                     offline stops all of it.",
                ),
            ))
            .children(servers)
            .child(div().pt(px(16.)).child(title(tr("Add a server"))))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(label(tr("Name")))
                    .child(field(&self.remotes.name, 360.)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(label(tr("Address")))
                    .child(field(&self.remotes.address, 360.)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(label(tr("Key")))
                    .child(field(&self.remotes.key, 360.)),
            )
            .child(div().pl(px(80.)).flex().child(if adding {
                unavailable(
                    "remote-add",
                    tr("Checking\u{2026}"),
                    tr("Asking the server for its models"),
                    &t,
                )
            } else {
                button(
                    "remote-add",
                    tr("Add server"),
                    ButtonKind::Primary,
                    &t,
                    cx.listener(|this, _, _, cx| this.add_remote(cx)),
                )
            }))
            .children(
                self.remotes
                    .problem
                    .clone()
                    .map(|p| div().text_size(px(12.)).text_color(t.error).child(p)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_shown_is_where_messages_go() {
        let server = |url: &str| RemoteServer {
            id: 1,
            name: "s".into(),
            base_url: url.into(),
            has_key: false,
        };
        assert_eq!(
            host_of(&server("https://api.example.com/v1")),
            "api.example.com"
        );
        assert_eq!(
            host_of(&server("http://192.168.1.5:8080/v1")),
            "192.168.1.5:8080"
        );
    }
}
