//! Chats and their messages (docs/adr/0006-database.md, schemas 2, 3, 9, 10 and 17).

use std::future::Future;

use rusqlite::{OptionalExtension, params};

use crate::db::{Db, DbError};
use crate::documents::{self, DocumentFile, MAX_DOCUMENTS, NewDocument};
use crate::images::{ImageFile, MAX_IMAGES};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chat {
    pub id: i64,
    pub title: String,
    /// `None` once the model was removed from the list.
    pub model_id: Option<i64>,
    /// What the model is told before the conversation (a system message), if anything.
    pub instructions: Option<String>,
    /// The `seq` of the first message the model is sent, once the older ones no longer fit
    /// its context; `None` sends them all.
    pub context_from: Option<i64>,
    /// The project it is in, if any.
    pub project_id: Option<i64>,
    /// The remote model it runs on (ADR 0016); when set, `model_id` is `None`.
    pub remote_model_id: Option<i64>,
    /// Listed first.
    pub pinned: bool,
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
    /// Images the user attached, in order.
    pub images: Vec<ImageFile>,
    /// Documents the user attached, in order.
    pub documents: Vec<DocumentFile>,
    /// The user keeps this reply at hand (ADR 0028).
    pub starred: bool,
}

/// What a new message carries besides its text, at most [`MAX_IMAGES`] and
/// [`MAX_DOCUMENTS`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attachments {
    pub images: Vec<ImageFile>,
    pub documents: Vec<NewDocument>,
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
    /// The model writing it; `None` leaves the one recorded.
    pub model_id: Option<i64>,
}

/// How many recent replies a model's speed is the average of.
const SPEED_REPLIES: i64 = 20;

/// The longest instructions a chat keeps, in bytes: well past any useful system message,
/// and short enough that they never crowd out the conversation by accident.
pub(crate) const MAX_INSTRUCTIONS: usize = 16 * 1024;

/// The most chats a search lists.
pub const MAX_FOUND: usize = 50;
/// Words of a search beyond this are ignored.
const MAX_SEARCH_WORDS: usize = 8;
/// Marks around the matched words in [`Found::snippet`]: control characters, which the
/// text a person or a model writes does not contain.
pub const MATCH_START: char = '\u{2}';
pub const MATCH_END: char = '\u{3}';

/// A place in a chat where the conversation went more than one way: the message at `seq`
/// was answered again or rewritten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fork {
    pub seq: i64,
    /// The ways in the order they were written: the branch id of each kept one, `None` for
    /// the one shown.
    pub ways: Vec<Option<i64>>,
}

impl Fork {
    /// Which way is shown, from 0.
    pub fn shown(&self) -> usize {
        self.ways.iter().position(Option::is_none).unwrap_or(0)
    }
}

/// A chat that matches a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub chat_id: i64,
    pub title: String,
    /// The message that matched best, if a message matched rather than only the title.
    pub message_id: Option<i64>,
    /// A few words around the match in that message, matched words between
    /// [`MATCH_START`] and [`MATCH_END`].
    pub snippet: Option<String>,
}

const SELECT_CHAT: &str = "SELECT id, title, model_id, instructions, created_at, updated_at, context_from, project_id, remote_model_id, pinned \
     FROM chats";
/// Chats as listed: not the branches kept inside them.
const LISTED: &str = "branch_of IS NULL";
const SELECT_MESSAGE: &str = "SELECT id, chat_id, seq, role, content, reasoning, status, \
     tokens_per_second, created_at, starred_at IS NOT NULL FROM messages";

