//! What a chat's menu does with the chat itself: a new name, and a copy as a file.

use std::fmt::Write as _;
use std::io;

use documents::{Section, Text};
use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, SharedString, Subscription, Window,
};
use store::{Message, Role};

use crate::shell::Shell;
use crate::text::{count, tr};
use crate::text_area::{Submitted, TextArea};
use crate::widgets::menu_item;

/// Longer titles are cut everywhere they are shown.
const MAX_TITLE: usize = 120;
const MAX_FILE_NAME: usize = 80;

/// What a chat is saved as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Markdown,
    Word,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Self::Markdown => "md",
            Self::Word => "docx",
        }
    }
}

/// The chat being renamed, the field with its new title, and its Enter.
pub(super) struct Renaming {
    chat_id: i64,
    pub(super) field: Entity<TextArea>,
    _enter: Subscription,
}

fn clean_title(text: &str) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(MAX_TITLE).collect()
}

/// `title` as a file name Windows takes.
fn file_name(title: &str, format: Format) -> String {
    let kept: String = title
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let name: String = clean_title(&kept).chars().take(MAX_FILE_NAME).collect();
    let name = name.trim_matches(['.', ' ']);
    let name = if name.is_empty() { tr("Chat") } else { name };
    format!("{name}.{}", format.extension())
}

/// Who wrote `message`, for a file; `None` for what is not part of the conversation.
fn who(message: &Message) -> Option<&'static str> {
    match message.role {
        Role::User => Some(tr("You")),
        Role::Assistant => Some(tr("Model")),
        Role::System => None,
    }
}

/// What was attached to `message` and is not in the file.
fn left_out(message: &Message) -> Vec<String> {
    let mut notes = Vec::new();
    if !message.images.is_empty() {
        let images = count!(
            message.images.len(),
            "1 image, not included",
            "{n} images, not included"
        );
        notes.push(format!("({images})"));
    }
    if !message.documents.is_empty() {
        let names: Vec<&str> = message.documents.iter().map(|d| d.name.as_str()).collect();
        let names = tr!("not included: {names}", names = names.join(", "));
        notes.push(format!("({names})"));
    }
    notes
}

/// The conversation as Markdown. Thinking is left out: it is not part of the answer.
fn to_markdown(title: &str, messages: &[Message]) -> String {
    let mut out = format!("# {title}\n");
    for message in messages {
        let Some(who) = who(message) else {
            continue;
        };
        let _ = write!(out, "\n## {who}\n\n");
        for note in left_out(message) {
            let _ = write!(out, "{note}\n\n");
        }
        out.push_str(message.content.trim());
        out.push('\n');
    }
    out
}

/// The conversation as a Word file, with the same in it as [`to_markdown`].
fn to_word(title: &str, messages: &[Message]) -> io::Result<Vec<u8>> {
    let sections: Vec<Section<'_>> = messages
        .iter()
        .filter_map(|message| {
            Some(Section {
                heading: who(message)?,
                notes: left_out(message),
                text: if message.role == Role::User {
                    Text::Plain(&message.content)
                } else {
                    Text::Markdown(&message.content)
                },
            })
        })
        .collect();
    documents::write_docx(title, &sections, &|name| tr!("[image: {name}]", name))
}

impl Shell {
    fn title_of(&self, id: i64) -> Option<String> {
        let chat = self.chats.list.iter().find(|c| c.id == id)?;
        Some(chat.title.clone())
    }

