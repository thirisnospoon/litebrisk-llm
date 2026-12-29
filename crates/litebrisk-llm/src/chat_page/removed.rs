//! Deleting chats. They leave the list at once and the database a little later, so that a
//! slip can be undone. Until then the database still holds them: a crash brings them back.

use std::time::Duration;

use gpui::{AnyElement, App, Context, IntoElement, ParentElement, Styled, Task, div, px};
use store::Chat;

use crate::shell::Shell;
use crate::text::{count, tr};
use crate::widgets::text_button;

/// How long Undo is offered.
const UNDO_FOR: Duration = Duration::from_secs(10);
/// How long closing the window may wait for the last deletions.
const CLOSE_WAITS: Duration = Duration::from_secs(2);

/// The chats taken off the list and not yet out of the database.
#[derive(Default)]
pub(super) struct Removed {
    batches: Vec<Batch>,
    last: u64,
}

struct Batch {
    id: u64,
    chats: Vec<Chat>,
    /// The database is deleting them: too late to undo.
    going: bool,
    /// Deletes them when the time is up; dropping it calls that off.
    timer: Option<Task<()>>,
}

impl Removed {
    fn add(&mut self, chats: Vec<Chat>) -> u64 {
        self.last += 1;
        self.batches.push(Batch {
            id: self.last,
            chats,
            going: false,
            timer: None,
        });
        self.last
    }

    fn batch(&mut self, id: u64) -> Option<&mut Batch> {
        self.batches.iter_mut().find(|b| b.id == id)
    }

    /// Whether chat `id` was deleted, as far as the user knows.
    pub(super) fn holds(&self, id: i64) -> bool {
        self.batches
            .iter()
            .any(|b| b.chats.iter().any(|c| c.id == id))
    }

    /// What Undo would bring back: the last deletion that can still be undone.
    fn undoable(&self) -> Option<&Batch> {
        self.batches.iter().rev().find(|b| !b.going)
    }

    fn undo(&mut self) -> Vec<Chat> {
        let id = self.undoable().map(|b| b.id);
        id.map_or_else(Vec::new, |id| self.forget(id))
    }

    /// The time of batch `id` is up: the chats to delete, if it was not undone.
    fn due(&mut self, id: u64) -> Option<Vec<i64>> {
        let batch = self.batch(id).filter(|b| !b.going)?;
        batch.going = true;
        Some(batch.chats.iter().map(|c| c.id).collect())
    }

    /// The database is done with batch `id`, one way or the other.
    fn forget(&mut self, id: u64) -> Vec<Chat> {
        let at = self.batches.iter().position(|b| b.id == id);
        at.map_or_else(Vec::new, |at| self.batches.remove(at).chats)
    }

    /// The batches that can still be undone.
    fn pending(&self) -> Vec<u64> {
        let pending = self.batches.iter().filter(|b| !b.going);
        pending.map(|b| b.id).collect()
    }

    /// Everything the user deleted that may still be in the database.
    fn everything(&self) -> Vec<i64> {
        let chats = self.batches.iter().flat_map(|b| &b.chats);
        chats.map(|c| c.id).collect()
    }
}

