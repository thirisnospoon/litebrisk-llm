//! Search chats: the side panel's field, and the chats whose title or messages contain
//! the words typed, in place of the chat list while there are words (ADR 0006, schema 7).
//! The search runs on the database thread against the full-text index; nothing leaves the
//! computer and nothing is logged.

use std::ops::Range;
use std::time::Duration;

use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, HighlightStyle, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, StyledText, Subscription, Window, div,
    prelude::FluentBuilder, px,
};
use store::{Found, MATCH_END, MATCH_START};

use crate::icons::icon;
use crate::scrollbar::scroll_area;
use crate::shell::{Shell, secondary};
use crate::text::tr;
use crate::text_area::{Edited, Submitted, TextArea};
use crate::theme::Theme;

/// The index answers in milliseconds; the pause only spares a search per letter.
const TYPING_PAUSE: Duration = Duration::from_millis(150);

pub(crate) struct ChatSearch {
    pub(crate) field: Entity<TextArea>,
    /// The words the results are for; empty when not searching.
    words: String,
    results: Results,
    /// Counts edits, so only the last pause in typing searches.
    typed: u64,
    /// Answers to older words are dropped.
    generation: u64,
    _field: [Subscription; 2],
}

enum Results {
    None,
    Searching,
    Found(Vec<Found>),
    Failed(SharedString),
}

impl ChatSearch {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Shell>) -> Self {
        let field = cx.new(|cx| TextArea::new("Search chats".into(), theme, cx));
        let edited = cx.subscribe(&field, |this, _, _: &Edited, cx| this.chat_search_typed(cx));
        let submitted = cx.subscribe(&field, |this, _, _: &Submitted, cx| {
            this.run_chat_search(cx)
        });
        Self {
            field,
            words: String::new(),
            results: Results::None,
            typed: 0,
            generation: 0,
            _field: [edited, submitted],
        }
    }

    /// Deleted chats leave the results.
    pub(crate) fn forget(&mut self, gone: &[i64]) {
        if let Results::Found(found) = &mut self.results {
            found.retain(|f| !gone.contains(&f.chat_id));
        }
    }

    pub(crate) fn active(&self) -> bool {
        !self.words.is_empty()
    }
}