impl Db {
    /// Every chat, the most recently used first.
    pub fn chats(&self) -> impl Future<Output = Result<Vec<Chat>, DbError>> + use<> {
        self.call(|conn| {
            let mut stmt = conn.prepare_cached(&format!(
                "{SELECT_CHAT} WHERE {LISTED} ORDER BY updated_at DESC, id DESC"
            ))?;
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
        self.create_chat_in(title, model_id, None, instructions, None)
    }

    /// Creates a chat in project `project_id`, or in none, on a local model or a remote one.
    pub fn create_chat_in(
        &self,
        title: String,
        model_id: Option<i64>,
        remote_model_id: Option<i64>,
        instructions: Option<&str>,
        project_id: Option<i64>,
    ) -> impl Future<Output = Result<Chat, DbError>> + use<> {
        let instructions = instructions.and_then(clean_instructions);
        self.call(move |conn| {
            conn.execute(
                "INSERT INTO chats (title, model_id, remote_model_id, instructions, project_id,
                     created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, unixepoch(), unixepoch())",
                params![title, model_id, remote_model_id, instructions, project_id],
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

    pub fn pin_chat(
        &self,
        id: i64,
        pinned: bool,
    ) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            conn.execute(
                "UPDATE chats SET pinned = ?2 WHERE id = ?1",
                params![id, pinned],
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
                "UPDATE chats SET model_id = ?2, remote_model_id = NULL WHERE id = ?1",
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

    /// Where the conversation the model is sent starts; `None` sends all of it.
    pub fn set_context_from(
        &self,
        id: i64,
        seq: Option<i64>,
    ) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            conn.execute(
                "UPDATE chats SET context_from = ?2 WHERE id = ?1",
                params![id, seq],
            )?;
            Ok(())
        })
    }

    /// Takes the messages of a chat from `seq` on out of the conversation, to answer again
    /// or to replace a message. They are kept as a branch the chat can go back to, unless
    /// none of them says anything. If the conversation sent to the model started among
    /// them, it is sent whole again and trimmed anew.
    pub fn branch_from(
        &self,
        chat_id: i64,
        seq: i64,
    ) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            let tx = conn.transaction()?;
            set_aside(&tx, chat_id, seq)?;
            tx.commit()?;
            Ok(())
        })
    }

    /// Shows the kept branch `branch_id` of chat `chat_id` in place of the messages it
    /// replaced, which are kept as a branch in turn. Returns `false`, changing nothing, if
    /// there is no such branch in the chat any more.
    pub fn switch_branch(
        &self,
        chat_id: i64,
        branch_id: i64,
    ) -> impl Future<Output = Result<bool, DbError>> + use<> {
        self.call(move |conn| {
            let tx = conn.transaction()?;
            let switched = switch(&tx, chat_id, branch_id)?;
            tx.commit()?;
            Ok(switched)
        })
    }

