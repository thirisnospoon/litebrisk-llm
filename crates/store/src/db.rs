//! `app.sqlite3`: one connection on one thread (docs/adr/0006-database.md).

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, OptionalExtension, params};

use crate::models::{Model, NewModel, Overrides, Ownership, Thinking, clean_label};
use crate::settings::RunOn;

/// Schema versions in order; `PRAGMA user_version` counts how many have been applied.
const MIGRATIONS: &[&str] = &[
    include_str!("schema/1.sql"),
    include_str!("schema/2.sql"),
    include_str!("schema/3.sql"),
    include_str!("schema/4.sql"),
    include_str!("schema/5.sql"),
    include_str!("schema/6.sql"),
    include_str!("schema/7.sql"),
    include_str!("schema/8.sql"),
    include_str!("schema/9.sql"),
    include_str!("schema/10.sql"),
    include_str!("schema/11.sql"),
    include_str!("schema/12.sql"),
    include_str!("schema/13.sql"),
    include_str!("schema/14.sql"),
    include_str!("schema/15.sql"),
    include_str!("schema/16.sql"),
    include_str!("schema/17.sql"),
];

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("cannot open {}: {error}", path.display())]
    Open {
        path: PathBuf,
        error: rusqlite::Error,
    },
    #[error(
        "{} is damaged or is not a database. Move it out of the data folder to start with an \
         empty model list and no chats",
        path.display()
    )]
    Damaged { path: PathBuf },
    #[error(
        "{} was written by a newer version of Litebrisk LLM (schema {found}; this version knows \
         up to {known}). Install the newer version",
        path.display()
    )]
    NewerSchema {
        path: PathBuf,
        found: i64,
        known: i64,
    },
    #[error("the database could not save the change: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("the database has stopped")]
    Stopped,
}

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

/// The database. Cheap to share: every call queues a job for the database thread.
#[derive(Debug, Clone)]
pub struct Db {
    jobs: mpsc::Sender<Job>,
}

/// A model that was already in the list when it was added again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Added {
    New(Model),
    AlreadyListed(Model),
}

impl Db {
    /// Opens or creates the database and brings its schema up to date, on the database
    /// thread. Blocks until that is done.
    pub fn open(path: &Path) -> Result<Self, DbError> {
        let (jobs, queue) = mpsc::channel::<Job>();
        let (opened, result) = mpsc::sync_channel(1);
        let path = path.to_path_buf();
        std::thread::Builder::new()
            .name("database".into())
            .spawn(move || {
                let mut conn = match open(&path) {
                    Ok(conn) => {
                        let _ = opened.send(Ok(()));
                        conn
                    }
                    Err(error) => {
                        let _ = opened.send(Err(error));
                        return;
                    }
                };
                // Ends when every `Db` is dropped, after the jobs already queued.
                while let Ok(job) = queue.recv() {
                    job(&mut conn);
                }
            })
            .map_err(|_| DbError::Stopped)?;
        result.recv().map_err(|_| DbError::Stopped)??;
        Ok(Self { jobs })
    }

    /// Runs `f` on the database thread.
    pub(crate) fn call<R, F>(&self, f: F) -> impl Future<Output = Result<R, DbError>> + use<R, F>
    where
        R: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<R, DbError> + Send + 'static,
    {
        let (reply, answer) = futures_channel::oneshot::channel();
        let queued = self.jobs.send(Box::new(move |conn| {
            let _ = reply.send(f(conn));
        }));
        async move {
            queued.map_err(|_| DbError::Stopped)?;
            answer.await.map_err(|_| DbError::Stopped)?
        }
    }

