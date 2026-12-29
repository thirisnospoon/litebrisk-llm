//! Starred replies (docs/adr/0028-starred-replies.md, schema 17).

use std::collections::HashMap;
use std::future::Future;

use rusqlite::{OptionalExtension, params};

use crate::chats::{self, Found};
use crate::db::{Db, DbError};

/// The most starred replies that are listed.
pub const MAX_STARRED: usize = 200;
/// The start of a reply shown when no words are looked for, in characters.
const HEAD: usize = 200;

/// The starred replies that match, the last starred first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Starred {
    pub replies: Vec<StarredReply>,
    /// There are more than [`MAX_STARRED`].
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StarredReply {
    /// The chat it belongs to, also when it is in another version of that chat.
    pub found: Found,
    /// It is in a version of the chat that is not the one shown.
    pub set_aside: bool,
}

impl Db {
    /// Stars a reply or takes the star off. Returns `false` if there is no such reply.
    pub fn set_starred(
        &self,
        message_id: i64,
        starred: bool,
    ) -> impl Future<Output = Result<bool, DbError>> + use<> {
        self.call(move |conn| {
            let changed = conn.execute(
                "UPDATE messages SET starred_at = CASE WHEN ?2 THEN unixepoch() END
                 WHERE id = ?1 AND role = 'assistant'",
                params![message_id, starred],
            )?;
            Ok(changed == 1)
        })
    }

    pub fn has_starred(&self) -> impl Future<Output = Result<bool, DbError>> + use<> {
        self.call(|conn| {
            let sql = "SELECT EXISTS (SELECT 1 FROM messages WHERE starred_at IS NOT NULL)";
            Ok(conn.query_row(sql, [], |r| r.get(0))?)
        })
    }

    /// The starred replies that contain every word of `text`, the last word as a prefix, or
    /// whose chat's title does; all of them when it is blank. At most [`MAX_STARRED`].
    pub fn starred(&self, text: String) -> impl Future<Output = Result<Starred, DbError>> + use<> {
        self.call(move |conn| {
            let words = chats::search_words(&text);
            let mut snippets: HashMap<i64, String> = HashMap::new();
            if let Some(query) = chats::fts_query(&text) {
                let mut stmt = conn.prepare_cached(
                    "SELECT m.id, snippet(message_search, 0, char(2), char(3), '\u{2026}', 12)
                     FROM message_search JOIN messages m ON m.id = message_search.rowid
                     WHERE message_search MATCH ?1 AND m.starred_at IS NOT NULL",
                )?;
                let mut rows = stmt.query([query])?;
                while let Some(row) = rows.next()? {
                    snippets.insert(row.get(0)?, row.get(1)?);
                }
            }
            let mut stmt = conn.prepare_cached(
                "SELECT id, chat_id, substr(content, 1, ?1) FROM messages
                 WHERE starred_at IS NOT NULL ORDER BY starred_at DESC, id DESC",
            )?;
            let mut rows = stmt.query([HEAD])?;
            let mut listed: HashMap<i64, (i64, String)> = HashMap::new();
            let mut starred = Starred::default();
            while let Some(row) = rows.next()? {
                let (id, kept_in): (i64, i64) = (row.get(0)?, row.get(1)?);
                let (chat_id, title) = match listed.get(&kept_in) {
                    Some(chat) => chat.clone(),
                    None => {
                        let chat = listed_chat(conn, kept_in)?;
                        listed.insert(kept_in, chat.clone());
                        chat
                    }
                };
                let snippet = snippets.remove(&id);
                if snippet.is_none() && !chats::has_words(&title, &words) {
                    continue;
                }
                if starred.replies.len() == MAX_STARRED {
                    starred.more = true;
                    break;
                }
                let head = || row.get::<_, String>(2);
                starred.replies.push(StarredReply {
                    found: Found {
                        chat_id,
                        title,
                        message_id: Some(id),
                        snippet: Some(snippet.map_or_else(head, Ok)?),
                    },
                    set_aside: chat_id != kept_in,
                });
            }
            Ok(starred)
        })
    }