    /// The menu for `chats`, the one behind a chat's own button and the one under the right
    /// mouse button in the side panel. `here` are what only the chat on screen has.
    pub(super) fn chat_items(
        &self,
        chats: &[i64],
        here: Vec<AnyElement>,
        delete: fn(&mut Shell, Vec<i64>, &mut Window, &mut Context<Shell>),
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let t = self.theme;
        let mut items = Vec::new();
        let one = match chats {
            [id] => Some(*id),
            _ => None,
        };
        if let Some(id) = one {
            items.push(
                menu_item(
                    "chat-rename",
                    Some("pencil"),
                    tr("Rename chat"),
                    &t,
                    cx.listener(move |this, _, window, cx| this.rename_listed(id, window, cx)),
                )
                .into_any_element(),
            );
        }
        let pinned = self
            .chats
            .list
            .iter()
            .filter(|c| chats.contains(&c.id))
            .all(|c| c.pinned);
        let pin = match (one.is_some(), pinned) {
            (true, true) => tr("Unpin chat"),
            (true, false) => tr("Pin chat"),
            (false, true) => tr("Unpin"),
            (false, false) => tr("Pin"),
        };
        let ids = chats.to_vec();
        items.push(
            menu_item(
                "chat-pin",
                Some("pin"),
                pin,
                &t,
                cx.listener(move |this, _, _, cx| {
                    this.close_chat_menu(cx);
                    for id in &ids {
                        this.pin_chat(*id, !pinned, cx);
                    }
                }),
            )
            .into_any_element(),
        );
        items.extend(here);
        if let Some(id) = one {
            items.push(
                menu_item(
                    "chat-save",
                    Some("download"),
                    tr("Save as Markdown\u{2026}"),
                    &t,
                    cx.listener(move |this, _, _, cx| {
                        this.save_chat_as_file(id, Format::Markdown, cx);
                    }),
                )
                .into_any_element(),
            );
            items.push(
                menu_item(
                    "chat-save-word",
                    Some("download"),
                    tr("Save as Word\u{2026}"),
                    &t,
                    cx.listener(move |this, _, _, cx| {
                        this.save_chat_as_file(id, Format::Word, cx);
                    }),
                )
                .into_any_element(),
            );
        }
        items.extend(self.move_items(chats, cx));
        let ids = chats.to_vec();
        let label: SharedString = if one.is_some() {
            tr("Delete chat").into()
        } else {
            count!(ids.len(), "Delete chat", "Delete {n} chats").into()
        };
        items.push(
            menu_item(
                "chat-delete",
                Some("trash-2"),
                label,
                &t,
                cx.listener(move |this, _, window, cx| delete(this, ids.clone(), window, cx)),
            )
            .into_any_element(),
        );
        items
    }

    /// Shows chat `id` with its title ready to be written.
    fn rename_listed(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.chats.side.close_menu();
        self.open_chat_from_project(id, window, cx);
        self.rename_chat(window, cx);
    }

