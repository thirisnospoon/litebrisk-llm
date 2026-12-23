//! Saved prompts: texts the user puts into the message box instead of typing them again
//! (docs/adr/0006-database.md, schema 15).

use std::future::Future;

use rusqlite::params;

use crate::chats::{MAX_INSTRUCTIONS, clean_instructions};
use crate::db::{Db, DbError};

/// A longer text is cut to this many bytes, as a chat's instructions are.
pub const MAX_PROMPT: usize = MAX_INSTRUCTIONS;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub id: i64,
    pub text: String,
}

impl Db {
    /// Every saved prompt, by its text.
    pub fn prompts(&self) -> impl Future<Output = Result<Vec<Prompt>, DbError>> + use<> {
        self.call(|conn| {
            let mut stmt =
                conn.prepare_cached("SELECT id, text FROM prompts ORDER BY text COLLATE NOCASE")?;
            let rows = stmt.query_map([], |row| {
                Ok(Prompt {
                    id: row.get(0)?,
                    text: row.get(1)?,
                })
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    /// Saves a new prompt, or `id` with another text. The text is kept as a chat's
    /// instructions are, trimmed and cut; blank text saves nothing.
    pub fn save_prompt(
        &self,
        id: Option<i64>,
        text: &str,
    ) -> impl Future<Output = Result<(), DbError>> + use<> {
        let text = clean_instructions(text);
        self.call(move |conn| {
            let Some(text) = text else {
                return Ok(());
            };
            match id {
                Some(id) => conn.execute(
                    "UPDATE prompts SET text = ?2 WHERE id = ?1",
                    params![id, text],
                )?,
                None => conn.execute(
                    "INSERT INTO prompts (text, created_at) VALUES (?1, unixepoch())",
                    params![text],
                )?,
            };
            Ok(())
        })
    }

    pub fn delete_prompt(&self, id: i64) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            conn.execute("DELETE FROM prompts WHERE id = ?1", [id])?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::{TestDir, block_on};

    #[test]
    fn prompts_are_saved_changed_and_deleted() {
        let dir = TestDir::new();
        let db = Db::open(&dir.path().join("app.sqlite3")).unwrap();
        let texts = || -> Vec<String> {
            block_on(db.prompts())
                .unwrap()
                .into_iter()
                .map(|p| p.text)
                .collect()
        };
        block_on(db.save_prompt(None, " Translate to Ukrainian:\n")).unwrap();
        block_on(db.save_prompt(None, "explain simply")).unwrap();
        block_on(db.save_prompt(None, " \n")).unwrap();
        assert_eq!(texts(), ["explain simply", "Translate to Ukrainian:"]);

        let first = block_on(db.prompts()).unwrap()[0].id;
        block_on(db.save_prompt(Some(first), "Explain")).unwrap();
        block_on(db.save_prompt(Some(first), "")).unwrap();
        assert_eq!(texts(), ["Explain", "Translate to Ukrainian:"]);
        block_on(db.delete_prompt(first)).unwrap();
        assert_eq!(texts(), ["Translate to Ukrainian:"]);
    }
}
