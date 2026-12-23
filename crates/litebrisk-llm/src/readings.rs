//! Saved readings of long chats (docs/adr/0019-saved-readings.md): the runtime's cache of a
//! chat, written after a reply and read back before the next one.

use futures::FutureExt;
use futures::channel::oneshot;
use gpui::{AsyncApp, Context};
use net::{Cancel, LocalError};
use runtime::ChatError;

use crate::shell::Shell;
use crate::text::tr;

/// Shorter chats read again in a few seconds; saving them is not worth the disk.
pub(crate) const SAVE_FROM: u32 = 2048;

impl Shell {
    /// Writes the runtime's reading of the chat, `tokens` long, to disk if the slot holds
    /// it and it is worth it: long enough, and not saved this session, or grown by a quarter
    /// since. An older file is still right, just less of a saving, and a file is hundreds of
    /// megabytes, so it is not written after every reply.
    pub(crate) fn save_reading(
        &mut self,
        chat_id: i64,
        model_id: i64,
        tokens: u32,
        cx: &mut Context<Self>,
    ) {
        let key = (chat_id, model_id);
        let grown = self
            .chats
            .saved_readings
            .get(&key)
            .is_none_or(|saved| tokens >= saved.saturating_add(saved / 4));
        if tokens < SAVE_FROM || !grown || self.chats.slot != Some(key) {
            return;
        }
        let Some(server) = self.running_server().filter(|s| !s.reads_images()) else {
            return;
        };
        let save = runtime::save_reading(
            &self.net,
            server,
            store::reading_file(chat_id, model_id),
            &Cancel::new(),
        );
        self.chats.saved_readings.insert(key, tokens);
        let path = self
            .folder
            .readings_dir()
            .join(store::reading_file(chat_id, model_id));
        let dir = self.folder.readings_dir();
        let background = cx.background_executor().clone();
        // Whatever uses the slot next waits for this, or it could be saved instead.
        let (saved, saving) = oneshot::channel::<()>();
        self.chats.saving = Some(saving.shared());
        cx.spawn(async move |this, cx| {
            // The folder was made when the runtime started. A reading that cannot be saved
            // only means the chat is read again next time.
            let result = save.await;
            drop(saved);
            let _ = this.update(cx, |this, _| this.chats.saving = None);
            if result.is_err() {
                return;
            }
            let kept = background
                .spawn(async move {
                    let _ = store::trim_readings(&dir, store::READINGS_CAP);
                    path.is_file()
                })
                .await;
            if !kept {
                // Larger than the cap on its own: not worth writing again as it grows.
                let _ = this.update(cx, |this, _| {
                    this.chats.saved_readings.insert(key, u32::MAX);
                });
            }
        })
        .detach();
    }

    /// Deletes saved readings in the background; `unwanted` gets the chat and model ids.
    pub(crate) fn forget_readings(
        &mut self,
        unwanted: impl Fn(i64, i64) -> bool + Send + Clone + 'static,
        cx: &mut Context<Self>,
    ) {
        let forget = unwanted.clone();
        self.chats
            .saved_readings
            .retain(|(chat, model), _| !forget(*chat, *model));
        let dir = self.folder.readings_dir();
        cx.background_executor()
            .spawn(async move { store::remove_readings(&dir, unwanted) })
            .detach();
    }

    /// Deletes readings of chats and models no longer listed.
    pub(crate) fn sweep_readings(&self, cx: &mut Context<Self>) {
        let (chats, models) = (self.db.chats(), self.db.models());
        let dir = self.folder.readings_dir();
        let background = cx.background_executor().clone();
        cx.spawn(async move |_, _| {
            // Without both lists nothing is known to be unused, so nothing is deleted.
            let (Ok(chats), Ok(models)) = (chats.await, models.await) else {
                return;
            };
            let chats: std::collections::HashSet<i64> = chats.iter().map(|c| c.id).collect();
            let models: std::collections::HashSet<i64> = models.iter().map(|m| m.id).collect();
            let _ = background
                .spawn(async move {
                    store::remove_readings(&dir, |chat, model| {
                        !chats.contains(&chat) || !models.contains(&model)
                    })
                })
                .await;
        })
        .detach();
    }