    /// Where the conversation shown in a chat went more than one way, in order.
    pub fn forks(&self, chat_id: i64) -> impl Future<Output = Result<Vec<Fork>, DbError>> + use<> {
        self.call(move |conn| {
            // The first message of each way, kept or shown, at each place it branched.
            let mut stmt = conn.prepare_cached(
                "SELECT b.branch_at, b.id, m.id FROM chats b
                 JOIN messages m ON m.chat_id = b.id AND m.seq = b.branch_at
                 WHERE b.branch_of = ?1
                 UNION ALL
                 SELECT m.seq, NULL, m.id FROM messages m
                 WHERE m.chat_id = ?1 AND m.seq IN
                     (SELECT branch_at FROM chats WHERE branch_of = ?1)
                 ORDER BY 1, 3",
            )?;
            let rows = stmt.query_map([chat_id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?))
            })?;
            let mut forks: Vec<Fork> = Vec::new();
            for row in rows {
                let (seq, way) = row?;
                match forks.last_mut() {
                    Some(fork) if fork.seq == seq => fork.ways.push(way),
                    _ => forks.push(Fork {
                        seq,
                        ways: vec![way],
                    }),
                }
            }
            Ok(forks)
        })
    }

    /// Deletes chats and their messages: all of them, or none if it fails.
    pub fn delete_chats(&self, ids: Vec<i64>) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            let tx = conn.transaction()?;
            for id in ids {
                tx.execute("DELETE FROM chats WHERE id = ?1", [id])?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// Chats whose title or messages contain every word of `text`, the last word as a
    /// prefix: those with the words in the title first, then by how well a message matches.
    /// One entry per chat, at most [`MAX_FOUND`].
    pub fn search_chats(
        &self,
        text: String,
    ) -> impl Future<Output = Result<Vec<Found>, DbError>> + use<> {
        self.call(move |conn| {
            let Some(query) = fts_query(&text) else {
                return Ok(Vec::new());
            };
            let mut found: Vec<Found> = Vec::new();
            let mut seen = std::collections::HashSet::new();
            let words = search_words(&text);
            let mut titles = conn.prepare_cached(&format!(
                "SELECT id, title FROM chats WHERE {LISTED} ORDER BY updated_at DESC, id DESC"
            ))?;
            let rows =
                titles.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (chat_id, title) = row?;
                if has_words(&title, &words) && seen.insert(chat_id) {
                    found.push(Found {
                        chat_id,
                        title,
                        message_id: None,
                        snippet: None,
                    });
                    if found.len() >= MAX_FOUND {
                        return Ok(found);
                    }
                }
            }
            let mut stmt = conn.prepare_cached(
                "SELECT m.chat_id, c.title, m.id, \
                     snippet(message_search, 0, char(2), char(3), '\u{2026}', 12) \
                 FROM message_search \
                 JOIN messages m ON m.id = message_search.rowid \
                 JOIN chats c ON c.id = m.chat_id \
                 WHERE message_search MATCH ?1 AND c.branch_of IS NULL \
                 ORDER BY rank LIMIT 500",
            )?;
            let rows = stmt.query_map([query], |r| {
                Ok(Found {
                    chat_id: r.get(0)?,
                    title: r.get(1)?,
                    message_id: Some(r.get(2)?),
                    snippet: Some(r.get(3)?),
                })
            })?;
            for row in rows {
                let hit = row?;
                if seen.contains(&hit.chat_id) {
                    // A chat found by its title still shows where a message says it.
                    if let Some(f) = found
                        .iter_mut()
                        .find(|f| f.chat_id == hit.chat_id && f.message_id.is_none())
                    {
                        f.message_id = hit.message_id;
                        f.snippet = hit.snippet;
                    }
                    continue;
                }
                seen.insert(hit.chat_id);
                found.push(hit);
                if found.len() >= MAX_FOUND {
                    break;
                }
            }
            Ok(found)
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
            let mut messages = rows.collect::<Result<Vec<_>, _>>()?;
            let mut stmt = conn.prepare_cached(
                "SELECT a.message_id, a.file, a.width, a.height FROM attachments a
                 JOIN messages m ON m.id = a.message_id
                 WHERE m.chat_id = ?1 ORDER BY a.message_id, a.position",
            )?;
            let mut rows = stmt.query([chat_id])?;
            while let Some(row) = rows.next()? {
                let id: i64 = row.get(0)?;
                if let Some(message) = messages.iter_mut().find(|m| m.id == id) {
                    message.images.push(ImageFile {
                        file: row.get(1)?,
                        width: row.get(2)?,
                        height: row.get(3)?,
                    });
                }
            }
            let mut stmt = conn.prepare_cached(
                "SELECT d.message_id, d.id, d.name, d.pages, octet_length(d.text)
                 FROM documents d JOIN messages m ON m.id = d.message_id
                 WHERE m.chat_id = ?1 ORDER BY d.message_id, d.position",
            )?;
            let mut rows = stmt.query([chat_id])?;
            while let Some(row) = rows.next()? {
                let id: i64 = row.get(0)?;
                if let Some(message) = messages.iter_mut().find(|m| m.id == id) {
                    message.documents.push(documents::file(row, 1)?);
                }
            }
            Ok(messages)
        })
    }

    /// Every image file a message refers to, for cleaning `images\`.
    pub fn image_files(
        &self,
    ) -> impl Future<Output = Result<std::collections::HashSet<String>, DbError>> + use<> {
        self.call(|conn| {
            let mut stmt = conn.prepare("SELECT DISTINCT file FROM attachments")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<Result<_, _>>()?)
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
        self.add_message_with(chat_id, role, content, status, Attachments::default())
    }

    /// [`Db::add_message`] with images and documents.
    pub fn add_message_with(
        &self,
        chat_id: i64,
        role: Role,
        content: String,
        status: Status,
        attachments: Attachments,
    ) -> impl Future<Output = Result<Message, DbError>> + use<> {
        let Attachments {
            mut images,
            mut documents,
        } = attachments;
        images.truncate(MAX_IMAGES);
        documents.truncate(MAX_DOCUMENTS);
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
            for (position, image) in images.iter().enumerate() {
                tx.execute(
                    "INSERT INTO attachments (message_id, position, file, width, height)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![id, position, image.file, image.width, image.height],
                )?;
            }
            tx.execute(
                "UPDATE chats SET updated_at = unixepoch() WHERE id = ?1",
                [chat_id],
            )?;
            let mut message = tx.query_row(
                &format!("{SELECT_MESSAGE} WHERE id = ?1"),
                [id],
                message_row,
            )?;
            message.images = images;
            message.documents = documents::add(&tx, id, &documents)?;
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
                     tokens_per_second = ?5, model_id = COALESCE(?6, model_id)
                 WHERE id = ?1",
                params![
                    id,
                    update.content,
                    update.reasoning,
                    update.status.as_str(),
                    update.tokens_per_second,
                    update.model_id
                ],
            )?;
            Ok(changed == 1)
        })
    }

    /// Each model's writing speed on this computer, in tokens per second: the average of
    /// its last finished replies. Models with none are left out.
    pub fn model_speeds(&self) -> impl Future<Output = Result<Vec<(i64, f64)>, DbError>> + use<> {
        self.call(|conn| {
            let mut statement = conn.prepare(
                "SELECT model_id, AVG(tps) FROM (
                     SELECT model_id, tokens_per_second AS tps, ROW_NUMBER() OVER (
                         PARTITION BY model_id ORDER BY id DESC) AS recent
                     FROM messages
                     WHERE model_id IS NOT NULL AND status = 'done'
                         AND tokens_per_second > 0)
                 WHERE recent <= ?1 GROUP BY model_id",
            )?;
            let speeds = statement
                .query_map([SPEED_REPLIES], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(speeds)
        })
    }
}

