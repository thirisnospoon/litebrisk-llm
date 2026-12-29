//! The chats in the side panel: opening one, picking several with Ctrl and Shift, the menu
//! under the right mouse button, and deleting what was picked.

use std::collections::HashSet;

use gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Point, SharedString, Styled, UniformListScrollHandle,
    Window, div, prelude::FluentBuilder, px, uniform_list,
};

use crate::icons::icon;
use crate::projects_page::{Age, SideRow};
use crate::scrollbar::rows_bar;
use crate::shell::Shell;
use crate::text::{count, tr};
use crate::widgets::{ButtonKind, button, context_menu, icon_button, menu, nav_item};

const CHAT_ROW: f32 = 30.;
/// Longer titles are cut in the question before deleting.
const ASKED_TITLE: usize = 40;

#[derive(Default)]
pub(super) struct Side {
    /// The chats picked with Ctrl or Shift.
    picked: HashSet<i64>,
    /// Where a Shift click counts from.
    anchor: Option<i64>,
    menu: Option<RowMenu>,
    /// The chats the user asked to delete and has not confirmed yet.
    deleting: Vec<i64>,
    scroll: UniformListScrollHandle,
}

struct RowMenu {
    at: Point<Pixels>,
    chats: Vec<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pick {
    /// Ctrl: one more or one less.
    Toggle,
    /// Shift: from the last one clicked to this one.
    Range,
    /// Ctrl and Shift: the same, added to what is picked.
    AddRange,
}

impl Side {
    /// Picks `id` the way File Explorer does: the chat that is `open` counts as picked when
    /// nothing else is. `listed` are the chats as the panel shows them.
    fn pick(&mut self, id: i64, how: Pick, open: Option<i64>, listed: &[i64]) {
        let place = |id: i64| listed.iter().position(|c| *c == id);
        if how == Pick::Toggle {
            if self.picked.is_empty() {
                self.picked.extend(open);
                self.picked.insert(id);
            } else if !self.picked.remove(&id) {
                self.picked.insert(id);
            }
            self.anchor = Some(id);
            return;
        }
        let from = self
            .anchor
            .filter(|a| place(*a).is_some())
            .or(open)
            .unwrap_or(id);
        let (Some(a), Some(b)) = (place(from), place(id)) else {
            return;
        };
        if how == Pick::Range {
            self.picked.clear();
        }
        self.picked.extend(&listed[a.min(b)..=a.max(b)]);
        self.anchor = Some(from);
    }

    /// The picked chats the panel shows, in its order. One in a folded project is left out:
    /// nothing happens to a chat the user cannot see.
    fn picked_of(&self, listed: &[i64]) -> Vec<i64> {
        listed
            .iter()
            .copied()
            .filter(|id| self.picked.contains(id))
            .collect()
    }

    pub(super) fn close_menu(&mut self) {
        self.menu = None;
    }

    fn forget(&mut self, gone: &[i64]) {
        self.picked.retain(|id| !gone.contains(id));
    }
}

impl Shell {
    /// The chat on screen, if a chat is.
    fn open_chat_id(&self) -> Option<i64> {
        let here = self.showing_chats() && self.open_project_id().is_none();
        self.chats.current.filter(|_| here)
    }

    /// The chats the side panel shows, from the top.
    fn chats_shown(&self) -> Vec<i64> {
        self.side_rows()
            .iter()
            .filter_map(|row| match row {
                SideRow::Chat(id, _) => Some(*id),
                SideRow::Project(_) | SideRow::When(_) => None,
            })
            .collect()
    }

