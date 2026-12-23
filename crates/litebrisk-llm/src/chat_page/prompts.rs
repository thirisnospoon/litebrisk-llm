//! Saved prompts: `/` in the empty message box lists them, and choosing one puts its text
//! there.

use gpui::{
    AnyElement, AppContext, Context, Corner, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, Styled, Subscription, Window, anchored, deferred, div,
    prelude::FluentBuilder, px,
};
use store::{MAX_PROMPT, Prompt};

use crate::format;
use crate::shell::{Shell, secondary};
use crate::text::tr;
use crate::text_area::{Submitted, TextArea};
use crate::theme::Theme;
use crate::widgets::{ButtonKind, button, icon_button, menu, menu_item};

/// More are found by typing after the `/`.
const SHOWN: usize = 8;

#[derive(Default)]
pub(super) struct Prompts {
    list: Vec<Prompt>,
    /// The row of the open list that Enter takes.
    chosen: usize,
    /// Closed until the user types again, so that a message that looks like a search for a
    /// prompt, or a prompt that begins with a slash, can be sent.
    closed: bool,
    form: Option<Form>,
}

/// A prompt being written: a new one without an `id`.
struct Form {
    id: Option<i64>,
    field: Entity<TextArea>,
    /// Its change is on the way to the database, so a second Enter must not repeat it.
    saving: bool,
    _enter: Subscription,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Use(i64),
    New,
}

/// What the list shows while `typed` is in the message box; nothing unless it is a `/` and
/// at most one word, so that a message can begin with a slash.
fn rows(prompts: &[Prompt], typed: &str) -> Vec<Row> {
    let Some(word) = typed.strip_prefix('/') else {
        return Vec::new();
    };
    if word.contains(char::is_whitespace) {
        return Vec::new();
    }
    let word = word.to_lowercase();
    prompts
        .iter()
        .filter(|p| p.text.to_lowercase().contains(&word))
        .take(SHOWN)
        .map(|p| Row::Use(p.id))
        .chain(word.is_empty().then_some(Row::New))
        .collect()
}

impl Prompts {
    pub(super) fn set_theme(&self, theme: Theme, cx: &mut Context<Shell>) {
        if let Some(form) = &self.form {
            form.field.update(cx, |f, cx| f.set_theme(theme, cx));
        }
    }
}