/// See [`Db::switch_branch`].
pub(crate) fn switch(
    tx: &rusqlite::Transaction<'_>,
    chat_id: i64,
    branch_id: i64,
) -> rusqlite::Result<bool> {
    let at: Option<i64> = tx
        .query_row(
            "SELECT branch_at FROM chats WHERE id = ?1 AND branch_of = ?2",
            params![branch_id, chat_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let Some(at) = at else {
        return Ok(false);
    };
    set_aside(tx, chat_id, at)?;
    tx.execute(
        "UPDATE messages SET chat_id = ?2 WHERE chat_id = ?1",
        params![branch_id, chat_id],
    )?;
    tx.execute(
        "UPDATE chats SET branch_of = ?2 WHERE branch_of = ?1",
        params![branch_id, chat_id],
    )?;
    tx.execute("DELETE FROM chats WHERE id = ?1", [branch_id])?;
    Ok(true)
}

/// Moves the messages of `chat_id` from `seq` on into a new branch, with the branches made
/// among them. Messages that say nothing, such as a reply that failed before its first
/// word, are deleted instead.
fn set_aside(tx: &rusqlite::Transaction<'_>, chat_id: i64, seq: i64) -> rusqlite::Result<()> {
    let keep: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM messages m WHERE m.chat_id = ?1 AND m.seq >= ?2
             AND (m.content <> '' OR m.reasoning <> ''
                  OR EXISTS (SELECT 1 FROM attachments a WHERE a.message_id = m.id)
                  OR EXISTS (SELECT 1 FROM documents d WHERE d.message_id = m.id)))",
        params![chat_id, seq],
        |r| r.get(0),
    )?;
    if keep {
        tx.execute(
            "INSERT INTO chats (title, model_id, created_at, updated_at, branch_of, branch_at)
             SELECT title, model_id, unixepoch(), unixepoch(), id, ?2 FROM chats WHERE id = ?1",
            params![chat_id, seq],
        )?;
        let branch = tx.last_insert_rowid();
        tx.execute(
            "UPDATE messages SET chat_id = ?3 WHERE chat_id = ?1 AND seq >= ?2",
            params![chat_id, seq, branch],
        )?;
        tx.execute(
            "UPDATE chats SET branch_of = ?3
             WHERE branch_of = ?1 AND branch_at > ?2 AND id <> ?3",
            params![chat_id, seq, branch],
        )?;
    } else {
        tx.execute(
            "DELETE FROM messages WHERE chat_id = ?1 AND seq >= ?2",
            params![chat_id, seq],
        )?;
        tx.execute(
            "DELETE FROM chats WHERE branch_of = ?1 AND branch_at > ?2",
            params![chat_id, seq],
        )?;
    }
    tx.execute(
        "UPDATE chats SET context_from = NULL WHERE id = ?1 AND context_from >= ?2",
        params![chat_id, seq],
    )?;
    Ok(())
}

