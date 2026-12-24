//! Remote servers and the models they list (docs/adr/0016-remote-servers.md, schema 11).
//! The key of a server is in Credential Manager; only whether there is one is kept here.

use std::future::Future;

use rusqlite::params;

use crate::db::{Db, DbError};

/// The longest server name kept, in characters.
pub const MAX_SERVER_NAME: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteServer {
    pub id: i64,
    pub name: String,
    /// Checked by `net::remote_base` before it was saved.
    pub base_url: String,
    pub has_key: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteModel {
    pub id: i64,
    pub server_id: i64,
    /// The id the server knows it by.
    pub model: String,
}

fn clean_name(name: &str) -> String {
    let one_line: String = name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_SERVER_NAME)
        .collect();
    if one_line.is_empty() {
        "Server".to_owned()
    } else {
        one_line
    }
}

impl Db {
    /// Every server, by name.
    pub fn remote_servers(
        &self,
    ) -> impl Future<Output = Result<Vec<RemoteServer>, DbError>> + use<> {
        self.call(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT id, name, base_url, has_key FROM remote_servers
                 ORDER BY name COLLATE NOCASE, id",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(RemoteServer {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    base_url: row.get(2)?,
                    has_key: row.get(3)?,
                })
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    /// Every remote model, by server and in the order the server listed them.
    pub fn remote_models(&self) -> impl Future<Output = Result<Vec<RemoteModel>, DbError>> + use<> {
        self.call(|conn| {
            let mut stmt =
                conn.prepare_cached("SELECT id, server_id, model FROM remote_models ORDER BY id")?;
            let rows = stmt.query_map([], |row| {
                Ok(RemoteModel {
                    id: row.get(0)?,
                    server_id: row.get(1)?,
                    model: row.get(2)?,
                })
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    /// Adds a server with the models it listed.
    pub fn add_remote_server(
        &self,
        name: &str,
        base_url: String,
        has_key: bool,
        models: Vec<String>,
    ) -> impl Future<Output = Result<RemoteServer, DbError>> + use<> {
        let name = clean_name(name);
        self.call(move |conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO remote_servers (name, base_url, has_key, created_at)
                 VALUES (?1, ?2, ?3, unixepoch())",
                params![name, base_url, has_key],
            )?;
            let id = tx.last_insert_rowid();
            set_models(&tx, id, &models)?;
            tx.commit()?;
            Ok(RemoteServer {
                id,
                name,
                base_url,
                has_key,
            })
        })
    }

    /// Replaces a server's model list: models still listed keep their ids, so chats on
    /// them stay on them; chats on the others are left with no model.
    pub fn set_remote_models(
        &self,
        server_id: i64,
        models: Vec<String>,
    ) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            let tx = conn.transaction()?;
            set_models(&tx, server_id, &models)?;
            tx.commit()?;
            Ok(())
        })
    }

    pub fn set_remote_has_key(
        &self,
        server_id: i64,
        has_key: bool,
    ) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            conn.execute(
                "UPDATE remote_servers SET has_key = ?2 WHERE id = ?1",
                params![server_id, has_key],
            )?;
            Ok(())
        })
    }

    /// Deletes a server and its models. Chats on them stay, with no model.
    pub fn delete_remote_server(
        &self,
        server_id: i64,
    ) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            conn.execute("DELETE FROM remote_servers WHERE id = ?1", [server_id])?;
            Ok(())
        })
    }

    /// Puts a chat on a remote model.
    pub fn set_chat_remote_model(
        &self,
        chat_id: i64,
        remote_model_id: i64,
    ) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            conn.execute(
                "UPDATE chats SET remote_model_id = ?2, model_id = NULL WHERE id = ?1",
                params![chat_id, remote_model_id],
            )?;
            Ok(())
        })
    }
}

fn set_models(
    tx: &rusqlite::Transaction<'_>,
    server_id: i64,
    models: &[String],
) -> Result<(), DbError> {
    let listed: Vec<String> = tx
        .prepare_cached("SELECT model FROM remote_models WHERE server_id = ?1")?
        .query_map([server_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    // A model a chat is on stays: servers such as LM Studio list only what is loaded, and
    // deleting it would take the model off every chat on it for good.
    for gone in listed.iter().filter(|m| !models.contains(m)) {
        tx.execute(
            "DELETE FROM remote_models WHERE server_id = ?1 AND model = ?2 \
             AND NOT EXISTS (SELECT 1 FROM chats WHERE chats.remote_model_id = remote_models.id)",
            params![server_id, gone],
        )?;
    }
    for model in models {
        tx.execute(
            "INSERT OR IGNORE INTO remote_models (server_id, model) VALUES (?1, ?2)",
            params![server_id, model],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::{TestDir, block_on};

    fn open(dir: &TestDir) -> Db {
        Db::open(&dir.path().join("app.sqlite3")).unwrap()
    }

    fn ids(db: &Db) -> Vec<(i64, String)> {
        block_on(db.remote_models())
            .unwrap()
            .into_iter()
            .map(|m| (m.id, m.model))
            .collect()
    }

    #[test]
    fn a_refreshed_list_keeps_the_models_still_there() {
        let dir = TestDir::new();
        let db = open(&dir);
        let server = block_on(db.add_remote_server(
            "  Box\n upstairs ",
            "http://192.168.1.5:8080/v1".into(),
            true,
            vec!["a".into(), "b".into()],
        ))
        .unwrap();
        assert_eq!(server.name, "Box upstairs");
        let before = ids(&db);
        let b = before.iter().find(|(_, m)| m == "b").unwrap().0;
        let chat = block_on(db.create_chat("c".into(), None, None)).unwrap();
        block_on(db.set_chat_remote_model(chat.id, b)).unwrap();

        block_on(db.set_remote_models(server.id, vec!["b".into(), "c".into()])).unwrap();
        let after = ids(&db);
        assert_eq!(
            after.iter().map(|(_, m)| m.as_str()).collect::<Vec<_>>(),
            ["b", "c"]
        );
        assert_eq!(after[0].0, b);
        let chats = block_on(db.chats()).unwrap();
        assert_eq!(chats[0].remote_model_id, Some(b));

        // No longer listed, but a chat is on it: it stays, so the chat keeps its model.
        block_on(db.set_remote_models(server.id, vec!["c".into()])).unwrap();
        let chats = block_on(db.chats()).unwrap();
        assert_eq!(chats[0].remote_model_id, Some(b));
        assert_eq!(ids(&db).len(), 2);
        block_on(db.delete_chats(vec![chat.id])).unwrap();
        block_on(db.set_remote_models(server.id, vec!["c".into()])).unwrap();
        assert_eq!(ids(&db).len(), 1);
    }

    #[test]
    fn deleting_a_server_keeps_its_chats_with_no_model() {
        let dir = TestDir::new();
        let db = open(&dir);
        let server = block_on(db.add_remote_server(
            "S",
            "https://api.example.com/v1".into(),
            false,
            vec!["m".into()],
        ))
        .unwrap();
        let model = ids(&db)[0].0;
        let chat = block_on(db.create_chat("c".into(), None, None)).unwrap();
        block_on(db.set_chat_remote_model(chat.id, model)).unwrap();
        block_on(db.delete_remote_server(server.id)).unwrap();
        assert!(block_on(db.remote_servers()).unwrap().is_empty());
        assert!(ids(&db).is_empty());
        let chats = block_on(db.chats()).unwrap();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0].remote_model_id, None);
    }
}