impl Shell {
    /// Ctrl+K: to the search field.
    pub(crate) fn focus_chat_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(self.chat_search.field.read(cx).focus_handle());
        cx.notify();
    }

    /// Esc with words in the field: they are cleared and the chat list comes back.
    pub(crate) fn clear_chat_search(&mut self, cx: &mut Context<Self>) -> bool {
        let empty = self.chat_search.field.read(cx).text().is_empty();
        if empty && !self.chat_search.active() {
            return false;
        }
        self.chat_search
            .field
            .update(cx, |field, cx| field.set_text("", cx));
        self.chat_search.words.clear();
        self.chat_search.results = Results::None;
        self.chat_search.generation += 1;
        cx.notify();
        true
    }

    fn chat_search_typed(&mut self, cx: &mut Context<Self>) {
        self.chat_search.typed += 1;
        let typed = self.chat_search.typed;
        let pause = cx.background_executor().timer(TYPING_PAUSE);
        cx.spawn(async move |this, cx| {
            pause.await;
            let _ = this.update(cx, |this, cx| {
                if this.chat_search.typed == typed {
                    this.run_chat_search(cx);
                }
            });
        })
        .detach();
    }

    fn run_chat_search(&mut self, cx: &mut Context<Self>) {
        let words = self.chat_search.field.read(cx).text().trim().to_owned();
        if words == self.chat_search.words && !matches!(self.chat_search.results, Results::None) {
            return;
        }
        self.chat_search.generation += 1;
        let generation = self.chat_search.generation;
        self.chat_search.words = words.clone();
        if words.is_empty() {
            self.chat_search.results = Results::None;
            cx.notify();
            return;
        }
        if matches!(self.chat_search.results, Results::None) {
            self.chat_search.results = Results::Searching;
        }
        let search = self.db.search_chats(words);
        cx.spawn(async move |this, cx| {
            let result = search.await;
            let _ = this.update(cx, |this, cx| {
                if this.chat_search.generation != generation {
                    return;
                }
                this.chat_search.results = match result {
                    Ok(mut found) => {
                        found.retain(|f| !this.chat_removed(f.chat_id));
                        Results::Found(found)
                    }
                    Err(error) => Results::Failed(tr!("Search failed: {error}.", error).into()),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Runs the search on screen once more, after chats came back.
    pub(crate) fn search_chats_again(&mut self, cx: &mut Context<Self>) {
        if self.chat_search.active() {
            self.chat_search.results = Results::None;
            self.run_chat_search(cx);
        }
    }

    /// The field above the chats in the side panel.
    pub(crate) fn chat_search_field(&self) -> AnyElement {
        let t = self.theme;
        div()
            .mx(px(2.))
            .mb(px(4.))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(5.))
            .rounded(px(6.))
            .border_1()
            .border_color(t.divider)
            .bg(t.bg)
            .text_size(px(13.))
            .line_height(px(20.))
            .child(icon("search", 14., t.text_muted))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(self.chat_search.field.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(11.))
                    .text_color(t.text_muted)
                    .child("Ctrl+K"),
            )
            .into_any_element()
    }

    /// The chats found, in place of the chat list while there are words in the field.
    pub(crate) fn chat_search_results(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let note = |text: SharedString| div().px(px(8.)).py(px(6.)).child(secondary(&t, text));
        let body = match &self.chat_search.results {
            Results::None | Results::Searching => note(tr("Searching\u{2026}").into()),
            Results::Failed(problem) => note(problem.clone()),
            Results::Found(found) if found.is_empty() => note(
                tr!(
                    "No chat contains \u{201c}{query}\u{201d}.",
                    query = self.chat_search.words
                )
                .into(),
            ),
            Results::Found(found) => div().flex().flex_col().gap(px(2.)).children(
                found
                    .iter()
                    .enumerate()
                    .map(|(ix, f)| self.found_row(ix, f, &t, cx)),
            ),
        };
        scroll_area("chat-search-results", &self.theme, |d| d.child(body)).into_any_element()
    }

    fn found_row(&self, ix: usize, found: &Found, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (hover, press) = (t.hover, t.press);
        let (chat, message) = (found.chat_id, found.message_id);
        let here = self.showing_chats() && self.chats_current() == Some(chat);
        let snippet = found.snippet.as_deref().map(|s| {
            let (text, marks) = marked(s);
            StyledText::new(SharedString::from(text)).with_highlights(marks.into_iter().map(
                |range| {
                    (
                        range,
                        HighlightStyle {
                            color: Some(t.text),
                            font_weight: Some(FontWeight::SEMIBOLD),
                            ..HighlightStyle::default()
                        },
                    )
                },
            ))
        });
        div()
            .id(("found", ix))
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(8.))
            .py(px(6.))
            .rounded(px(6.))
            .cursor_pointer()
            .when(here, |d| d.bg(t.selected))
            .when(!here, |d| {
                d.hover(move |s| s.bg(hover)).active(move |s| s.bg(press))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_chat_at(chat, message, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    this.open_row_menu(chat, e.position, window, cx)
                }),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(SharedString::from(found.title.clone())),
            )
            .children(snippet.map(|s| {
                div()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(t.text_muted)
                    .max_h(px(32.))
                    .overflow_hidden()
                    .child(s)
            }))
            .into_any_element()
    }
}

/// The snippet without its match marks, on one line, and where the marked words are in it.
fn marked(snippet: &str) -> (String, Vec<Range<usize>>) {
    let mut text = String::with_capacity(snippet.len());
    let mut marks = Vec::new();
    let mut start = None;
    for c in snippet.chars() {
        match c {
            MATCH_START => start = Some(text.len()),
            MATCH_END => {
                if let Some(s) = start.take()
                    && s < text.len()
                {
                    marks.push(s..text.len());
                }
            }
            c if c.is_whitespace() => {
                if !text.ends_with(' ') {
                    text.push(' ');
                }
            }
            c => text.push(c),
        }
    }
    (text, marks)
}

#[cfg(test)]
mod tests {
    use super::marked;

    #[test]
    fn marks_become_ranges_on_one_line() {
        let (text, marks) = marked("SQLite keeps\n\none \u{2}файл\u{3}, \u{2}OK\u{3}");
        assert_eq!(text, "SQLite keeps one файл, OK");
        assert_eq!(&text[marks[0].clone()], "файл");
        assert_eq!(&text[marks[1].clone()], "OK");
        // An unclosed or empty mark is dropped.
        assert!(marked("a\u{2}b").1.is_empty());
        assert!(marked("a\u{2}\u{3}b").1.is_empty());
        assert_eq!(marked("\u{3}x").0, "x");
    }
}