    /// Measures the data folder and the readings in it for Settings > Storage.
    pub(crate) fn measure_storage(&mut self, cx: &mut Context<Self>) {
        let folder = self.folder.clone();
        let measured = cx.background_executor().spawn(async move {
            (
                store::readings_size(&folder.readings_dir()),
                store::usage(&folder),
            )
        });
        cx.spawn(async move |this, cx| {
            let (readings, usage) = measured.await;
            let _ = this.update(cx, |this, cx| {
                this.readings_size = readings.ok();
                this.storage_usage = usage.ok();
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn clear_readings(&mut self, cx: &mut Context<Self>) {
        self.confirm_clear_readings = false;
        self.chats.saved_readings.clear();
        let dir = self.folder.readings_dir();
        let cleared = cx
            .background_executor()
            .spawn(async move { store::remove_readings(&dir, |_, _| true) });
        cx.spawn(async move |this, cx| {
            let _ = cleared.await;
            let _ = this.update(cx, |this, cx| this.measure_storage(cx));
        })
        .detach();
    }
}

/// Waits for a reading being saved, so that the slot is not used before it is written.
pub(crate) async fn saved(this: &gpui::WeakEntity<Shell>, cx: &mut AsyncApp) {
    if let Ok(Some(saving)) = this.update(cx, |this, _| this.chats.saving.clone()) {
        let _ = saving.await;
    }
}

/// Before a reply: reads the chat's saved reading back into the runtime, unless the slot
/// holds the chat already. Whatever happens, the reply goes on; the runtime reads what the
/// restored cache does not share with the conversation.
pub(crate) async fn restore_reading(
    this: &gpui::WeakEntity<Shell>,
    cx: &mut AsyncApp,
    chat_id: i64,
    model_id: i64,
    cancel: &Cancel,
) {
    let Ok(Some((path, background, since))) = this.update(cx, |this, cx| {
        if this.chats.slot == Some((chat_id, model_id)) {
            return None;
        }
        // The reply puts this chat in the slot, with or without the saved reading.
        this.chats.slot = Some((chat_id, model_id));
        let created = this
            .chats
            .list
            .iter()
            .find(|c| c.id == chat_id)
            .map(|c| c.created_at)?;
        let added = this
            .usable_models()
            .find(|m| m.id == model_id)
            .map(|m| m.added_at)?;
        Some((
            this.folder
                .readings_dir()
                .join(store::reading_file(chat_id, model_id)),
            cx.background_executor().clone(),
            created.max(added),
        ))
    }) else {
        return;
    };
    let current = {
        let path = path.clone();
        background
            .spawn(async move {
                let current = store::reading_is_current(&path, since);
                if !current {
                    // Left by a deleted chat or model whose id was given again.
                    let _ = std::fs::remove_file(&path);
                }
                current
            })
            .await
    };
    if !current {
        return;
    }
    let Ok(Some(restore)) = this.update(cx, |this, _| {
        this.running_server()
            .filter(|s| !s.reads_images())
            .map(|server| {
                runtime::restore_reading(
                    &this.net,
                    server,
                    store::reading_file(chat_id, model_id),
                    cancel,
                )
            })
    }) else {
        return;
    };
    // The runtime refusing the file (another runtime, another context, a damaged file)
    // means it will not load next time either. Anything else, a timeout say, says nothing
    // about the file.
    if let Err(ChatError::Local(LocalError::Status { status: 400, .. })) = restore.await {
        let _ = background
            .spawn(async move { std::fs::remove_file(path) })
            .await;
    }
}

impl Shell {
    pub(crate) fn readings_section(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        use gpui::{IntoElement, ParentElement, Styled, div, prelude::FluentBuilder, px};

        use crate::shell::secondary;
        use crate::widgets::{ButtonKind, button};

        let t = &self.theme;
        let size = match self.readings_size {
            Some(0) => tr("None saved").to_owned(),
            Some(size) => crate::format::bytes(size),
            None => tr("Measuring…").to_owned(),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(16.))
            .child(tr("Saved readings of long chats"))
            .child(div().flex().items_center().gap(px(12.)).child(size).when(
                self.readings_size.is_some_and(|s| s > 0),
                |d| {
                    if !self.confirm_clear_readings {
                        return d.child(button(
                            "clear-readings",
                            tr("Clear"),
                            ButtonKind::Secondary,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.confirm_clear_readings = true;
                                cx.notify();
                            }),
                        ));
                    }
                    d.child(button(
                        "clear-readings-yes",
                        tr("Clear readings"),
                        ButtonKind::Danger,
                        t,
                        cx.listener(|this, _, _, cx| this.clear_readings(cx)),
                    ))
                    .child(button(
                        "clear-readings-no",
                        tr("Keep"),
                        ButtonKind::Secondary,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.confirm_clear_readings = false;
                            cx.notify();
                        }),
                    ))
                },
            ))
            .child(secondary(
                t,
                tr!(
                    "When you go back to a long chat, the model reads it from here in seconds \
                     instead of reading the whole conversation again. Kept for chats over \
                     {tokens} tokens, at most {size} in all; the oldest go first. Clearing only \
                     makes those chats slower to answer the first time.",
                    tokens = crate::format::tokens(SAVE_FROM),
                    size = crate::format::bytes(store::READINGS_CAP)
                ),
            ))
            .into_any_element()
    }
}