fn chat_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Chat> {
    Ok(Chat {
        id: row.get(0)?,
        title: row.get(1)?,
        model_id: row.get(2)?,
        instructions: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
        context_from: row.get(6)?,
        project_id: row.get(7)?,
        remote_model_id: row.get(8)?,
        pinned: row.get(9)?,
    })
}

/// Trimmed, cut on a character boundary at [`MAX_INSTRUCTIONS`], and `None` when blank.
pub(crate) fn clean_instructions(text: &str) -> Option<String> {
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
        images: Vec::new(),
        documents: Vec::new(),
        starred: row.get(9)?,
    })
}

/// The words of a search as titles are compared with them.
pub(crate) fn search_words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .take(MAX_SEARCH_WORDS)
        .map(str::to_lowercase)
        .collect()
}

pub(crate) fn has_words(title: &str, words: &[String]) -> bool {
    let lower = title.to_lowercase();
    words.iter().all(|w| lower.contains(w.as_str()))
}

/// The words of a search as an FTS5 query: each one quoted, so that nothing in it is read
/// as an operator, and the last one as a prefix, so that a word being typed already finds.
pub(crate) fn fts_query(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split_whitespace()
        .take(MAX_SEARCH_WORDS)
        .map(|w| w.replace('"', ""))
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .collect();
    let (last, rest) = words.split_last()?;
    let mut query: Vec<String> = rest.iter().map(|w| format!("\"{w}\"")).collect();
    query.push(format!("\"{last}\"*"));
    Some(query.join(" "))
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
                model_id: None,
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
    fn branching_where_the_sent_conversation_starts_sends_it_whole_again() {
        let dir = TestDir::new();
        let db = open(&dir);
        let chat = block_on(db.create_chat("New chat".into(), None, None)).unwrap();
        for text in ["a", "b", "c", "d"] {
            block_on(db.add_message(chat.id, Role::User, text.into(), Status::Done)).unwrap();
        }
        assert_eq!(chat.context_from, None);
        block_on(db.set_context_from(chat.id, Some(2))).unwrap();
        block_on(db.branch_from(chat.id, 3)).unwrap();
        assert_eq!(block_on(db.chats()).unwrap()[0].context_from, Some(2));
        block_on(db.branch_from(chat.id, 2)).unwrap();
        assert_eq!(block_on(db.chats()).unwrap()[0].context_from, None);
        assert_eq!(block_on(db.messages(chat.id)).unwrap().len(), 2);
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
    fn messages_from_a_point_on_are_set_aside_and_numbering_continues() {
        let dir = TestDir::new();
        let db = open(&dir);
        let chat = block_on(db.create_chat("c".into(), None, None)).unwrap();
        let other = block_on(db.create_chat("o".into(), None, None)).unwrap();
        for text in ["q1", "a1", "q2", "a2"] {
            block_on(db.add_message(chat.id, Role::User, text.into(), Status::Done)).unwrap();
        }
        block_on(db.add_message(other.id, Role::User, "x".into(), Status::Done)).unwrap();
        block_on(db.branch_from(chat.id, 2)).unwrap();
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

    fn texts(db: &Db, chat: i64) -> Vec<String> {
        block_on(db.messages(chat))
            .unwrap()
            .into_iter()
            .map(|m| m.content)
            .collect()
    }

    #[test]
    fn replaced_messages_are_kept_as_branches_to_go_back_to() {
        let dir = TestDir::new();
        let db = open(&dir);
        let chat = block_on(db.create_chat("c".into(), None, None)).unwrap();
        let say = |text: &str| {
            block_on(db.add_message(chat.id, Role::User, text.into(), Status::Done)).unwrap()
        };
        for text in ["q1", "a1", "q2", "a2"] {
            say(text);
        }
        // Answer a2 again, then rewrite q1.
        block_on(db.branch_from(chat.id, 3)).unwrap();
        say("a2 again");
        block_on(db.branch_from(chat.id, 0)).unwrap();
        say("q1 rewritten");
        say("b1");
        assert_eq!(texts(&db, chat.id), ["q1 rewritten", "b1"]);

        // Kept branches are not chats of their own, and search does not find them.
        assert_eq!(block_on(db.chats()).unwrap().len(), 1);
        assert!(block_on(db.search_chats("a2".into())).unwrap().is_empty());
        let forks = block_on(db.forks(chat.id)).unwrap();
        assert_eq!(forks.len(), 1);
        assert_eq!(forks[0].seq, 0);
        assert_eq!(forks[0].shown(), 1);
        let first = forks[0].ways[0].unwrap();

        // Back to the first way: it comes with its own branch at a2.
        assert!(block_on(db.switch_branch(chat.id, first)).unwrap());
        assert_eq!(texts(&db, chat.id), ["q1", "a1", "q2", "a2 again"]);
        let forks = block_on(db.forks(chat.id)).unwrap();
        assert_eq!(forks.iter().map(|f| f.seq).collect::<Vec<_>>(), [0, 3]);
        assert_eq!((forks[0].shown(), forks[0].ways.len()), (0, 2));
        assert_eq!((forks[1].shown(), forks[1].ways.len()), (1, 2));
        let a2 = forks[1].ways[0].unwrap();
        assert!(block_on(db.switch_branch(chat.id, a2)).unwrap());
        assert_eq!(texts(&db, chat.id), ["q1", "a1", "q2", "a2"]);
        assert!(
            block_on(db.search_chats("again".into()))
                .unwrap()
                .is_empty()
        );

        // And forward to the rewrite, whose way at 3 stays inside the first one.
        let rewrite = block_on(db.forks(chat.id)).unwrap()[0].ways[1].unwrap();
        assert!(block_on(db.switch_branch(chat.id, rewrite)).unwrap());
        assert_eq!(texts(&db, chat.id), ["q1 rewritten", "b1"]);
        assert_eq!(block_on(db.forks(chat.id)).unwrap().len(), 1);
        // A branch already taken, or one of another chat, changes nothing.
        let other = block_on(db.create_chat("o".into(), None, None)).unwrap();
        assert!(!block_on(db.switch_branch(chat.id, rewrite)).unwrap());
        assert!(!block_on(db.switch_branch(other.id, first)).unwrap());

        // Deleting the chat deletes its branches.
        block_on(db.delete_chats(vec![chat.id])).unwrap();
        let left: i64 =
            block_on(db.call(|c| Ok(c.query_row("SELECT count(*) FROM chats", [], |r| r.get(0))?)))
                .unwrap();
        assert_eq!(left, 1);
    }

    #[test]
    fn a_reply_that_said_nothing_is_not_kept() {
        let dir = TestDir::new();
        let db = open(&dir);
        let chat = block_on(db.create_chat("c".into(), None, None)).unwrap();
        block_on(db.add_message(chat.id, Role::User, "q".into(), Status::Done)).unwrap();
        block_on(db.add_message(chat.id, Role::Assistant, String::new(), Status::Failed)).unwrap();
        block_on(db.branch_from(chat.id, 1)).unwrap();
        assert_eq!(texts(&db, chat.id), ["q"]);
        assert!(block_on(db.forks(chat.id)).unwrap().is_empty());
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
        assert!(!chats[1].pinned);
        // Pinning is not use: the order stays.
        block_on(db.pin_chat(old.id, true)).unwrap();
        let chats = block_on(db.chats()).unwrap();
        assert_eq!((chats[1].id, chats[1].pinned), (old.id, true));
        block_on(db.pin_chat(old.id, false)).unwrap();
        assert!(!block_on(db.chats()).unwrap()[1].pinned);
    }

    #[test]
    fn deleting_a_chat_deletes_its_messages_and_later_saves_miss() {
        let dir = TestDir::new();
        let db = open(&dir);
        let chat = block_on(db.create_chat("c".into(), None, None)).unwrap();
        let m = block_on(db.add_message(chat.id, Role::Assistant, "x".into(), Status::Streaming))
            .unwrap();
        block_on(db.delete_chats(vec![chat.id])).unwrap();
        assert!(block_on(db.messages(chat.id)).unwrap().is_empty());
        let update = MessageUpdate {
            content: "late".into(),
            reasoning: None,
            status: Status::Done,
            tokens_per_second: None,
            model_id: None,
        };
        assert!(!block_on(db.update_message(m.id, update)).unwrap());
        // Closing the app asks again for what a deletion on its way may not have reached.
        let other = block_on(db.create_chat("o".into(), None, None)).unwrap();
        block_on(db.delete_chats(vec![chat.id, other.id])).unwrap();
        assert!(block_on(db.chats()).unwrap().is_empty());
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
            vocab: None,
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
    fn a_models_speed_is_the_average_of_its_last_finished_replies() {
        let dir = TestDir::new();
        let db = open(&dir);
        let model = |path: &str| NewModel {
            path: path.into(),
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
            vocab: None,
        };
        let (Added::New(a), Added::New(b)) = (
            block_on(db.add_model(model("D:/a.gguf"))).unwrap(),
            block_on(db.add_model(model("D:/b.gguf"))).unwrap(),
        ) else {
            panic!("new models expected");
        };
        let chat = block_on(db.create_chat("c".into(), None, None)).unwrap();
        let reply = |model_id: Option<i64>, status: Status, tps: Option<f64>| {
            let m =
                block_on(db.add_message(chat.id, Role::Assistant, String::new(), status)).unwrap();
            let update = MessageUpdate {
                content: "x".into(),
                reasoning: None,
                status,
                tokens_per_second: tps,
                model_id,
            };
            block_on(db.update_message(m.id, update)).unwrap();
        };
        reply(Some(a.id), Status::Done, Some(40.0));
        reply(Some(a.id), Status::Done, Some(60.0));
        // A stopped reply, one without a speed and one from before models were recorded
        // do not count.
        reply(Some(a.id), Status::Cancelled, Some(5.0));
        reply(Some(a.id), Status::Done, None);
        reply(None, Status::Done, Some(1.0));
        for _ in 0..25 {
            reply(Some(b.id), Status::Done, Some(10.0));
        }
        reply(Some(b.id), Status::Done, Some(1000.0));
        let mut speeds = block_on(db.model_speeds()).unwrap();
        speeds.sort_by_key(|(id, _)| *id);
        assert_eq!(speeds[0], (a.id, 50.0));
        // Only the last 20 of b's: nineteen at 10 and the newest at 1,000.
        assert_eq!(speeds[1], (b.id, (19.0 * 10.0 + 1000.0) / 20.0));
        assert_eq!(speeds.len(), 2);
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

    #[test]
    fn images_stay_with_their_message_and_go_with_it() {
        let dir = TestDir::new();
        let db = open(&dir);
        let chat = block_on(db.create_chat("c".into(), None, None)).unwrap();
        let image = |c: char, width| ImageFile {
            file: format!("{}.jpg", c.to_string().repeat(64)),
            width,
            height: 10,
        };
        let images = vec![image('a', 10), image('b', 20)];
        let sent = block_on(db.add_message_with(
            chat.id,
            Role::User,
            "look".into(),
            Status::Done,
            Attachments {
                images: images.clone(),
                ..Attachments::default()
            },
        ))
        .unwrap();
        assert_eq!(sent.images, images);
        block_on(db.add_message(chat.id, Role::Assistant, "ok".into(), Status::Done)).unwrap();
        let messages = block_on(db.messages(chat.id)).unwrap();
        assert_eq!(messages[0].images, images);
        assert!(messages[1].images.is_empty());
        assert_eq!(block_on(db.image_files()).unwrap().len(), 2);

        // More than a message may carry are cut, not refused.
        let many: Vec<ImageFile> = (0..12).map(|i| image('c', 10 + i)).collect();
        let m = block_on(db.add_message_with(
            chat.id,
            Role::User,
            String::new(),
            Status::Done,
            Attachments {
                images: many,
                ..Attachments::default()
            },
        ))
        .unwrap();
        assert_eq!(m.images.len(), MAX_IMAGES);

        block_on(db.delete_chats(vec![chat.id])).unwrap();
        assert!(block_on(db.image_files()).unwrap().is_empty());
    }

    #[test]
    fn search_finds_words_in_titles_and_messages() {
        let dir = TestDir::new();
        let db = open(&dir);
        let trip = block_on(db.create_chat("Weekend hike".into(), None, None)).unwrap();
        let sql = block_on(db.create_chat("Databases".into(), None, None)).unwrap();
        let other = block_on(db.create_chat("Поездка в горы".into(), None, None)).unwrap();
        block_on(db.add_message(trip.id, Role::User, "Pack water".into(), Status::Done)).unwrap();
        let reply =
            block_on(db.add_message(sql.id, Role::Assistant, String::new(), Status::Streaming))
                .unwrap();
        // Text written while streaming is found once saved, and only as it is now.
        for content in [
            "SQLite keeps one file",
            "SQLite keeps one file; PostgreSQL runs a server",
        ] {
            block_on(db.update_message(
                reply.id,
                MessageUpdate {
                    content: content.into(),
                    reasoning: None,
                    status: Status::Done,
                    tokens_per_second: None,
                    model_id: None,
                },
            ))
            .unwrap();
        }
        block_on(db.add_message(
            other.id,
            Role::User,
            "Возьми ВОДУ и карту".into(),
            Status::Done,
        ))
        .unwrap();

        let found = block_on(db.search_chats("postgres".into())).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].chat_id, sql.id);
        assert_eq!(found[0].message_id, Some(reply.id));
        let snippet = found[0].snippet.as_deref().unwrap();
        assert!(snippet.contains("\u{2}PostgreSQL\u{3}"), "{snippet}");

        // Every word must match; the title counts.
        assert!(
            block_on(db.search_chats("sqlite hike".into()))
                .unwrap()
                .is_empty()
        );
        let hike = block_on(db.search_chats("HIKE".into())).unwrap();
        assert_eq!((hike[0].chat_id, hike[0].message_id), (trip.id, None));
        // Case folds for Cyrillic too, and the last word is a prefix.
        let water = block_on(db.search_chats("вод".into())).unwrap();
        assert_eq!(water[0].chat_id, other.id);
        // Quotes and operators are words, not syntax.
        for odd in ["\"", "NOT", "a OR", "*", "(", "sqlite\" OR \"x", ""] {
            assert!(block_on(db.search_chats(odd.into())).is_ok(), "{odd}");
        }
        // A deleted chat is no longer found.
        block_on(db.delete_chats(vec![sql.id])).unwrap();
        assert!(
            block_on(db.search_chats("postgres".into()))
                .unwrap()
                .is_empty()
        );
    }
}