    /// The projects and chats in the side panel, newest first.
    pub(crate) fn chat_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows = self.side_rows();
        let list = uniform_list(
            "chats",
            rows.len(),
            cx.processor(
                move |this: &mut Shell, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|ix| match *rows.get(ix)? {
                            SideRow::Project(id) => this.project_row(id, cx),
                            SideRow::When(age) => Some(this.age_row(age)),
                            SideRow::Chat(id, nested) => this.chat_row(id, nested, cx),
                        })
                        .collect::<Vec<_>>()
                },
            ),
        )
        .track_scroll(self.chats.side.scroll.clone())
        .flex_1();
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(list)
            .child(rows_bar(&self.chats.side.scroll, &self.theme))
    }

    fn age_row(&self, age: Age) -> AnyElement {
        div()
            .h(px(CHAT_ROW))
            .px(px(8.))
            .pb(px(4.))
            .flex()
            .items_end()
            .text_size(px(11.))
            .text_color(self.theme.text_muted)
            .child(age.label())
            .into_any_element()
    }

    fn chat_row(&self, id: i64, nested: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let chat = self.chats.list.iter().find(|c| c.id == id)?;
        let picked = self.chats.side.picked.contains(&id);
        let title = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .overflow_hidden()
                    .child(SharedString::from(chat.title.clone())),
            )
            .when(picked, |d| d.child(icon("check", 14., t.text)));
        let under_menu = self
            .chats
            .side
            .menu
            .as_ref()
            .is_some_and(|m| m.chats.contains(&id));
        Some(
            nav_item(
                ("chat", id as u64),
                chat.pinned.then_some("pin"),
                title,
                picked || under_menu || self.open_chat_id() == Some(id),
                &t,
                cx.listener(move |this, e: &ClickEvent, window, cx| {
                    this.chat_clicked(id, e, window, cx)
                }),
            )
            .h(px(CHAT_ROW))
            .when(nested, |d| d.pl(px(30.)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    this.open_row_menu(id, e.position, window, cx)
                }),
            )
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                this.chat_row_key(id, e, window, cx)
            }))
            .into_any_element(),
        )
    }

    fn chat_clicked(
        &mut self,
        id: i64,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let held = click.modifiers();
        let how = match (held.control, held.shift) {
            (false, false) => {
                let side = &mut self.chats.side;
                side.picked.clear();
                side.deleting.clear();
                side.anchor = Some(id);
                self.show_chats(cx);
                self.open_chat(id, window, cx);
                return;
            }
            (true, false) => Pick::Toggle,
            (false, true) => Pick::Range,
            (true, true) => Pick::AddRange,
        };
        let (open, listed) = (self.open_chat_id(), self.chats_shown());
        self.chats.side.deleting.clear();
        self.chats.side.pick(id, how, open, &listed);
        cx.notify();
    }

    /// Delete asks to delete the row's chat, or all that are picked; Ctrl+A picks them all.
    fn chat_row_key(
        &mut self,
        id: i64,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        match key.key.as_str() {
            "delete" if !key.modifiers.modified() => {
                let chats = self.acted_on(id);
                self.ask_delete(chats, window, cx);
            }
            "a" if key.modifiers.control && key.modifiers.number_of_modifiers() == 1 => {
                self.chats.side.picked = self.chats_shown().into_iter().collect();
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// What an action on the row of `id` is about: everything picked when it is one of them,
    /// otherwise that chat alone.
    fn acted_on(&self, id: i64) -> Vec<i64> {
        let picked = self.chats.side.picked_of(&self.chats_shown());
        if picked.contains(&id) {
            picked
        } else {
            vec![id]
        }
    }

    pub(crate) fn open_row_menu(
        &mut self,
        id: i64,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chats = self.acted_on(id);
        let side = &mut self.chats.side;
        if !side.picked.contains(&id) {
            side.picked.clear();
        }
        side.deleting.clear();
        side.menu = Some(RowMenu { at, chats });
        window.focus(&self.menu_focus);
        cx.notify();
    }

    /// The menu under the right mouse button, while it is open.
    pub(crate) fn row_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.chats.side.menu.as_ref()?;
        let items = self.chat_items(&open.chats, Vec::new(), Self::ask_delete, cx);
        Some(
            context_menu(
                open.at,
                &self.menu_focus,
                menu(&self.theme, 232., items),
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.chats.side.close_menu();
                    cx.notify();
                }),
            )
            .into_any_element(),
        )
    }

    fn ask_delete(&mut self, chats: Vec<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let side = &mut self.chats.side;
        side.close_menu();
        side.deleting = chats;
        // Enter confirms and Esc keeps them.
        window.focus(&self.menu_focus);
        cx.notify();
    }

    fn delete_asked(&mut self, cx: &mut Context<Self>) {
        let chats = std::mem::take(&mut self.chats.side.deleting);
        self.chats.focus_composer = true;
        self.delete_chats(chats, cx);
    }

    /// Under the list while chats are picked or about to be deleted.
    pub(crate) fn side_actions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let side = &self.chats.side;
        let strip = div()
            .flex_none()
            .my(px(4.))
            .px(px(8.))
            .py(px(6.))
            .rounded(px(6.))
            .bg(t.bg)
            .border_1()
            .border_color(t.divider)
            .text_size(px(13.));
        if let Some(first) = side.deleting.first() {
            let title = self.chats.list.iter().find(|c| c.id == *first);
            let question = if side.deleting.len() == 1 {
                tr!(
                    "Delete \u{201c}{title}\u{201d} and its messages?",
                    title = short(title.map_or("", |c| &c.title))
                )
            } else {
                count!(
                    side.deleting.len(),
                    "Delete this chat and its messages?",
                    "Delete {n} chats and their messages?"
                )
            };
            return Some(
                strip
                    .track_focus(&self.menu_focus)
                    .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                        // On one of the buttons Enter is for the button.
                        if e.keystroke.key == "enter" && this.menu_focus.is_focused(window) {
                            this.delete_asked(cx);
                            cx.stop_propagation();
                        }
                    }))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(question)
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(button(
                                "picked-delete-confirm",
                                tr("Delete"),
                                ButtonKind::Danger,
                                &t,
                                cx.listener(|this, _, _, cx| this.delete_asked(cx)),
                            ))
                            .child(button(
                                "picked-delete-cancel",
                                tr("Keep"),
                                ButtonKind::Secondary,
                                &t,
                                cx.listener(|this, _, _, cx| {
                                    this.side_escape(cx);
                                }),
                            )),
                    )
                    .into_any_element(),
            );
        }
        let picked = side.picked_of(&self.chats_shown());
        if picked.is_empty() {
            return None;
        }
        let label = count!(picked.len(), "1 chat selected", "{n} chats selected");
        Some(
            strip
                .flex()
                .items_center()
                .gap(px(4.))
                .child(div().flex_1().min_w_0().child(label))
                .child(icon_button(
                    "picked-delete",
                    "trash-2",
                    tr("Delete"),
                    &t,
                    cx.listener(move |this, _, window, cx| {
                        this.ask_delete(picked.clone(), window, cx)
                    }),
                ))
                .child(icon_button(
                    "picked-clear",
                    "x",
                    tr("Clear selection"),
                    &t,
                    cx.listener(|this, _, _, cx| {
                        this.side_escape(cx);
                    }),
                ))
                .into_any_element(),
        )
    }

    /// Esc closes the menu, then the question, then clears the selection. Returns whether
    /// there was one of them.
    pub(crate) fn side_escape(&mut self, cx: &mut Context<Self>) -> bool {
        let side = &mut self.chats.side;
        let had = if side.menu.take().is_some() {
            true
        } else if !side.deleting.is_empty() {
            side.deleting.clear();
            true
        } else {
            let some = !side.picked.is_empty();
            side.picked.clear();
            some
        };
        if had {
            self.chats.focus_composer = true;
            cx.notify();
        }
        had
    }

    pub(super) fn delete_chats(&mut self, ids: Vec<i64>, cx: &mut Context<Self>) {
        if let Some(reply) = &self.chats.reply
            && reply.chat_id.is_some_and(|id| ids.contains(&id))
        {
            reply.cancel.cancel();
        }
        if self.chats.current.is_some_and(|id| ids.contains(&id)) {
            self.clear_chat(cx);
            self.chats.focus_composer = true;
        }
        let deleted = self.db.delete_chats(ids.clone());
        cx.spawn(async move |this, cx| {
            let result = deleted.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        this.chats.list.retain(|c| !ids.contains(&c.id));
                        this.chats.side.forget(&ids);
                        this.chat_search.forget(&ids);
                        this.stars_changed(cx);
                        this.sweep_images(false, cx);
                        this.forget_readings(move |chat, _| ids.contains(&chat), cx);
                    }
                    Err(error) => {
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
}

fn short(title: &str) -> String {
    let mut cut: String = title.chars().take(ASKED_TITLE).collect();
    if cut.len() < title.len() {
        cut.truncate(cut.trim_end().len());
        cut.push('\u{2026}');
    }
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTED: [i64; 5] = [9, 7, 5, 3, 1];

    fn picked(side: &Side) -> Vec<i64> {
        side.picked_of(&LISTED)
    }

    #[test]
    fn ctrl_adds_to_the_open_chat_and_takes_away() {
        let mut side = Side::default();
        side.pick(3, Pick::Toggle, Some(9), &LISTED);
        assert_eq!(picked(&side), [9, 3]);
        side.pick(9, Pick::Toggle, Some(9), &LISTED);
        assert_eq!(picked(&side), [3]);
        // The open chat alone is picked, not dropped.
        let mut side = Side::default();
        side.pick(9, Pick::Toggle, Some(9), &LISTED);
        assert_eq!(picked(&side), [9]);
        let mut side = Side::default();
        side.pick(5, Pick::Toggle, None, &LISTED);
        assert_eq!(picked(&side), [5]);
    }

    #[test]
    fn shift_picks_a_range_from_the_same_place_each_time() {
        let mut side = Side::default();
        side.pick(5, Pick::Range, Some(9), &LISTED);
        assert_eq!(picked(&side), [9, 7, 5]);
        side.pick(7, Pick::Range, Some(9), &LISTED);
        assert_eq!(picked(&side), [9, 7]);
        side.pick(1, Pick::Toggle, Some(9), &LISTED);
        side.pick(3, Pick::AddRange, Some(9), &LISTED);
        assert_eq!(picked(&side), [9, 7, 3, 1]);
        // Upwards works too, and with nothing to count from it is the one chat.
        side.pick(5, Pick::Range, Some(9), &LISTED);
        assert_eq!(picked(&side), [5, 3, 1]);
        let mut side = Side::default();
        side.pick(3, Pick::Range, None, &LISTED);
        assert_eq!(picked(&side), [3]);
    }

    #[test]
    fn a_chat_that_is_not_shown_is_not_acted_on() {
        let mut side = Side::default();
        side.pick(5, Pick::Range, Some(9), &LISTED);
        assert_eq!(side.picked_of(&[9, 5]), [9, 5]);
        // The place to count from left the list.
        side.pick(1, Pick::Range, None, &[7, 5, 3, 1]);
        assert_eq!(picked(&side), [1]);
        side.forget(&[1]);
        assert!(picked(&side).is_empty());
    }

    #[test]
    fn long_titles_are_cut_between_characters() {
        assert_eq!(short("Аренда"), "Аренда");
        let cut = short(&"ж".repeat(60));
        assert_eq!(cut.chars().count(), ASKED_TITLE + 1);
    }
}
