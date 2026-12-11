//! Chats and their messages (docs/adr/0006-database.md, schemas 2 and 3).

use std::future::Future;

use rusqlite::params;

use crate::db::{Db, DbError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chat {
    pub id: i64,
    pub title: String,
    /// `None` once the model was removed from the list.
    pub model_id: Option<i64>,
    /// What the model is told before the conversation (a system message), if anything.
    pub instructions: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Done,
    /// Being written now. Found at start, it means the app stopped mid-reply.
    Streaming,
    /// Stopped by the user; the text so far is kept.
    Cancelled,
    /// The runtime failed; the text so far is kept.
    Failed,
    /// Cut off when the app or the computer stopped.
    Interrupted,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub id: i64,
    pub chat_id: i64,
    /// Order within the chat, from 0.
    pub seq: i64,
    pub role: Role,
    pub content: String,
    pub reasoning: Option<String>,
    pub status: Status,
    pub tokens_per_second: Option<f64>,
    pub created_at: i64,
}

impl Role {
    fn as_str(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "system" => Role::System,
            "user" => Role::User,
            "assistant" => Role::Assistant,
            _ => return None,
        })
    }
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Status::Done => "done",
            Status::Streaming => "streaming",
            Status::Cancelled => "cancelled",
            Status::Failed => "failed",
            Status::Interrupted => "interrupted",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "done" => Status::Done,
            "streaming" => Status::Streaming,
            "cancelled" => Status::Cancelled,
            "failed" => Status::Failed,
            "interrupted" => Status::Interrupted,
            _ => return None,
        })
    }
}

/// The text of a message as it changes while it streams.
#[derive(Debug, Clone, PartialEq)]
pub struct MessageUpdate {
    pub content: String,
    pub reasoning: Option<String>,
    pub status: Status,
    pub tokens_per_second: Option<f64>,
}

/// The longest instructions a chat keeps, in bytes: well past any useful system message,
/// and short enough that they never crowd out the conversation by accident.
pub(crate) const MAX_INSTRUCTIONS: usize = 16 * 1024;

const SELECT_CHAT: &str =
    "SELECT id, title, model_id, instructions, created_at, updated_at FROM chats";
const SELECT_MESSAGE: &str = "SELECT id, chat_id, seq, role, content, reasoning, status, \
     tokens_per_second, created_at FROM messages";

