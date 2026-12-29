//! Find in the open chat (Ctrl+F). It searches the texts of the messages as they read, not
//! their Markdown, and not what is on screen: only the messages in view are laid out.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use futures::future::{FutureExt, Shared};
use gpui::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, KeyBinding,
    ListOffset, ParentElement, SharedString, Styled, Subscription, Task, Window, actions, canvas,
    div, px,
};
use store::{Message, Role};

use crate::icons::icon;
use crate::markdown_view;
use crate::marks::{Marks, Needle, Reveal};
use crate::shell::{Shell, secondary};
use crate::text::tr;
use crate::text_area::{Edited, Submitted, TextArea};
use crate::theme::Theme;
use crate::widgets::icon_button;

actions!(chat_find, [FindInChat, FindNext, FindPrevious]);

const CONTEXT: &str = "ChatFind";
/// Matches beyond this many are left out. It is above what a letter finds in a long chat, as the
/// search starts from the message on screen and must reach it.
const MAX_HITS: usize = 100_000;

pub(crate) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("ctrl-f", FindInChat, None),
        KeyBinding::new("f3", FindNext, None),
        KeyBinding::new("shift-f3", FindPrevious, None),
        // Over the new line these keys make in the field; so this comes after its bindings.
        KeyBinding::new("shift-enter", FindPrevious, Some("ChatFind > TextArea")),
    ]
}

/// A message's texts, each with the strip it is drawn in.
struct Page {
    message: i64,
    texts: Vec<(usize, String)>,
}

/// Where a match is: the message, the strip of it, and which of the strip's matches it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hit {
    message: i64,
    strip: usize,
    nth: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Hits {
    all: Vec<Hit>,
    /// There are more than [`MAX_HITS`].
    more: bool,
}

pub(super) struct Find {
    pub(super) field: Entity<TextArea>,
    pages: Shared<Task<Arc<[Page]>>>,
    needle: Option<Arc<Needle>>,
    /// What was found, once there was a search.
    hits: Option<Hits>,
    current: Option<usize>,
    /// The message to look from: the first on screen when the search began, then the one that
    /// was stepped to. The jumps made while the words are being typed do not move it.
    from: Option<i64>,
    reveal: Rc<Cell<Reveal>>,
    /// The search in progress; a new one drops it.
    search: Task<()>,
    _field: [Subscription; 2],
}

/// The texts of `messages`: what the user wrote as it is, a reply as its Markdown reads.
fn read(messages: Vec<(i64, Role, String)>) -> Arc<[Page]> {
    messages
        .into_iter()
        .map(|(message, role, content)| {
            let mut texts = Vec::new();
            if role == Role::User {
                texts.push((0, content));
            } else {
                for (ix, strip) in markdown_view::reply_strips(&content).iter().enumerate() {
                    strip.texts(&mut |text| texts.push((ix, text.to_owned())));
                }
            }
            Page { message, texts }
        })
        .collect()
}

fn search(pages: &[Page], needle: &Needle) -> Hits {
    let mut hits = Hits::default();
    for page in pages {
        let mut last = (0, 0);
        for (strip, text) in &page.texts {
            if last.0 != *strip {
                last = (*strip, 0);
            }
            for _ in needle.ranges(text) {
                if hits.all.len() == MAX_HITS {
                    hits.more = true;
                    return hits;
                }
                hits.all.push(Hit {
                    message: page.message,
                    strip: *strip,
                    nth: last.1,
                });
                last.1 += 1;
            }
        }
    }
    hits
}

/// The message at `top` of the list. Scrolled to its end, the list says it is past the last one.
fn first_on_screen(messages: &[Message], top: usize) -> Option<i64> {
    messages.get(top).or(messages.last()).map(|m| m.id)
}

/// The match to start from: the first at or after message `from`, or else the last one.
fn nearest(hits: &[Hit], messages: &[Message], from: usize) -> Option<usize> {
    let after: std::collections::HashSet<i64> = messages.iter().skip(from).map(|m| m.id).collect();
    hits.iter()
        .position(|h| after.contains(&h.message))
        .or(hits.len().checked_sub(1))
}

impl Find {
    pub(super) fn set_theme(&self, theme: Theme, cx: &mut Context<Shell>) {
        self.field
            .update(cx, |field, cx| field.set_theme(theme, cx));
    }

    fn hit(&self) -> Option<Hit> {
        self.hits.as_ref()?.all.get(self.current?).copied()
    }

    /// What to mark in message `id`.
    pub(super) fn marks(&self, id: i64) -> Option<Marks> {
        Some(Marks {
            needle: self.needle.clone()?,
            current: self
                .hit()
                .filter(|h| h.message == id)
                .map(|h| (h.strip, h.nth)),
            reveal: self.reveal.clone(),
        })
    }

    fn count(&self) -> Option<SharedString> {
        self.needle.as_ref()?;
        let hits = self.hits.as_ref()?;
        let Some(current) = self.current else {
            return Some(tr("Not found").into());
        };
        let more = if hits.more { "+" } else { "" };
        let total = format!("{}{more}", hits.all.len());
        Some(tr!("{at} of {total}", at = current + 1, total).into())
    }
}

