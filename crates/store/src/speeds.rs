//! Speed runs: what Find the fastest settings measured for a model (ADR 0021, schema 13).

use std::future::Future;

use rusqlite::params;

use crate::db::{Db, DbError};

/// Runs kept per model; the oldest go first.
pub const MAX_SPEED_RUNS: usize = 20;

/// One way a model ran in a run, and how fast.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeedTrial {
    pub processor: bool,
    pub helper: bool,
    /// Tokens per second.
    pub write: f64,
    pub read: f64,
    pub first_word_ms: u32,
    /// Bytes the runtime said it used once loaded.
    pub memory: Option<u64>,
    /// Tokens the helper guessed, and how many were kept.
    pub guesses: Option<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpeedRun {
    pub id: i64,
    pub model_id: i64,
    /// The runtime's folder name, such as `b12977-vulkan`: the build and the backend.
    pub runtime: String,
    pub context: u32,
    /// Unix seconds.
    pub ran_at: i64,
    pub trials: Vec<SpeedTrial>,
}

impl Db {
    /// Keeps a run, dropping the model's oldest past [`MAX_SPEED_RUNS`]. A run with no
    /// trial is not kept.
    pub fn add_speed_run(
        &self,
        model_id: i64,
        runtime: &str,
        context: u32,
        trials: Vec<SpeedTrial>,
    ) -> impl Future<Output = Result<Option<SpeedRun>, DbError>> + use<> {
        let runtime: String = runtime.chars().take(100).collect();
        self.call(move |conn| {
            if trials.is_empty() || runtime.is_empty() || context == 0 {
                return Ok(None);
            }
            let tx = conn.transaction()?;
            let ran_at: i64 = tx.query_row(
                "INSERT INTO speed_runs (model_id, runtime, context, ran_at)
                 VALUES (?1, ?2, ?3, unixepoch()) RETURNING ran_at",
                params![model_id, runtime, context],
                |row| row.get(0),
            )?;
            let id = tx.last_insert_rowid();
            for t in &trials {
                tx.execute(
                    "INSERT OR REPLACE INTO speed_trials
                     (run_id, processor, helper, write, read, first_word_ms, memory, guessed, kept)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        id,
                        t.processor,
                        t.helper,
                        t.write,
                        t.read,
                        t.first_word_ms,
                        t.memory.and_then(|m| i64::try_from(m).ok()),
                        t.guesses.map(|g| g.0),
                        t.guesses.map(|g| g.1),
                    ],
                )?;
            }
            tx.execute(
                "DELETE FROM speed_runs WHERE model_id = ?1 AND id NOT IN
                 (SELECT id FROM speed_runs WHERE model_id = ?1
                  ORDER BY ran_at DESC, id DESC LIMIT ?2)",
                params![model_id, MAX_SPEED_RUNS as i64],
            )?;
            tx.commit()?;
            Ok(Some(SpeedRun {
                id,
                model_id,
                runtime,
                context,
                ran_at,
                trials,
            }))
        })
    }

    /// A model's runs, newest first.
    pub fn speed_runs(
        &self,
        model_id: i64,
    ) -> impl Future<Output = Result<Vec<SpeedRun>, DbError>> + use<> {
        self.call(move |conn| {
            let mut runs = {
                let mut stmt = conn.prepare_cached(
                    "SELECT id, runtime, context, ran_at FROM speed_runs WHERE model_id = ?1
                     ORDER BY ran_at DESC, id DESC",
                )?;
                let rows = stmt.query_map([model_id], |row| {
                    Ok(SpeedRun {
                        id: row.get(0)?,
                        model_id,
                        runtime: row.get(1)?,
                        context: row.get(2)?,
                        ran_at: row.get(3)?,
                        trials: Vec::new(),
                    })
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            let mut stmt = conn.prepare_cached(
                "SELECT processor, helper, write, read, first_word_ms, memory, guessed, kept
                 FROM speed_trials WHERE run_id = ?1 ORDER BY helper, processor",
            )?;
            for run in &mut runs {
                let rows = stmt.query_map([run.id], |row| {
                    let memory: Option<i64> = row.get(5)?;
                    let guessed: Option<u32> = row.get(6)?;
                    let kept: Option<u32> = row.get(7)?;
                    Ok(SpeedTrial {
                        processor: row.get(0)?,
                        helper: row.get(1)?,
                        write: row.get(2)?,
                        read: row.get(3)?,
                        first_word_ms: row.get(4)?,
                        memory: memory.and_then(|m| u64::try_from(m).ok()),
                        guesses: guessed.zip(kept),
                    })
                })?;
                run.trials = rows.collect::<Result<Vec<_>, _>>()?;
            }
            Ok(runs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::{TestDir, block_on};
    use crate::{Added, NewModel, Ownership};

    fn model(db: &Db, path: &str) -> i64 {
        let new = NewModel {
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
        let Added::New(model) = block_on(db.add_model(new)).unwrap() else {
            panic!("new model expected");
        };
        model.id
    }

    fn trial(processor: bool, helper: bool, write: f64) -> SpeedTrial {
        SpeedTrial {
            processor,
            helper,
            write,
            read: 100.0,
            first_word_ms: 900,
            memory: Some(9_000_000_000),
            guesses: helper.then_some((300, 200)),
        }
    }

    #[test]
    fn a_run_comes_back_as_it_was_kept() {
        let dir = TestDir::new();
        let db = Db::open(&dir.path().join("app.sqlite3")).unwrap();
        let id = model(&db, "D:/m.gguf");
        let trials = vec![
            trial(false, false, 6.4),
            trial(true, false, 4.1),
            trial(false, true, 9.0),
        ];
        let kept = block_on(db.add_speed_run(id, "b12977-vulkan", 8192, trials))
            .unwrap()
            .unwrap();
        let runs = block_on(db.speed_runs(id)).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].runtime, "b12977-vulkan");
        assert_eq!(runs[0].trials.len(), 3);
        assert!(runs[0].trials.contains(&trial(false, true, 9.0)));
        assert_eq!(runs[0].ran_at, kept.ran_at);
        assert_eq!(
            block_on(db.add_speed_run(id, "b", 8192, vec![])).unwrap(),
            None
        );
    }

    #[test]
    fn only_the_newest_runs_are_kept_and_a_removed_model_takes_its_runs() {
        let dir = TestDir::new();
        let db = Db::open(&dir.path().join("app.sqlite3")).unwrap();
        let (a, b) = (model(&db, "D:/a.gguf"), model(&db, "D:/b.gguf"));
        for n in 0..MAX_SPEED_RUNS + 3 {
            block_on(db.add_speed_run(a, &format!("r{n}"), 4096, vec![trial(false, false, 5.0)]))
                .unwrap();
        }
        block_on(db.add_speed_run(b, "r", 4096, vec![trial(true, false, 3.0)])).unwrap();
        let runs = block_on(db.speed_runs(a)).unwrap();
        assert_eq!(runs.len(), MAX_SPEED_RUNS);
        assert_eq!(runs[0].runtime, format!("r{}", MAX_SPEED_RUNS + 2));
        assert!(runs.iter().all(|r| r.runtime != "r0"));
        block_on(db.remove_model(a)).unwrap();
        assert!(block_on(db.speed_runs(a)).unwrap().is_empty());
        assert_eq!(block_on(db.speed_runs(b)).unwrap().len(), 1);
    }
}