impl Shell {
    pub(crate) fn load_prompts(&mut self, cx: &mut Context<Self>) {
        let prompts = self.db.prompts();
        cx.spawn(async move |this, cx| {
            let result = prompts.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(list) => this.chats.prompts.list = list,
                    Err(error) => {
                        this.chats.problem = Some(
                            tr!("The saved prompts could not be read: {error}.", error).into(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn prompt_rows(&self, cx: &Context<Self>) -> Vec<Row> {
        if self.chats.prompts.closed || self.chats.editing.is_some() {
            return Vec::new();
        }
        rows(
            &self.chats.prompts.list,
            self.chats.composer.read(cx).text(),
        )
    }

    /// Moves the choice in the open list; false when there is none.
    pub(super) fn move_prompt_choice(&mut self, down: bool, cx: &mut Context<Self>) -> bool {
        let count = self.prompt_rows(cx).len();
        if count == 0 {
            return false;
        }
        let chosen = self.chats.prompts.chosen.min(count - 1);
        self.chats.prompts.chosen = if down {
            (chosen + 1).min(count - 1)
        } else {
            chosen.saturating_sub(1)
        };
        cx.notify();
        true
    }

    /// Enter in the message box: takes the chosen row; false when there is no list.
    pub(super) fn take_chosen_prompt(&mut self, cx: &mut Context<Self>) -> bool {
        let rows = self.prompt_rows(cx);
        let Some(row) = rows
            .get(self.chats.prompts.chosen)
            .or_else(|| rows.last())
            .copied()
        else {
            return false;
        };
        self.take_prompt(row, cx);
        true
    }

    fn take_prompt(&mut self, row: Row, cx: &mut Context<Self>) {
        let text = match row {
            Row::Use(id) => self
                .chats
                .prompts
                .list
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.text.clone())
                .unwrap_or_default(),
            Row::New => {
                self.write_prompt(None, cx);
                return;
            }
        };
        self.chats.prompts.closed = true;
        self.chats
            .composer
            .update(cx, |composer, cx| composer.set_text(&text, cx));
        self.chats.focus_composer = true;
        cx.notify();
    }

    /// Opens the form for a new prompt, or for a saved one.
    fn write_prompt(&mut self, prompt: Option<&Prompt>, cx: &mut Context<Self>) {
        let theme = self.theme;
        let field = cx.new(|cx| {
            let mut field = TextArea::new(
                "For example: Translate into Ukrainian, keep the tone:".into(),
                theme,
                cx,
            );
            field.set_text(prompt.map_or("", |p| p.text.as_str()), cx);
            field
        });
        let enter = cx.subscribe(&field, |this, _, _: &Submitted, cx| this.save_prompt(cx));
        self.chats.prompts.form = Some(Form {
            id: prompt.map(|p| p.id),
            field,
            saving: false,
            _enter: enter,
        });
        self.chats.focus_prompt = true;
        self.clear_slash(cx);
    }

    fn clear_slash(&mut self, cx: &mut Context<Self>) {
        self.chats.prompts.chosen = 0;
        self.chats
            .composer
            .update(cx, |composer, cx| composer.set_text("", cx));
        cx.notify();
    }

    /// Esc: closes the list and leaves what was typed; false when it is not open.
    pub(super) fn close_prompt_list(&mut self, cx: &mut Context<Self>) -> bool {
        if self.prompt_rows(cx).is_empty() {
            return false;
        }
        self.chats.prompts.closed = true;
        cx.notify();
        true
    }

    /// The user typed in the message box: the list may open again, from its first row.
    pub(super) fn composer_edited(&mut self) {
        self.chats.prompts.closed = false;
        self.chats.prompts.chosen = 0;
    }

    pub(super) fn close_prompt_form(&mut self, cx: &mut Context<Self>) -> bool {
        if self.chats.prompts.form.take().is_none() {
            return false;
        }
        self.chats.focus_composer = true;
        cx.notify();
        true
    }

    /// The form's field takes the keyboard once it is asked to, at the next render.
    pub(super) fn focus_prompt_if_asked(&mut self, window: &mut Window, cx: &Context<Self>) {
        if std::mem::take(&mut self.chats.focus_prompt)
            && let Some(form) = &self.chats.prompts.form
        {
            window.focus(form.field.read(cx).focus_handle());
        }
    }

    fn save_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.chats.prompts.form else {
            return;
        };
        let (id, text) = (form.id, form.field.read(cx).text().to_owned());
        if text.trim().len() > MAX_PROMPT {
            self.chats.problem = Some(
                tr!(
                    "The prompt was not saved: it is longer than {limit}.",
                    limit = format::bytes(MAX_PROMPT as u64)
                )
                .into(),
            );
            cx.notify();
        } else if !text.trim().is_empty() {
            self.change_prompt(|db| db.save_prompt(id, &text), cx);
        }
    }

    fn delete_prompt(&mut self, id: i64, cx: &mut Context<Self>) {
        self.change_prompt(|db| db.delete_prompt(id), cx);
    }

    /// Closes the form once the change is in the database; if it failed the form stays, with
    /// what was typed.
    fn change_prompt<F>(&mut self, change: impl FnOnce(&store::Db) -> F, cx: &mut Context<Self>)
    where
        F: Future<Output = Result<(), store::DbError>> + 'static,
    {
        let Some(form) = self.chats.prompts.form.as_mut().filter(|f| !f.saving) else {
            return;
        };
        form.saving = true;
        let field = form.field.entity_id();
        let change = change(&self.db);
        cx.spawn(async move |this, cx| {
            let result = change.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => {
                    // The user may have closed it meanwhile, and opened another.
                    if this
                        .chats
                        .prompts
                        .form
                        .as_ref()
                        .is_some_and(|f| f.field.entity_id() == field)
                    {
                        this.close_prompt_form(cx);
                    }
                    this.load_prompts(cx);
                }
                Err(error) => {
                    if let Some(form) = &mut this.chats.prompts.form
                        && form.field.entity_id() == field
                    {
                        form.saving = false;
                    }
                    this.chats.problem =
                        Some(tr!("The prompt was not saved: {error}.", error).into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The list over the message box, whose parent must be `relative()`. The keyboard stays
    /// in the message box, where typing narrows the list.
    pub(super) fn prompt_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let rows = self.prompt_rows(cx);
        if rows.is_empty() {
            return None;
        }
        let chosen = self.chats.prompts.chosen.min(rows.len() - 1);
        let items = rows
            .into_iter()
            .enumerate()
            .filter_map(|(ix, row)| {
                let take = cx.listener(move |this, _, _, cx| this.take_prompt(row, cx));
                let item = match row {
                    Row::New => menu_item("prompt-new", Some("plus"), tr("New prompt"), &t, take)
                        .into_any_element(),
                    Row::Use(id) => {
                        let prompt = self.chats.prompts.list.iter().find(|p| p.id == id)?;
                        let first_line = prompt.text.lines().next().unwrap_or_default();
                        div()
                            .flex()
                            .items_center()
                            .child(
                                menu_item(
                                    ("prompt", id as u64),
                                    Some("message-square"),
                                    div()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(SharedString::from(first_line.to_owned())),
                                    &t,
                                    take,
                                )
                                .flex_1()
                                .min_w_0(),
                            )
                            .child(icon_button(
                                ("prompt-edit", id as u64),
                                "pencil",
                                tr("Edit prompt"),
                                &t,
                                cx.listener(move |this, _, _, cx| {
                                    let prompt = this
                                        .chats
                                        .prompts
                                        .list
                                        .iter()
                                        .find(|p| p.id == id)
                                        .cloned();
                                    this.write_prompt(prompt.as_ref(), cx);
                                }),
                            ))
                            .into_any_element()
                    }
                };
                Some(
                    div()
                        .rounded(px(6.))
                        .when(ix == chosen, |d| d.bg(t.selected))
                        .child(item)
                        .into_any_element(),
                )
            })
            .collect();
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .child(
                    deferred(
                        anchored()
                            .anchor(Corner::BottomLeft)
                            .snap_to_window_with_margin(px(8.))
                            .child(div().mb(px(6.)).occlude().child(menu(&t, 420., items))),
                    )
                    .with_priority(1),
                )
                .into_any_element(),
        )
    }

    pub(super) fn prompt_form(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let form = self.chats.prompts.form.as_ref()?;
        let delete = form.id.map(|id| {
            button(
                "prompt-delete",
                tr("Delete prompt"),
                ButtonKind::Secondary,
                &t,
                cx.listener(move |this, _, _, cx| this.delete_prompt(id, cx)),
            )
        });
        Some(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(12.))
                .rounded(px(8.))
                .border_1()
                .border_color(t.divider)
                .bg(t.panel)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if form.id.is_some() {
                            tr("Edit prompt")
                        } else {
                            tr("New prompt")
                        }),
                )
                .child(secondary(
                    &t,
                    tr(
                        "Text you send often. Type / in the empty message box to put it there; the \
                         list shows its first line.",
                    ),
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(t.divider)
                        .bg(t.bg)
                        .line_height(px(22.))
                        .child(form.field.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(button(
                            "prompt-save",
                            tr("Save"),
                            ButtonKind::Primary,
                            &t,
                            cx.listener(|this, _, _, cx| this.save_prompt(cx)),
                        ))
                        .child(button(
                            "prompt-cancel",
                            tr("Cancel"),
                            ButtonKind::Secondary,
                            &t,
                            cx.listener(|this, _, _, cx| {
                                this.close_prompt_form(cx);
                            }),
                        ))
                        .children(delete)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(secondary(&t, tr("Enter saves, Shift+Enter adds a line."))),
                        ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slash_and_one_word_list_the_prompts_that_have_it() {
        let prompt = |id, text: &str| Prompt {
            id,
            text: text.into(),
        };
        let prompts = [prompt(1, "Переведи:"), prompt(2, "Explain\nsimply")];
        assert_eq!(rows(&prompts, "/"), [Row::Use(1), Row::Use(2), Row::New]);
        assert_eq!(rows(&prompts, "/ПЕРЕ"), [Row::Use(1)]);
        assert_eq!(rows(&prompts, "/simply"), [Row::Use(2)]);
        assert_eq!(rows(&prompts, "/usr/bin"), []);
        assert_eq!(rows(&prompts, "/ "), []);
        assert_eq!(rows(&prompts, "a/"), []);
        assert_eq!(rows(&[], "/"), [Row::New]);
        let many: Vec<Prompt> = (0..20).map(|i| prompt(i, "same")).collect();
        assert_eq!(rows(&many, "/same").len(), SHOWN);
    }
}