    /// Every model in the list, by name.
    pub fn models(&self) -> impl Future<Output = Result<Vec<Model>, DbError>> + use<> {
        self.call(|conn| {
            let mut stmt = conn.prepare_cached(&format!("{SELECT_MODEL} ORDER BY name, id"))?;
            let rows = stmt.query_map([], model_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    /// Adds a model, unless a model with the same path is already listed.
    pub fn add_model(
        &self,
        model: NewModel,
    ) -> impl Future<Output = Result<Added, DbError>> + use<> {
        self.call(move |conn| {
            let tx = conn.transaction()?;
            let existing = tx
                .query_row(
                    &format!("{SELECT_MODEL} WHERE path = ?1"),
                    [&model.path],
                    model_row,
                )
                .optional()?;
            if let Some(mut existing) = existing {
                // The file may have been replaced or downloaded again since. Who owns it does
                // not change with its contents.
                let found = NewModel {
                    path: existing.new.path.clone(),
                    ownership: existing.new.ownership,
                    ..model
                };
                if found != existing.new {
                    tx.execute(
                        "UPDATE models SET size_bytes = ?2, modified_at = ?3, header_bytes = ?4,
                             name = ?5, architecture = ?6, size_label = ?7, file_type = ?8,
                             context_length = ?9, thinking = ?10, vocab = ?11
                         WHERE id = ?1",
                        params![
                            existing.id,
                            found.size_bytes,
                            found.modified_at,
                            found.header_bytes,
                            found.name,
                            found.architecture,
                            found.size_label,
                            found.file_type,
                            found.context_length,
                            found.thinking.map(Thinking::as_str),
                            found.vocab,
                        ],
                    )?;
                    tx.commit()?;
                    existing.new = found;
                }
                return Ok(Added::AlreadyListed(existing));
            }
            tx.execute(
                "INSERT INTO models (path, ownership, size_bytes, modified_at, header_bytes, name,
                     architecture, size_label, file_type, context_length, thinking, vocab,
                     added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, unixepoch())",
                params![
                    model.path,
                    model.ownership.as_str(),
                    model.size_bytes,
                    model.modified_at,
                    model.header_bytes,
                    model.name,
                    model.architecture,
                    model.size_label,
                    model.file_type,
                    model.context_length,
                    model.thinking.map(Thinking::as_str),
                    model.vocab,
                ],
            )?;
            let id = tx.last_insert_rowid();
            let added = tx.query_row(&format!("{SELECT_MODEL} WHERE id = ?1"), [id], model_row)?;
            tx.commit()?;
            Ok(Added::New(added))
        })
    }

    /// Records what the app reads from a model's header, for a model listed before the app
    /// read it: what its template lets the app set about thinking, and its tokenizer.
    pub fn set_model_header_facts(
        &self,
        id: i64,
        thinking: Thinking,
        vocab: String,
    ) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            conn.execute(
                "UPDATE models SET thinking = ?2, vocab = ?3 WHERE id = ?1",
                params![id, thinking.as_str(), vocab],
            )?;
            Ok(())
        })
    }

    /// Gives a model a name of the user's; a blank name, or the model's own, removes it.
    /// Returns the name kept.
    pub fn set_model_label(
        &self,
        id: i64,
        text: &str,
    ) -> impl Future<Output = Result<Option<String>, DbError>> + use<> {
        let text = text.to_owned();
        self.call(move |conn| {
            let own: String =
                conn.query_row("SELECT name FROM models WHERE id = ?1", [id], |r| r.get(0))?;
            let label = clean_label(&text, &own);
            conn.execute(
                "UPDATE models SET label = ?2 WHERE id = ?1",
                params![id, label],
            )?;
            Ok(label)
        })
    }