    pub(crate) fn rename_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.showing_picks() {
            return;
        }
        let Some(chat_id) = self.chats.current else {
            return;
        };
        let Some(title) = self.title_of(chat_id) else {
            return;
        };
        self.chats.chat_menu_open = false;
        cx.notify();
        let theme = self.theme;
        let field = cx.new(|cx| {
            let mut field = TextArea::new(title.clone().into(), theme, cx);
            field.set_text(&title, cx);
            field.select_everything(cx);
            field
        });
        let enter = cx.subscribe(&field, |this, _, _: &Submitted, cx| this.save_title(cx));
        window.focus(field.read(cx).focus_handle());
        self.chats.renaming = Some(Renaming {
            chat_id,
            field,
            _enter: enter,
        });
    }

    /// An empty title keeps the old one.
    pub(super) fn save_title(&mut self, cx: &mut Context<Self>) {
        let Some(renaming) = self.chats.renaming.take() else {
            return;
        };
        self.chats.focus_composer = true;
        cx.notify();
        let id = renaming.chat_id;
        let title = clean_title(renaming.field.read(cx).text());
        if title.is_empty() {
            return;
        }
        let saved = self.db.rename_chat(id, title.clone());
        cx.spawn(async move |this, cx| {
            let result = saved.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        if let Some(chat) = this.chats.list.iter_mut().find(|c| c.id == id) {
                            chat.title = title;
                        }
                    }
                    Err(error) => {
                        this.chats.problem =
                            Some(tr!("The title could not be saved: {error}.", error).into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Lists chat `id` above the others, or back among them.
    fn pin_chat(&mut self, id: i64, pinned: bool, cx: &mut Context<Self>) {
        let saved = self.db.pin_chat(id, pinned);
        cx.spawn(async move |this, cx| {
            let result = saved.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        if let Some(chat) = this.chats.list.iter_mut().find(|c| c.id == id) {
                            chat.pinned = pinned;
                        }
                    }
                    Err(error) => {
                        this.chats.problem =
                            Some(tr!("The chat could not be saved: {e}.", e = error).into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks where to save chat `id`, and writes it there as `format`.
    fn save_chat_as_file(&mut self, id: i64, format: Format, cx: &mut Context<Self>) {
        self.close_chat_menu(cx);
        let Some(title) = self.title_of(id) else {
            return;
        };
        let messages = self.db.messages(id);
        let folder = std::env::var_os("USERPROFILE")
            .map(|home| std::path::PathBuf::from(home).join("Documents"))
            .unwrap_or_default();
        let picked = cx.prompt_for_new_path(&folder, Some(&file_name(&title, format)));
        cx.spawn(async move |this, cx| {
            let problem = match picked.await {
                Ok(Ok(Some(path))) => match messages.await {
                    Ok(messages) => cx
                        .background_executor()
                        .spawn(async move {
                            let file = match format {
                                Format::Markdown => to_markdown(&title, &messages).into_bytes(),
                                Format::Word => to_word(&title, &messages)?,
                            };
                            store::write_file(&path, &file)
                        })
                        .await
                        .err()
                        .map(|e| tr!("The chat could not be saved: {e}.", e)),
                    Err(e) => Some(tr!("The chat could not be saved: {e}.", e)),
                },
                Ok(Err(error)) => Some(tr!("Windows could not ask where to save: {error}.", error)),
                Ok(Ok(None)) | Err(_) => None,
            };
            if let Some(problem) = problem {
                let _ = this.update(cx, |this, cx| {
                    this.chats.problem = Some(problem.into());
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use store::{DocumentFile, ImageFile, Status};

    use super::*;

    fn message(role: Role, content: &str, images: usize) -> Message {
        Message {
            id: 1,
            chat_id: 1,
            seq: 0,
            role,
            content: content.into(),
            reasoning: Some("hidden".into()),
            status: Status::Done,
            tokens_per_second: None,
            created_at: 0,
            images: vec![
                ImageFile {
                    file: "a.jpg".into(),
                    width: 1,
                    height: 1,
                };
                images
            ],
            documents: Vec::new(),
            starred: false,
        }
    }

    #[test]
    fn a_file_name_has_only_what_windows_takes() {
        assert_eq!(
            file_name("Что такое C:\\?", Format::Markdown),
            "Что такое C.md"
        );
        assert_eq!(file_name("  ...  ", Format::Word), "Chat.docx");
        assert_eq!(file_name("a\nb\u{0}", Format::Markdown), "a b.md");
        assert_eq!(
            file_name(&"я".repeat(500), Format::Markdown)
                .chars()
                .count(),
            83
        );
    }

    #[test]
    fn a_title_is_one_short_line() {
        assert_eq!(clean_title(" a \n\t b "), "a b");
        assert_eq!(clean_title(&"x".repeat(500)).len(), MAX_TITLE);
    }

    #[test]
    fn the_file_has_the_conversation_without_the_thinking() {
        let mut asked = message(Role::User, "Look\n", 2);
        asked.documents.push(DocumentFile {
            id: 1,
            name: "lease.pdf".into(),
            pages: Some(2),
            size: 9,
        });
        let messages = [
            message(Role::System, "Be brief.", 0),
            asked,
            message(Role::Assistant, "```\ncode\n```", 0),
        ];
        assert_eq!(
            to_markdown("T", &messages),
            "# T\n\n## You\n\n(2 images, not included)\n\n(not included: lease.pdf)\n\nLook\n\n## Model\n\n```\ncode\n```\n"
        );
    }
}