impl Shell {
    fn read_pages(&self, cx: &Context<Self>) -> Shared<Task<Arc<[Page]>>> {
        let messages: Vec<_> = self
            .chats
            .messages
            .iter()
            .map(|m| (m.id, m.role, m.content.clone()))
            .collect();
        cx.background_executor()
            .spawn(async move { read(messages) })
            .shared()
    }

    pub(crate) fn can_find_in_chat(&self) -> bool {
        self.showing_chats() && self.open_project_id().is_none() && !self.chats.messages.is_empty()
    }

    /// Ctrl+F: opens find, or goes back to its field with the text ready to be replaced.
    pub(crate) fn find_in_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_find_in_chat() {
            return;
        }
        self.chats.chat_menu_open = false;
        cx.notify();
        let top = self.chats.view.logical_scroll_top().item_ix;
        let from = first_on_screen(&self.chats.messages, top);
        if let Some(find) = &mut self.chats.find {
            find.from = from;
            find.field.update(cx, |f, cx| f.select_everything(cx));
            window.focus(find.field.read(cx).focus_handle());
            return;
        }
        let theme = self.theme;
        let field = cx.new(|cx| TextArea::new("Find in this chat".into(), theme, cx));
        let edited = cx.subscribe(&field, |this, _, _: &Edited, cx| this.find_again(true, cx));
        let submitted = cx.subscribe(&field, |this, _, _: &Submitted, cx| {
            this.find_step(true, cx)
        });
        window.focus(field.read(cx).focus_handle());
        self.chats.find = Some(Find {
            field,
            pages: self.read_pages(cx),
            needle: None,
            hits: None,
            current: None,
            from,
            reveal: Rc::default(),
            search: Task::ready(()),
            _field: [edited, submitted],
        });
    }

    pub(super) fn close_find(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.chats.find.take().is_some();
        if open {
            self.chats.focus_composer = true;
            cx.notify();
        }
        open
    }

    /// The messages of the chat changed: what was found may have moved.
    pub(super) fn find_in_changed(&mut self, cx: &mut Context<Self>) {
        if self.chats.find.is_none() {
            return;
        }
        let pages = self.read_pages(cx);
        if let Some(find) = &mut self.chats.find {
            find.pages = pages;
        }
        self.find_again(false, cx);
    }

    /// Searches for what is in the field, and scrolls to the nearest match if `go`.
    fn find_again(&mut self, go: bool, cx: &mut Context<Self>) {
        let Some(find) = &mut self.chats.find else {
            return;
        };
        let Some(needle) = Needle::new(find.field.read(cx).text()).map(Arc::new) else {
            find.needle = None;
            find.hits = None;
            find.current = None;
            find.search = Task::ready(());
            cx.notify();
            return;
        };
        let pages = find.pages.clone();
        let background = cx.background_executor().clone();
        find.search = cx.spawn(async move |this, cx| {
            let pages = pages.await;
            let wanted = needle.clone();
            let hits = background
                .spawn(async move { search(&pages, &wanted) })
                .await;
            let _ = this.update(cx, |this, cx| this.show_hits(needle, hits, go, cx));
        });
    }

    fn show_hits(&mut self, needle: Arc<Needle>, hits: Hits, go: bool, cx: &mut Context<Self>) {
        let messages = &self.chats.messages;
        let Some(find) = &mut self.chats.find else {
            return;
        };
        // The same words again, as the messages changed: the match stays the same one.
        let was = find.hit().filter(|_| !go);
        let from = messages
            .iter()
            .position(|m| Some(m.id) == find.from)
            .unwrap_or(0);
        find.current = was
            .and_then(|h| hits.all.iter().position(|new| *new == h))
            .or_else(|| nearest(&hits.all, messages, from));
        find.needle = Some(needle);
        find.hits = Some(hits);
        if go {
            self.reveal_hit();
        }
        cx.notify();
    }

    /// Goes to the next match or the previous one, around the ends.
    pub(crate) fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(find) = &mut self.chats.find else {
            return;
        };
        let count = find.hits.as_ref().map_or(0, |h| h.all.len());
        let Some(current) = find.current.filter(|_| count > 0) else {
            return;
        };
        find.current = Some(if forward {
            (current + 1) % count
        } else {
            (current + count - 1) % count
        });
        find.from = find.hit().map(|h| h.message);
        self.reveal_hit();
        cx.notify();
    }

    fn reveal_hit(&self) {
        if let Some(find) = &self.chats.find
            && find.current.is_some()
        {
            find.reveal.set(Reveal::Asked);
            // New text must not pull the conversation away from it.
            self.chats.scrolled_up.set(true);
        }
    }

    /// Drawn after the list: sends it to the message of the current match when the frame did
    /// not draw that message. The match itself scrolls into view in the next one.
    pub(super) fn find_follow(&self) -> Option<AnyElement> {
        let find = self.chats.find.as_ref()?;
        let hit = find.hit()?;
        if find.reveal.get() == Reveal::Done {
            return None;
        }
        let item_ix = self
            .chats
            .messages
            .iter()
            .position(|m| m.id == hit.message)?;
        let (reveal, view) = (find.reveal.clone(), self.chats.view.clone());
        let follow = move |_, window: &mut Window, _: &mut gpui::App| match reveal.get() {
            Reveal::Done => {}
            Reveal::Asked => {
                reveal.set(Reveal::Sent);
                view.scroll_to(ListOffset {
                    item_ix,
                    offset_in_item: px(0.),
                });
                window.request_animation_frame();
            }
            // The message is there and the match is not: its text has changed since.
            Reveal::Sent => reveal.set(Reveal::Done),
        };
        Some(
            canvas(follow, |_, (), _, _| {})
                .absolute()
                .size_0()
                .into_any_element(),
        )
    }

    /// The bar under the chat's title while find is open.
    pub(super) fn find_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let find = self.chats.find.as_ref()?;
        let t = self.theme;
        let bar = div()
            .key_context(CONTEXT)
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .pl(px(20.))
            .pr(px(8.))
            .py(px(5.))
            .border_b_1()
            .border_color(t.divider)
            .text_size(px(13.))
            .line_height(px(20.))
            .child(icon("search", 14., t.text_muted))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .px(px(6.))
                    .child(find.field.clone()),
            )
            .children(find.count().map(|count| secondary(&t, count).flex_none()))
            .child(icon_button(
                "find-previous",
                "arrow-up",
                tr("Previous match (Shift+Enter)"),
                &t,
                cx.listener(|this, _, _, cx| this.find_step(false, cx)),
            ))
            .child(icon_button(
                "find-next",
                "arrow-down",
                tr("Next match (Enter)"),
                &t,
                cx.listener(|this, _, _, cx| this.find_step(true, cx)),
            ))
            .child(icon_button(
                "find-close",
                "x",
                tr("Close (Esc)"),
                &t,
                cx.listener(|this, _, _, cx| {
                    this.close_find(cx);
                }),
            ));
        Some(bar.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(messages: &[(i64, Role, &str)]) -> Arc<[Page]> {
        read(
            messages
                .iter()
                .map(|(id, role, text)| (*id, *role, (*text).to_owned()))
                .collect(),
        )
    }

    fn find(pages: &[Page], text: &str) -> Vec<(i64, usize, usize)> {
        search(pages, &Needle::new(text).unwrap())
            .all
            .iter()
            .map(|h| (h.message, h.strip, h.nth))
            .collect()
    }

    #[test]
    fn a_reply_is_searched_as_it_reads_and_a_question_as_it_was_typed() {
        let pages = pages(&[
            (7, Role::User, "a **bold** move"),
            (
                8,
                Role::Assistant,
                "a **bold** move\n\n- bold\n- Bold, **bo**ld\n\n```\nbold\n```",
            ),
        ]);
        assert_eq!(find(&pages, "bold move"), [(8, 0, 0)]);
        assert_eq!(find(&pages, "**bold**"), [(7, 0, 0)]);
        assert_eq!(
            find(&pages, "bold"),
            [
                (7, 0, 0),
                (8, 0, 0),
                (8, 1, 0),
                (8, 2, 0),
                (8, 2, 1),
                (8, 4, 0)
            ]
        );
        assert!(find(&pages, "absent").is_empty());
    }

    #[test]
    fn matches_are_counted_up_to_a_limit() {
        let needle = Needle::new("a").unwrap();
        let hits = |n: usize| search(&pages(&[(1, Role::User, &"a".repeat(n))]), &needle);
        assert!(!hits(MAX_HITS).more);
        let over = hits(MAX_HITS + 1);
        assert!(over.more && over.all.len() == MAX_HITS);
    }

    #[test]
    fn the_search_starts_from_what_is_on_screen() {
        let message = |id| Message {
            id,
            chat_id: 1,
            seq: id,
            role: Role::User,
            content: String::new(),
            reasoning: None,
            status: store::Status::Done,
            tokens_per_second: None,
            created_at: 0,
            images: Vec::new(),
            documents: Vec::new(),
            starred: false,
        };
        let messages: Vec<Message> = (10..14).map(message).collect();
        let hits: Vec<Hit> = [10, 12, 12]
            .into_iter()
            .enumerate()
            .map(|(nth, message)| Hit {
                message,
                strip: 0,
                nth,
            })
            .collect();
        assert_eq!(nearest(&hits, &messages, 0), Some(0));
        assert_eq!(nearest(&hits, &messages, 1), Some(1));
        // Past the last one, and at the end of the list: back to the last.
        assert_eq!(nearest(&hits, &messages, 3), Some(2));
        assert_eq!(nearest(&hits, &messages, 4), Some(2));
        assert_eq!(nearest(&[], &messages, 0), None);

        assert_eq!(first_on_screen(&messages, 1), Some(11));
        assert_eq!(first_on_screen(&messages, 4), Some(13));
        assert_eq!(first_on_screen(&[], 0), None);
    }
}