impl Db {
    /// Every chat, the most recently used first.
    pub fn chats(&self) -> impl Future<Output = Result<Vec<Chat>, DbError>> + use<> {
        self.call(|conn| {
            let mut stmt =
                conn.prepare_cached(&format!("{SELECT_CHAT} ORDER BY updated_at DESC, id DESC"))?;
            let rows = stmt.query_map([], chat_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    pub fn create_chat(
        &self,
        title: String,
        model_id: Option<i64>,
        instructions: Option<&str>,
    ) -> impl Future<Output = Result<Chat, DbError>> + use<> {
        let instructions = instructions.and_then(clean_instructions);
        self.call(move |conn| {
            conn.execute(
                "INSERT INTO chats (title, model_id, instructions, created_at, updated_at)
                 VALUES (?1, ?2, ?3, unixepoch(), unixepoch())",
                params![title, model_id, instructions],
            )?;
            let id = conn.last_insert_rowid();
            Ok(conn.query_row(&format!("{SELECT_CHAT} WHERE id = ?1"), [id], chat_row)?)
        })
    }

    pub fn rename_chat(
        &self,
        id: i64,
        title: String,
    ) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            conn.execute(
                "UPDATE chats SET title = ?2 WHERE id = ?1",
                params![id, title],
            )?;
            Ok(())
        })
    }

    pub fn set_chat_model(
        &self,
        id: i64,
        model_id: i64,
    ) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            conn.execute(
                "UPDATE chats SET model_id = ?2 WHERE id = ?1",
                params![id, model_id],
            )?;
            Ok(())
        })
    }

    /// Sets what the model is told before the conversation; blank text removes it. Returns
    /// the instructions as kept: trimmed and cut to [`MAX_INSTRUCTIONS`].
    pub fn set_instructions(
        &self,
        id: i64,
        instructions: &str,
    ) -> impl Future<Output = Result<Option<String>, DbError>> + use<> {
        let instructions = clean_instructions(instructions);
        self.call(move |conn| {
            conn.execute(
                "UPDATE chats SET instructions = ?2 WHERE id = ?1",
                params![id, instructions],
            )?;
            Ok(instructions)
        })
    }

    /// Deletes the messages of a chat from `seq` on, to answer again or to replace a
    /// message. Returns how many were deleted.
    pub fn delete_messages_from(
        &self,
        chat_id: i64,
        seq: i64,
    ) -> impl Future<Output = Result<usize, DbError>> + use<> {
        self.call(move |conn| {
            Ok(conn.execute(
                "DELETE FROM messages WHERE chat_id = ?1 AND seq >= ?2",
                params![chat_id, seq],
            )?)
        })
    }

    /// Deletes a chat and its messages.
    pub fn delete_chat(&self, id: i64) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            conn.execute("DELETE FROM chats WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    /// A chat's messages in order.
    pub fn messages(
        &self,
        chat_id: i64,
    ) -> impl Future<Output = Result<Vec<Message>, DbError>> + use<> {
        self.call(move |conn| {
            let mut stmt =
                conn.prepare_cached(&format!("{SELECT_MESSAGE} WHERE chat_id = ?1 ORDER BY seq"))?;
            let rows = stmt.query_map([chat_id], message_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    /// Appends a message to a chat and marks the chat as just used.
    pub fn add_message(
        &self,
        chat_id: i64,
        role: Role,
        content: String,
        status: Status,
    ) -> impl Future<Output = Result<Message, DbError>> + use<> {
        self.call(move |conn| {
            let tx = conn.transaction()?;
            let seq: i64 = tx.query_row(
                "SELECT COALESCE(MAX(seq) + 1, 0) FROM messages WHERE chat_id = ?1",
                [chat_id],
                |r| r.get(0),
            )?;
            tx.execute(
                "INSERT INTO messages (chat_id, seq, role, content, status, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, unixepoch())",
                params![chat_id, seq, role.as_str(), content, status.as_str()],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "UPDATE chats SET updated_at = unixepoch() WHERE id = ?1",
                [chat_id],
            )?;
            let message = tx.query_row(
                &format!("{SELECT_MESSAGE} WHERE id = ?1"),
                [id],
                message_row,
            )?;
            tx.commit()?;
            Ok(message)
        })
    }

    /// Saves a message's text and status. Returns `false` if the message no longer exists
    /// (its chat was deleted meanwhile).
    pub fn update_message(
        &self,
        id: i64,
        update: MessageUpdate,
    ) -> impl Future<Output = Result<bool, DbError>> + use<> {
        self.call(move |conn| {
            let changed = conn.execute(
                "UPDATE messages SET content = ?2, reasoning = ?3, status = ?4,
                     tokens_per_second = ?5
                 WHERE id = ?1",
                params![
                    id,
                    update.content,
                    update.reasoning,
                    update.status.as_str(),
                    update.tokens_per_second
                ],
            )?;
            Ok(changed == 1)
        })
    }
}

fn chat_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Chat> {
    Ok(Chat {
        id: row.get(0)?,
        title: row.get(1)?,
        model_id: row.get(2)?,
        instructions: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

/// Trimmed, cut on a character boundary at [`MAX_INSTRUCTIONS`], and `None` when blank.
fn clean_instructions(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let mut end = text.len().min(MAX_INSTRUCTIONS);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Some(text[..end].to_owned())
}

fn message_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Message> {
    let bad = |column, what: &str| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            what.to_owned().into(),
        )
    };
    let role: String = row.get(3)?;
    let status: String = row.get(6)?;
    Ok(Message {
        id: row.get(0)?,
        chat_id: row.get(1)?,
        seq: row.get(2)?,
        role: Role::parse(&role).ok_or_else(|| bad(3, "unknown role"))?,
        content: row.get(4)?,
        reasoning: row.get(5)?,
        status: Status::parse(&status).ok_or_else(|| bad(6, "unknown status"))?,
        tokens_per_second: row.get(7)?,
        created_at: row.get(8)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Added;
    use crate::models::{NewModel, Ownership};
    use crate::test_dir::{TestDir, block_on};

    fn open(dir: &TestDir) -> Db {
        Db::open(&dir.path().join("app.sqlite3")).unwrap()
    }

    #[test]
    fn a_chat_keeps_its_messages_in_order() {
        let dir = TestDir::new();
        let db = open(&dir);
        let chat = block_on(db.create_chat("New chat".into(), None, None)).unwrap();
        let q =
            block_on(db.add_message(chat.id, Role::User, "Привет".into(), Status::Done)).unwrap();
        let a =
            block_on(db.add_message(chat.id, Role::Assistant, String::new(), Status::Streaming))
                .unwrap();
        assert_eq!((q.seq, a.seq), (0, 1));
        let saved = block_on(db.update_message(
            a.id,
            MessageUpdate {
                content: "Hi!".into(),
                reasoning: Some("Okay".into()),
                status: Status::Done,
                tokens_per_second: Some(48.3),
            },
        ))
        .unwrap();
        assert!(saved);
        let messages = block_on(db.messages(chat.id)).unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].content, "Привет");
        assert_eq!(messages[1].reasoning.as_deref(), Some("Okay"));
        assert_eq!(messages[1].status, Status::Done);
    }

    #[test]
    fn instructions_are_kept_trimmed_and_bounded() {
        let dir = TestDir::new();
        let db = open(&dir);
        let chat =
            block_on(db.create_chat("c".into(), None, Some("  Answer in Ukrainian. "))).unwrap();
        assert_eq!(chat.instructions.as_deref(), Some("Answer in Ukrainian."));
        assert_eq!(
            block_on(db.set_instructions(chat.id, " \n ")).unwrap(),
            None
        );
        assert_eq!(block_on(db.chats()).unwrap()[0].instructions, None);
        // Cut on a character boundary, never mid-letter.
        let long = "\u{0436}".repeat(MAX_INSTRUCTIONS);
        let kept = block_on(db.set_instructions(chat.id, &long))
            .unwrap()
            .unwrap();
        assert!(kept.len() <= MAX_INSTRUCTIONS && kept.len() >= MAX_INSTRUCTIONS - 1);
        assert_eq!(block_on(db.chats()).unwrap()[0].instructions, Some(kept));
    }

    #[test]
    fn messages_from_a_point_on_are_deleted_and_numbering_continues() {
        let dir = TestDir::new();
        let db = open(&dir);
        let chat = block_on(db.create_chat("c".into(), None, None)).unwrap();
        let other = block_on(db.create_chat("o".into(), None, None)).unwrap();
        for text in ["q1", "a1", "q2", "a2"] {
            block_on(db.add_message(chat.id, Role::User, text.into(), Status::Done)).unwrap();
        }
        block_on(db.add_message(other.id, Role::User, "x".into(), Status::Done)).unwrap();
        assert_eq!(block_on(db.delete_messages_from(chat.id, 2)).unwrap(), 2);
        let next =
            block_on(db.add_message(chat.id, Role::User, "q2 again".into(), Status::Done)).unwrap();
        assert_eq!(next.seq, 2);
        let texts: Vec<String> = block_on(db.messages(chat.id))
            .unwrap()
            .into_iter()
            .map(|m| m.content)
            .collect();
        assert_eq!(texts, ["q1", "a1", "q2 again"]);
        assert_eq!(block_on(db.messages(other.id)).unwrap().len(), 1);
    }

    #[test]
    fn the_most_recently_used_chat_comes_first() {
        let dir = TestDir::new();
        let db = open(&dir);
        let old = block_on(db.create_chat("old".into(), None, None)).unwrap();
        let new = block_on(db.create_chat("new".into(), None, None)).unwrap();
        let ids: Vec<i64> = block_on(db.chats()).unwrap().iter().map(|c| c.id).collect();
        assert_eq!(ids, [new.id, old.id]);
        block_on(db.rename_chat(old.id, "renamed".into())).unwrap();
        let chats = block_on(db.chats()).unwrap();
        assert_eq!(chats[1].title, "renamed");
    }

    #[test]
    fn deleting_a_chat_deletes_its_messages_and_later_saves_miss() {
        let dir = TestDir::new();
        let db = open(&dir);
        let chat = block_on(db.create_chat("c".into(), None, None)).unwrap();
        let m = block_on(db.add_message(chat.id, Role::Assistant, "x".into(), Status::Streaming))
            .unwrap();
        block_on(db.delete_chat(chat.id)).unwrap();
        assert!(block_on(db.messages(chat.id)).unwrap().is_empty());
        let update = MessageUpdate {
            content: "late".into(),
            reasoning: None,
            status: Status::Done,
            tokens_per_second: None,
        };
        assert!(!block_on(db.update_message(m.id, update)).unwrap());
    }

    #[test]
    fn removing_a_model_keeps_its_chats() {
        let dir = TestDir::new();
        let db = open(&dir);
        let model = NewModel {
            path: "D:/m.gguf".into(),
            ownership: Ownership::Imported,
            size_bytes: 1,
            modified_at: 1,
            header_bytes: 1,
            name: "M".into(),
            architecture: None,
            size_label: None,
            file_type: None,
            context_length: None,
            thinking: None,
        };
        let Added::New(model) = block_on(db.add_model(model)).unwrap() else {
            panic!("new model expected");
        };
        let chat = block_on(db.create_chat("c".into(), Some(model.id), None)).unwrap();
        block_on(db.remove_model(model.id)).unwrap();
        let chats = block_on(db.chats()).unwrap();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0].id, chat.id);
        assert_eq!(chats[0].model_id, None);
    }

    #[test]
    fn a_reply_cut_off_by_a_crash_is_marked_interrupted() {
        let dir = TestDir::new();
        let db = open(&dir);
        let chat = block_on(db.create_chat("c".into(), None, None)).unwrap();
        block_on(db.add_message(chat.id, Role::Assistant, "half a".into(), Status::Streaming))
            .unwrap();
        drop(db);
        let db = open(&dir);
        let messages = block_on(db.messages(chat.id)).unwrap();
        assert_eq!(messages[0].status, Status::Interrupted);
        assert_eq!(messages[0].content, "half a");
    }
}