impl Shell {
    /// Takes `ids` off the list, and out of the database unless the user undoes it. A reply
    /// being written in one of them stops, and is kept as far as it got.
    pub(crate) fn delete_chats(&mut self, ids: &[i64], cx: &mut Context<Self>) {
        self.close_chat_menu(cx);
        if let Some(reply) = &self.chats.reply
            && reply.chat_id.is_some_and(|id| ids.contains(&id))
        {
            reply.cancel.cancel();
        }
        if self.chats.current.is_some_and(|id| ids.contains(&id)) {
            self.clear_chat(cx);
        }
        let list = std::mem::take(&mut self.chats.list);
        let (gone, kept): (Vec<Chat>, Vec<Chat>) =
            list.into_iter().partition(|c| ids.contains(&c.id));
        self.chats.list = kept;
        self.chats.side.forget(ids);
        self.chat_search.forget(ids);
        if gone.is_empty() {
            return;
        }
        let batch = self.chats.removed.add(gone);
        let timer = cx.background_executor().timer(UNDO_FOR);
        let task = cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |this, cx| this.delete_for_good(batch, cx));
        });
        if let Some(batch) = self.chats.removed.batch(batch) {
            batch.timer = Some(task);
        }
        cx.notify();
    }

    /// Brings back the chats deleted last, if there is still time.
    pub(crate) fn undo_delete(&mut self, cx: &mut Context<Self>) {
        let chats = self.chats.removed.undo();
        if !chats.is_empty() {
            self.list_again(chats, cx);
        }
    }

    /// Whether the user deleted chat `id`, though the database may still have it.
    pub(crate) fn chat_removed(&self, id: i64) -> bool {
        self.chats.removed.holds(id)
    }

    pub(crate) fn can_undo_delete(&self) -> bool {
        self.chats.removed.undoable().is_some()
    }

    fn list_again(&mut self, chats: Vec<Chat>, cx: &mut Context<Self>) {
        self.chats.list.extend(chats);
        let newest = |c: &Chat| std::cmp::Reverse((c.updated_at, c.id));
        self.chats.list.sort_by_key(newest);
        // Their project or model may have gone meanwhile, which only the database knows.
        self.load_chats(cx);
        self.search_chats_again(cx);
        cx.notify();
    }

    fn delete_for_good(&mut self, batch: u64, cx: &mut Context<Self>) {
        let Some(ids) = self.chats.removed.due(batch) else {
            return;
        };
        let deleted = self.db.delete_chats(ids.clone());
        cx.spawn(async move |this, cx| {
            let result = deleted.await;
            let _ = this.update(cx, |this, cx| {
                let chats = this.chats.removed.forget(batch);
                match result {
                    Ok(()) => {
                        this.stars_changed(cx);
                        this.sweep_images(false, cx);
                        this.forget_readings(move |chat, _| ids.contains(&chat), cx);
                    }
                    Err(error) => {
                        this.list_again(chats, cx);
                        this.chats.problem = Some(
                            if ids.len() == 1 {
                                tr!("The chat could not be deleted: {error}.", error)
                            } else {
                                tr!("The chats could not be deleted: {error}.", error)
                            }
                            .into(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Deletes now what could still be undone, before the database is copied.
    pub(crate) fn finish_deletions(&mut self, cx: &mut Context<Self>) {
        for batch in self.chats.removed.pending() {
            self.delete_for_good(batch, cx);
        }
    }

    /// The window is closed, and Undo with it: what the user deleted is gone, not back at the
    /// next start. Anything that does not make it in time stays whole.
    pub(crate) fn delete_at_close(&mut self, cx: &App) {
        let ids = self.chats.removed.everything();
        if !ids.is_empty() {
            let deleted = self.db.delete_chats(ids);
            let _ = cx
                .background_executor()
                .block_with_timeout(CLOSE_WAITS, deleted);
        }
    }

    /// Under the chats, while the last deletion can be undone.
    pub(crate) fn undo_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let batch = self.chats.removed.undoable()?;
        Some(
            super::side::strip(&t)
                .flex()
                .items_center()
                .gap(px(4.))
                .child(div().flex_1().min_w_0().child(count!(
                    batch.chats.len(),
                    "Chat deleted",
                    "{n} chats deleted"
                )))
                .child(text_button(
                    "undo-delete",
                    Some("rotate-ccw"),
                    tr("Undo"),
                    &t,
                    cx.listener(|this, _, _, cx| {
                        this.undo_delete(cx);
                        this.chats.focus_composer = true;
                    }),
                ))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chats(ids: &[i64]) -> Vec<Chat> {
        let chat = |id: &i64| Chat {
            id: *id,
            title: String::new(),
            model_id: None,
            instructions: None,
            context_from: None,
            project_id: None,
            remote_model_id: None,
            pinned: false,
            created_at: 0,
            updated_at: 0,
        };
        ids.iter().map(chat).collect()
    }

    fn ids(chats: &[Chat]) -> Vec<i64> {
        chats.iter().map(|c| c.id).collect()
    }

    #[test]
    fn what_was_undone_is_never_deleted() {
        let mut removed = Removed::default();
        let batch = removed.add(chats(&[1, 2]));
        assert!(removed.holds(1) && !removed.holds(3));
        assert_eq!(ids(&removed.undo()), [1, 2]);
        // The timer fires all the same, and closing asks for what is left.
        assert_eq!(removed.due(batch), None);
        assert!(removed.everything().is_empty());
        assert!(!removed.holds(1));
        assert!(removed.undo().is_empty());
    }

    #[test]
    fn what_is_being_deleted_cannot_be_undone() {
        let mut removed = Removed::default();
        let batch = removed.add(chats(&[1]));
        assert_eq!(removed.due(batch), Some(vec![1]));
        assert!(removed.undoable().is_none());
        assert!(removed.undo().is_empty());
        assert_eq!(removed.due(batch), None, "once is enough");
        // A list read before the deletion must not bring it back.
        assert!(removed.holds(1));
        // It comes back only when the database could not delete it.
        assert_eq!(ids(&removed.forget(batch)), [1]);
        assert!(!removed.holds(1));
    }

    #[test]
    fn deletions_are_undone_one_at_a_time_from_the_last() {
        let mut removed = Removed::default();
        let first = removed.add(chats(&[1]));
        let second = removed.add(chats(&[2, 3]));
        assert_eq!(removed.pending(), [first, second]);
        assert_eq!(ids(&removed.undo()), [2, 3]);
        assert_eq!(removed.undoable().unwrap().id, first);
        let third = removed.add(chats(&[4]));
        assert_eq!(removed.due(first), Some(vec![1]));
        assert_eq!(removed.pending(), [third]);
        // Closing the window finishes both, but not the one undone.
        assert_eq!(removed.everything(), [1, 4]);
    }
}
