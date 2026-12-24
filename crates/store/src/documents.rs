//! Documents attached to messages (docs/adr/0024-documents-in-chats.md): the text read from a
//! file, kept with its message.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use rusqlite::{Transaction, params};

use crate::db::{Db, DbError};

/// The most documents one message carries.
pub const MAX_DOCUMENTS: usize = 4;

/// A document of a message, without its text, which can be megabytes: see
/// [`Db::document_texts`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentFile {
    pub id: i64,
    /// The file's name, without its folder.
    pub name: String,
    pub pages: Option<u32>,
    /// The text's length in bytes.
    pub size: u64,
}

/// A document to keep with a new message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewDocument {
    Read {
        name: String,
        pages: Option<u32>,
        text: Arc<str>,
    },
    /// The same as this one, which another message has: an edited message is a new one.
    CopyOf(i64),
}

impl Db {
    /// The texts of the documents in a chat's messages from `seq` on, by document.
    pub fn document_texts(
        &self,
        chat_id: i64,
        seq: i64,
    ) -> impl Future<Output = Result<HashMap<i64, String>, DbError>> + use<> {
        self.call(move |conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT d.id, d.text FROM documents d
                 JOIN messages m ON m.id = d.message_id
                 WHERE m.chat_id = ?1 AND m.seq >= ?2",
            )?;
            let texts = stmt.query_map([chat_id, seq], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(texts.collect::<Result<_, _>>()?)
        })
    }
}

/// Keeps `documents` with a message, in order.
pub(crate) fn add(
    tx: &Transaction<'_>,
    message_id: i64,
    documents: &[NewDocument],
) -> rusqlite::Result<Vec<DocumentFile>> {
    for (position, document) in documents.iter().enumerate() {
        let added = match document {
            NewDocument::Read { name, pages, text } => tx.execute(
                "INSERT INTO documents (message_id, position, name, pages, text)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![message_id, position, name, pages, text],
            )?,
            NewDocument::CopyOf(id) => tx.execute(
                "INSERT INTO documents (message_id, position, name, pages, text)
                 SELECT ?1, ?2, name, pages, text FROM documents WHERE id = ?3",
                params![message_id, position, id],
            )?,
        };
        if added == 0 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
    }
    let mut stmt = tx.prepare_cached(
        "SELECT id, name, pages, octet_length(text) FROM documents
         WHERE message_id = ?1 ORDER BY position",
    )?;
    let kept = stmt.query_map([message_id], |r| file(r, 0))?;
    kept.collect()
}

/// A row of `id, name, pages, size`, starting at column `at`.
pub(crate) fn file(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<DocumentFile> {
    Ok(DocumentFile {
        id: row.get(at)?,
        name: row.get(at + 1)?,
        pages: row.get(at + 2)?,
        size: row.get(at + 3)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chats::{Attachments, Role, Status};
    use crate::test_dir::{TestDir, block_on};

    fn read(name: &str, text: &str) -> NewDocument {
        NewDocument::Read {
            name: name.into(),
            pages: Some(3),
            text: text.into(),
        }
    }

    fn with(documents: Vec<NewDocument>) -> Attachments {
        Attachments {
            documents,
            ..Attachments::default()
        }
    }

    fn rows(db: &Db) -> i64 {
        block_on(
            db.call(|conn| Ok(conn.query_row("SELECT COUNT(*) FROM documents", [], |r| r.get(0))?)),
        )
        .unwrap()
    }

    #[test]
    fn documents_stay_with_their_message_and_go_with_it() {
        let dir = TestDir::new();
        let db = Db::open(&dir.path().join("app.sqlite3")).unwrap();
        let chat = block_on(db.create_chat("t".into(), None, None)).unwrap().id;
        let ask = |text: &str, attachments| {
            block_on(db.add_message_with(chat, Role::User, text.into(), Status::Done, attachments))
        };
        let first = ask(
            "",
            with(vec![read("a.pdf", "\u{457}\u{457}"), read("b.txt", "b")]),
        )
        .unwrap();
        assert_eq!(first.documents[0].name, "a.pdf");
        assert_eq!(first.documents[0].size, 4);
        assert_eq!(first.documents[1].pages, Some(3));
        assert_eq!(block_on(db.messages(chat)).unwrap()[0], first);

        // An edited message carries the same document, and the old way keeps its own.
        block_on(db.branch_from(chat, 0)).unwrap();
        let again = ask(
            "why?",
            with(vec![NewDocument::CopyOf(first.documents[0].id)]),
        )
        .unwrap();
        assert_ne!(again.documents[0].id, first.documents[0].id);
        let texts = block_on(db.document_texts(chat, 0)).unwrap();
        assert_eq!(
            texts,
            HashMap::from([(again.documents[0].id, "\u{457}\u{457}".to_owned())])
        );
        assert!(
            block_on(db.document_texts(chat, again.seq + 1))
                .unwrap()
                .is_empty()
        );
        assert_eq!(rows(&db), 3);

        // A copy of a document that is gone keeps nothing of the message.
        assert!(ask("x", with(vec![NewDocument::CopyOf(999)])).is_err());
        assert_eq!(block_on(db.messages(chat)).unwrap().len(), 1);

        block_on(db.delete_chats(vec![chat])).unwrap();
        assert_eq!(rows(&db), 0);
    }
}