    /// Makes the version of a chat that holds message `id` the one shown. Returns the chat, or
    /// `None` if the message is gone.
    pub fn bring_back(
        &self,
        message_id: i64,
    ) -> impl Future<Output = Result<Option<i64>, DbError>> + use<> {
        self.call(move |conn| {
            let tx = conn.transaction()?;
            let kept_in: Option<i64> = tx
                .query_row(
                    "SELECT chat_id FROM messages WHERE id = ?1",
                    [message_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(mut chat_id) = kept_in else {
                return Ok(None);
            };
            // The branches it is in, the innermost first.
            let mut branches = Vec::new();
            while let Some(parent) = branch_of(&tx, chat_id)? {
                branches.push(chat_id);
                chat_id = parent;
            }
            // Once a branch is shown, the ones inside it belong to the chat.
            for branch in branches.into_iter().rev() {
                chats::switch(&tx, chat_id, branch)?;
            }
            tx.commit()?;
            Ok(Some(chat_id))
        })
    }
}

fn branch_of(conn: &rusqlite::Connection, chat_id: i64) -> rusqlite::Result<Option<i64>> {
    conn.prepare_cached("SELECT branch_of FROM chats WHERE id = ?1")?
        .query_row([chat_id], |r| r.get(0))
}

/// The chat in the list that `chat_id` is, or is a branch of, and its title.
fn listed_chat(conn: &rusqlite::Connection, mut chat_id: i64) -> rusqlite::Result<(i64, String)> {
    while let Some(parent) = branch_of(conn, chat_id)? {
        chat_id = parent;
    }
    let title = conn
        .prepare_cached("SELECT title FROM chats WHERE id = ?1")?
        .query_row([chat_id], |r| r.get(0))?;
    Ok((chat_id, title))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chats::{Role, Status};
    use crate::test_dir::{TestDir, block_on};

    fn open(dir: &TestDir) -> Db {
        Db::open(&dir.path().join("app.sqlite3")).unwrap()
    }

    fn chat(db: &Db, title: &str) -> i64 {
        block_on(db.create_chat(title.into(), None, None))
            .unwrap()
            .id
    }

    fn say(db: &Db, chat: i64, role: Role, text: &str) -> i64 {
        block_on(db.add_message(chat, role, text.into(), Status::Done))
            .unwrap()
            .id
    }

    fn star(db: &Db, id: i64) {
        assert!(block_on(db.set_starred(id, true)).unwrap());
    }

    fn ids(db: &Db, words: &str) -> Vec<i64> {
        let starred = block_on(db.starred(words.into())).unwrap();
        let replies = starred.replies.into_iter();
        replies.filter_map(|r| r.found.message_id).collect()
    }

    fn texts(db: &Db, chat: i64) -> Vec<String> {
        let messages = block_on(db.messages(chat)).unwrap();
        messages.into_iter().map(|m| m.content).collect()
    }

    #[test]
    fn a_star_is_kept_on_a_reply_and_taken_off() {
        let dir = TestDir::new();
        let db = open(&dir);
        let chat = chat(&db, "c");
        let question = say(&db, chat, Role::User, "q");
        let reply = say(&db, chat, Role::Assistant, "a");
        assert!(!block_on(db.has_starred()).unwrap());
        star(&db, reply);
        assert!(block_on(db.has_starred()).unwrap());
        let messages = block_on(db.messages(chat)).unwrap();
        assert_eq!(
            messages.iter().map(|m| m.starred).collect::<Vec<_>>(),
            [false, true]
        );
        // A question takes no star, and neither does a message that is gone.
        assert!(!block_on(db.set_starred(question, true)).unwrap());
        assert!(!block_on(db.set_starred(999, true)).unwrap());
        assert!(block_on(db.set_starred(reply, false)).unwrap());
        assert!(ids(&db, "").is_empty() && !block_on(db.has_starred()).unwrap());
    }

    #[test]
    fn words_narrow_the_list_by_the_reply_and_by_the_title() {
        let dir = TestDir::new();
        let db = open(&dir);
        let (soup, code) = (chat(&db, "Борщ"), chat(&db, "Rust"));
        let recipe = say(&db, soup, Role::Assistant, "Свёклу запечь\n\nи нарезать");
        let command = say(&db, code, Role::Assistant, "cargo clippy --fix");
        say(&db, code, Role::Assistant, "cargo without a star");
        star(&db, recipe);
        star(&db, command);
        assert_eq!(ids(&db, "  "), [command, recipe]);
        assert_eq!(ids(&db, "clip"), [command]);
        assert_eq!(ids(&db, "борщ"), [recipe]);
        assert!(ids(&db, "borscht").is_empty());
        for odd in ["\"", "NOT", "*", "clippy\" OR \"x"] {
            assert!(block_on(db.starred(odd.into())).is_ok(), "{odd}");
        }
        let found = block_on(db.starred("fix".into()))
            .unwrap()
            .replies
            .remove(0);
        assert_eq!(found.found.title, "Rust");
        assert!(found.found.snippet.unwrap().contains("\u{2}fix\u{3}"));
        // The stars go with their chat.
        block_on(db.delete_chats(vec![code])).unwrap();
        assert_eq!(ids(&db, ""), [recipe]);
    }

    #[test]
    fn the_list_says_when_it_is_cut_and_words_reach_the_rest() {
        let dir = TestDir::new();
        let db = open(&dir);
        let chat = chat(&db, "c");
        for n in 0..MAX_STARRED {
            star(&db, say(&db, chat, Role::Assistant, &format!("reply{n}")));
        }
        assert!(!block_on(db.starred(String::new())).unwrap().more);
        star(&db, say(&db, chat, Role::Assistant, "one more"));
        let starred = block_on(db.starred(String::new())).unwrap();
        assert!(starred.more && starred.replies.len() == MAX_STARRED);
        assert_eq!(ids(&db, "reply0").len(), 1);
    }

    #[test]
    fn a_reply_set_aside_stays_in_the_list_and_comes_back() {
        let dir = TestDir::new();
        let db = open(&dir);
        let chat = chat(&db, "c");
        say(&db, chat, Role::User, "q1");
        say(&db, chat, Role::Assistant, "a1");
        say(&db, chat, Role::User, "q2");
        let kept = say(&db, chat, Role::Assistant, "a2");
        star(&db, kept);
        // The branch with the reply ends up inside another one.
        block_on(db.branch_from(chat, 3)).unwrap();
        say(&db, chat, Role::Assistant, "a2 again");
        block_on(db.branch_from(chat, 1)).unwrap();
        say(&db, chat, Role::Assistant, "a1 again");
        block_on(db.rename_chat(chat, "renamed".into())).unwrap();

        let starred = block_on(db.starred(String::new())).unwrap().replies;
        assert_eq!(starred.len(), 1);
        assert!(starred[0].set_aside);
        assert_eq!(starred[0].found.chat_id, chat);
        assert_eq!(starred[0].found.title, "renamed");

        assert_eq!(block_on(db.bring_back(kept)).unwrap(), Some(chat));
        assert_eq!(texts(&db, chat), ["q1", "a1", "q2", "a2"]);
        assert!(!block_on(db.starred(String::new())).unwrap().replies[0].set_aside);
        // Nothing is lost: both other ways are still there.
        let forks = block_on(db.forks(chat)).unwrap();
        assert_eq!(
            forks.iter().map(|f| f.ways.len()).collect::<Vec<_>>(),
            [2, 2]
        );
        // Already shown: nothing moves.
        assert_eq!(block_on(db.bring_back(kept)).unwrap(), Some(chat));
        assert_eq!(texts(&db, chat), ["q1", "a1", "q2", "a2"]);
        assert_eq!(block_on(db.bring_back(999)).unwrap(), None);
    }
}