    /// Keeps what `id` runs with apart from the app's settings.
    pub fn set_model_overrides(
        &self,
        id: i64,
        overrides: Overrides,
    ) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            let context = overrides.context_tokens.map(|c| c.unwrap_or(0));
            conn.execute(
                "UPDATE models SET context_tokens = ?2, run_on = ?3, helper = ?4 WHERE id = ?1",
                params![
                    id,
                    context,
                    overrides.run_on.map(RunOn::as_str),
                    overrides.helper_off.then_some("off"),
                ],
            )?;
            Ok(())
        })
    }

    /// Writes a consistent copy of the database to `target` for a move of the data folder
    /// from `old_root` to `new_root`, with the models that were inside the old folder listed
    /// at their place in the new one.
    pub fn copy_to(
        &self,
        target: &Path,
        old_root: &Path,
        new_root: &Path,
    ) -> impl Future<Output = Result<(), DbError>> + use<> {
        let target = target.to_path_buf();
        let old_root = old_root.to_string_lossy().into_owned();
        let new_root = new_root.to_string_lossy().into_owned();
        self.call(move |conn| {
            conn.execute("VACUUM INTO ?1", [target.to_string_lossy()])?;
            let mut copy = Connection::open(&target)?;
            let tx = copy.transaction()?;
            let moved: Vec<(i64, String)> = {
                let mut rows = tx.prepare("SELECT id, path FROM models")?;
                rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<Vec<(i64, String)>, _>>()?
                    .into_iter()
                    .filter_map(|(id, path)| {
                        moved_path(&path, &old_root, &new_root).map(|p| (id, p))
                    })
                    .collect()
            };
            for (id, path) in moved {
                tx.execute(
                    "UPDATE models SET path = ?2 WHERE id = ?1",
                    params![id, path],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// Removes a model from the list. The file is not touched.
    pub fn remove_model(&self, id: i64) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            conn.execute("DELETE FROM models WHERE id = ?1", [id])?;
            Ok(())
        })
    }
}

/// `path` at its place under `new_root`, if it is inside `old_root`.
fn moved_path(path: &str, old_root: &str, new_root: &str) -> Option<String> {
    let old = old_root.trim_end_matches('\\');
    let head = path.get(..old.len())?;
    let rest = path.get(old.len()..)?;
    (head.eq_ignore_ascii_case(old) && rest.starts_with('\\'))
        .then(|| format!("{}{rest}", new_root.trim_end_matches('\\')))
}

const SELECT_MODEL: &str = "SELECT id, path, ownership, size_bytes, modified_at, header_bytes, \
     name, architecture, size_label, file_type, context_length, added_at, thinking, label, \
     context_tokens, run_on, vocab, helper FROM models";

fn model_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Model> {
    let ownership: String = row.get(2)?;
    Ok(Model {
        id: row.get(0)?,
        new: NewModel {
            path: row.get(1)?,
            ownership: Ownership::parse(&ownership).ok_or_else(|| {
                rusqlite::Error::FromSqlConversionFailure(
                    2,
                    rusqlite::types::Type::Text,
                    "unknown ownership".into(),
                )
            })?,
            size_bytes: row.get(3)?,
            modified_at: row.get(4)?,
            header_bytes: row.get(5)?,
            name: row.get(6)?,
            architecture: row.get(7)?,
            size_label: row.get(8)?,
            file_type: row.get(9)?,
            context_length: row.get(10)?,
            thinking: row
                .get::<_, Option<String>>(12)?
                .map(|t| {
                    Thinking::parse(&t).ok_or_else(|| {
                        rusqlite::Error::FromSqlConversionFailure(
                            12,
                            rusqlite::types::Type::Text,
                            "unknown thinking".into(),
                        )
                    })
                })
                .transpose()?,
            vocab: row.get(16)?,
        },
        added_at: row.get(11)?,
        label: row.get(13)?,
        overrides: Overrides {
            context_tokens: row.get::<_, Option<u32>>(14)?.map(|n| (n > 0).then_some(n)),
            // A value this version does not know follows the app's setting.
            run_on: row
                .get::<_, Option<String>>(15)?
                .and_then(|r| RunOn::parse(&r)),
            helper_off: row.get::<_, Option<String>>(17)?.as_deref() == Some("off"),
        },
    })
}

fn open(path: &Path) -> Result<Connection, DbError> {
    let open_error = |error| DbError::Open {
        path: path.to_path_buf(),
        error,
    };
    let mut conn = Connection::open(path).map_err(open_error)?;
    let damaged = |error: rusqlite::Error| match error.sqlite_error_code() {
        Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => DbError::Damaged {
            path: path.to_path_buf(),
        },
        _ => open_error(error),
    };
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(open_error)?;
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(damaged)?;
    let known = MIGRATIONS.len() as i64;
    if !(0..=known).contains(&version) {
        return Err(DbError::NewerSchema {
            path: path.to_path_buf(),
            found: version,
            known,
        });
    }
    let journal: String = conn
        .pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))
        .map_err(damaged)?;
    if !journal.eq_ignore_ascii_case("wal") {
        return Err(open_error(rusqlite::Error::InvalidQuery));
    }
    conn.pragma_update(None, "synchronous", "NORMAL")
        .map_err(open_error)?;
    conn.pragma_update(None, "foreign_keys", true)
        .map_err(open_error)?;
    for (applied, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        let tx = conn.transaction().map_err(open_error)?;
        tx.execute_batch(sql).map_err(damaged)?;
        tx.pragma_update(None, "user_version", applied as i64 + 1)
            .map_err(open_error)?;
        tx.commit().map_err(open_error)?;
    }
    // Only one copy of the app opens the folder (the lock), so a reply still marked as
    // streaming was cut off by a crash. It stays as it was, marked, and is not sent again.
    conn.execute(
        "UPDATE messages SET status = 'interrupted' WHERE status = 'streaming'",
        [],
    )
    .map_err(open_error)?;
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::{TestDir, block_on};

    fn new_model(path: &str) -> NewModel {
        NewModel {
            path: path.into(),
            ownership: Ownership::Imported,
            size_bytes: 639_446_688,
            modified_at: 1_765_000_000,
            header_bytes: 5_951_136,
            name: "Qwen3 0.6B".into(),
            architecture: Some("qwen3".into()),
            size_label: Some("0.6B".into()),
            file_type: Some("Q8_0".into()),
            context_length: Some(40960),
            thinking: Some(Thinking::Switch),
            vocab: Some("gpt2/qwen2/151936/151387/151643/151645".into()),
        }
    }

    #[test]
    fn paths_inside_the_old_folder_move_with_it() {
        let moved = |p| moved_path(p, r"C:\Users\a\Litebrisk LLM", r"D:\Litebrisk LLM");
        assert_eq!(
            moved(r"c:\users\A\Litebrisk LLM\models\q.gguf").as_deref(),
            Some(r"D:\Litebrisk LLM\models\q.gguf")
        );
        assert_eq!(moved(r"C:\Users\a\Litebrisk LLM2\q.gguf"), None);
        assert_eq!(moved(r"E:\models\q.gguf"), None);
        assert_eq!(moved("C:\\Users\\a\\Lite\u{e9}"), None);
    }

    #[test]
    fn a_copy_lists_moved_models_at_their_new_place() {
        let dir = TestDir::new();
        let old = dir.path().join("old");
        let new = dir.path().join("new");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        let db = Db::open(&old.join("app.sqlite3")).unwrap();
        let inside = old.join("models").join("a.gguf");
        block_on(db.add_model(new_model(inside.to_str().unwrap()))).unwrap();
        block_on(db.add_model(new_model(r"E:\elsewhere\b.gguf"))).unwrap();
        block_on(db.copy_to(&new.join("app.sqlite3"), &old, &new)).unwrap();
        drop(db);
        let copy = Db::open(&new.join("app.sqlite3")).unwrap();
        let mut paths: Vec<String> = block_on(copy.models())
            .unwrap()
            .into_iter()
            .map(|m| m.new.path)
            .collect();
        paths.sort();
        let expected = new.join("models").join("a.gguf");
        assert_eq!(paths, [expected.to_str().unwrap(), r"E:\elsewhere\b.gguf"]);
    }

    #[test]
    fn model_overrides_are_kept_and_cleared() {
        let dir = TestDir::new();
        let db = Db::open(&dir.path().join("app.sqlite3")).unwrap();
        block_on(db.add_model(new_model(r"C:\m\a.gguf"))).unwrap();
        let m = block_on(db.models()).unwrap().remove(0);
        assert!(m.overrides.is_empty());
        for overrides in [
            Overrides {
                context_tokens: Some(Some(8192)),
                run_on: Some(RunOn::Processor),
                helper_off: true,
            },
            Overrides {
                context_tokens: Some(None),
                run_on: Some(RunOn::Auto),
                helper_off: false,
            },
            Overrides::default(),
        ] {
            block_on(db.set_model_overrides(m.id, overrides)).unwrap();
            assert_eq!(block_on(db.models()).unwrap()[0].overrides, overrides);
        }
    }

    #[test]
    fn a_new_database_gets_the_current_schema_and_reopens() {
        let dir = TestDir::new();
        let path = dir.path().join("app.sqlite3");
        drop(Db::open(&path).unwrap());
        let db = Db::open(&path).unwrap();
        assert!(block_on(db.models()).unwrap().is_empty());
        let conn = Connection::open(&path).unwrap();
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, MIGRATIONS.len() as i64);
    }

    #[test]
    fn models_are_added_listed_and_removed() {
        let dir = TestDir::new();
        let db = Db::open(&dir.path().join("app.sqlite3")).unwrap();
        let Added::New(b) = block_on(db.add_model(new_model("D:\\m\\b.gguf"))).unwrap() else {
            panic!("expected a new row");
        };
        let mut a = new_model("D:\\m\\a.gguf");
        a.name = "A model".into();
        block_on(db.add_model(a)).unwrap();
        let names: Vec<_> = block_on(db.models())
            .unwrap()
            .into_iter()
            .map(|m| m.new.name)
            .collect();
        assert_eq!(names, ["A model", "Qwen3 0.6B"]);
        assert_eq!(b.new, new_model("D:\\m\\b.gguf"));
        assert!(b.added_at > 1_700_000_000);

        block_on(db.remove_model(b.id)).unwrap();
        assert_eq!(block_on(db.models()).unwrap().len(), 1);
    }

    #[test]
    fn what_a_model_can_think_is_filled_in_later_for_older_rows() {
        let dir = TestDir::new();
        let db = Db::open(&dir.path().join("app.sqlite3")).unwrap();
        let mut old = new_model("D:\\m\\old.gguf");
        old.thinking = None;
        old.vocab = None;
        let Added::New(old) = block_on(db.add_model(old)).unwrap() else {
            panic!("expected a new row");
        };
        assert_eq!(old.new.thinking, None);
        assert_eq!(old.new.vocab, None);
        block_on(db.set_model_header_facts(old.id, Thinking::Levels, "gpt2/-/3/-/1/2".into()))
            .unwrap();
        let listed = block_on(db.models()).unwrap();
        assert_eq!(listed[0].new.thinking, Some(Thinking::Levels));
        assert_eq!(listed[0].new.vocab.as_deref(), Some("gpt2/-/3/-/1/2"));
    }

    #[test]
    fn a_model_keeps_the_name_it_was_given() {
        let dir = TestDir::new();
        let db = Db::open(&dir.path().join("app.sqlite3")).unwrap();
        let Added::New(m) = block_on(db.add_model(new_model(r"D:\m\q.gguf"))).unwrap() else {
            panic!("expected a new row");
        };
        assert_eq!(m.display_name(), "Qwen3 0.6B");
        let kept = block_on(db.set_model_label(m.id, "  Quick\nhelper  ")).unwrap();
        assert_eq!(kept.as_deref(), Some("Quick helper"));
        let listed = &block_on(db.models()).unwrap()[0];
        assert_eq!(listed.display_name(), "Quick helper");
        assert_eq!(listed.new.name, "Qwen3 0.6B");
        let long = "x".repeat(200);
        let kept = block_on(db.set_model_label(m.id, &long)).unwrap();
        assert_eq!(
            kept.map(|l| l.chars().count()),
            Some(crate::models::MAX_LABEL)
        );
        for clear in ["   ", "Qwen3 0.6B"] {
            assert_eq!(block_on(db.set_model_label(m.id, clear)).unwrap(), None);
            assert_eq!(block_on(db.models()).unwrap()[0].label, None);
        }
    }

    #[test]
    fn the_same_path_is_listed_once_whatever_its_case() {
        let dir = TestDir::new();
        let db = Db::open(&dir.path().join("app.sqlite3")).unwrap();
        let first = block_on(db.add_model(new_model("D:\\Models\\q.gguf"))).unwrap();
        let again = block_on(db.add_model(new_model("d:\\models\\Q.GGUF"))).unwrap();
        let (Added::New(first), Added::AlreadyListed(again)) = (first, again) else {
            panic!("expected the second add to find the first");
        };
        assert_eq!(first.id, again.id);
    }

    #[test]
    fn a_replaced_file_added_again_keeps_its_place_and_name() {
        let dir = TestDir::new();
        let db = Db::open(&dir.path().join("app.sqlite3")).unwrap();
        let old = NewModel {
            ownership: Ownership::Managed,
            ..new_model("D:\\Models\\q.gguf")
        };
        let Added::New(first) = block_on(db.add_model(old.clone())).unwrap() else {
            panic!("expected a new model");
        };
        block_on(db.set_model_label(first.id, "Mine")).unwrap();
        let replaced = NewModel {
            path: "d:\\models\\Q.gguf".into(),
            ownership: Ownership::Imported,
            size_bytes: old.size_bytes + 1,
            modified_at: old.modified_at + 60,
            name: "Another".into(),
            ..old.clone()
        };
        let again = block_on(db.add_model(replaced.clone())).unwrap();
        let listed = block_on(db.models()).unwrap();
        assert_eq!(again, Added::AlreadyListed(listed[0].clone()));
        assert_eq!((listed.len(), listed[0].id), (1, first.id));
        assert_eq!(listed[0].label.as_deref(), Some("Mine"));
        assert_eq!(
            listed[0].new,
            NewModel {
                path: old.path,
                ownership: Ownership::Managed,
                ..replaced
            }
        );
    }

    #[test]
    fn concurrent_adds_from_many_threads_all_land() {
        let dir = TestDir::new();
        let db = Db::open(&dir.path().join("app.sqlite3")).unwrap();
        let threads: Vec<_> = (0..16)
            .map(|i| {
                let db = db.clone();
                std::thread::spawn(move || {
                    block_on(db.add_model(new_model(&format!("D:\\m\\{i}.gguf")))).unwrap()
                })
            })
            .collect();
        for t in threads {
            assert!(matches!(t.join().unwrap(), Added::New(_)));
        }
        assert_eq!(block_on(db.models()).unwrap().len(), 16);
    }

    #[test]
    fn a_database_from_a_newer_version_is_left_alone() {
        let dir = TestDir::new();
        let path = dir.path().join("app.sqlite3");
        drop(Db::open(&path).unwrap());
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", 99)
            .unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(matches!(
            Db::open(&path),
            Err(DbError::NewerSchema { found: 99, .. })
        ));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn a_file_that_is_not_a_database_is_reported_and_kept() {
        let dir = TestDir::new();
        let path = dir.path().join("app.sqlite3");
        let junk = vec![0x5A; 8192];
        std::fs::write(&path, &junk).unwrap();
        assert!(matches!(Db::open(&path), Err(DbError::Damaged { .. })));
        assert_eq!(std::fs::read(&path).unwrap(), junk);
    }

    #[test]
    fn a_schema_1_database_keeps_its_models_when_upgraded() {
        let dir = TestDir::new();
        let path = dir.path().join("app.sqlite3");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(MIGRATIONS[0]).unwrap();
            conn.pragma_update(None, "user_version", 1).unwrap();
            conn.execute(
                "INSERT INTO models (path, ownership, size_bytes, modified_at, header_bytes, \
                 name, added_at) VALUES ('D:/m.gguf', 'imported', 1, 1, 1, 'Old', 1)",
                [],
            )
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        let models = block_on(db.models()).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].new.name, "Old");
        assert!(block_on(db.chats()).unwrap().is_empty());
    }

    #[test]
    fn the_schema_rejects_what_it_should() {
        let dir = TestDir::new();
        let path = dir.path().join("app.sqlite3");
        drop(Db::open(&path).unwrap());
        let conn = Connection::open(&path).unwrap();
        let bad_ownership = conn.execute(
            "INSERT INTO models (path, ownership, size_bytes, modified_at, header_bytes, name, \
             added_at) VALUES ('x', 'borrowed', 1, 1, 1, 'x', 1)",
            [],
        );
        assert!(bad_ownership.is_err());
        let wrong_type = conn.execute(
            "INSERT INTO models (path, ownership, size_bytes, modified_at, header_bytes, name, \
             added_at) VALUES ('x', 'imported', 'big', 1, 1, 'x', 1)",
            [],
        );
        assert!(wrong_type.is_err());
    }
}
