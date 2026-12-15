//! Projects: chats kept together under a name, with instructions for all of them and the
//! model new chats in them start on (docs/adr/0006-database.md, schema 10).

use std::future::Future;

use rusqlite::params;

use crate::chats::clean_instructions;
use crate::db::{Db, DbError};

/// The longest project name kept, in characters.
pub const MAX_PROJECT_NAME: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: i64,
    pub name: String,
    /// What the model is told before each chat's own instructions, if anything.
    pub instructions: Option<String>,
    /// The model a new chat in the project starts on; `None` once it was removed.
    pub model_id: Option<i64>,
    pub created_at: i64,
}

const SELECT_PROJECT: &str = "SELECT id, name, instructions, model_id, created_at FROM projects";

/// A name as kept: trimmed, one line, at most [`MAX_PROJECT_NAME`] characters, and never
/// empty.
fn clean_name(name: &str) -> String {
    let one_line: String = name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_PROJECT_NAME)
        .collect();
    if one_line.is_empty() {
        "New project".to_owned()
    } else {
        one_line
    }
}

impl Db {
    /// Every project, by name.
    pub fn projects(&self) -> impl Future<Output = Result<Vec<Project>, DbError>> + use<> {
        self.call(|conn| {
            let mut stmt = conn.prepare_cached(&format!(
                "{SELECT_PROJECT} ORDER BY name COLLATE NOCASE, id"
            ))?;
            let rows = stmt.query_map([], project_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    pub fn create_project(
        &self,
        name: &str,
        model_id: Option<i64>,
    ) -> impl Future<Output = Result<Project, DbError>> + use<> {
        let name = clean_name(name);
        self.call(move |conn| {
            conn.execute(
                "INSERT INTO projects (name, model_id, created_at) VALUES (?1, ?2, unixepoch())",
                params![name, model_id],
            )?;
            let id = conn.last_insert_rowid();
            Ok(conn.query_row(
                &format!("{SELECT_PROJECT} WHERE id = ?1"),
                [id],
                project_row,
            )?)
        })
    }

    /// Renames a project; returns the name as kept.
    pub fn rename_project(
        &self,
        id: i64,
        name: &str,
    ) -> impl Future<Output = Result<String, DbError>> + use<> {
        let name = clean_name(name);
        self.call(move |conn| {
            conn.execute(
                "UPDATE projects SET name = ?2 WHERE id = ?1",
                params![id, name],
            )?;
            Ok(name)
        })
    }

    /// Sets the project's instructions; blank text removes them. Returns them as kept.
    pub fn set_project_instructions(
        &self,
        id: i64,
        instructions: &str,
    ) -> impl Future<Output = Result<Option<String>, DbError>> + use<> {
        let instructions = clean_instructions(instructions);
        self.call(move |conn| {
            conn.execute(
                "UPDATE projects SET instructions = ?2 WHERE id = ?1",
                params![id, instructions],
            )?;
            Ok(instructions)
        })
    }

    pub fn set_project_model(
        &self,
        id: i64,
        model_id: Option<i64>,
    ) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            conn.execute(
                "UPDATE projects SET model_id = ?2 WHERE id = ?1",
                params![id, model_id],
            )?;
            Ok(())
        })
    }

    /// Deletes a project. Its chats stay, out of any project.
    pub fn delete_project(&self, id: i64) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            conn.execute("DELETE FROM projects WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    /// Puts a chat in a project, or takes it out with `None`.
    pub fn set_chat_project(
        &self,
        chat_id: i64,
        project_id: Option<i64>,
    ) -> impl Future<Output = Result<(), DbError>> + use<> {
        self.call(move |conn| {
            conn.execute(
                "UPDATE chats SET project_id = ?2 WHERE id = ?1 AND branch_of IS NULL",
                params![chat_id, project_id],
            )?;
            Ok(())
        })
    }
}

fn project_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        instructions: row.get(2)?,
        model_id: row.get(3)?,
        created_at: row.get(4)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::{TestDir, block_on};

    fn open(dir: &TestDir) -> Db {
        Db::open(&dir.path().join("app.sqlite3")).unwrap()
    }

    #[test]
    fn names_are_one_trimmed_line_and_never_empty() {
        assert_eq!(clean_name("  Work\n notes  "), "Work notes");
        assert_eq!(clean_name(" \t"), "New project");
        assert_eq!(
            clean_name(&"ж".repeat(500)).chars().count(),
            MAX_PROJECT_NAME
        );
    }

    #[test]
    fn a_project_keeps_chats_and_deleting_it_keeps_them() {
        let dir = TestDir::new();
        let db = open(&dir);
        let work = block_on(db.create_project("Work", None)).unwrap();
        let home = block_on(db.create_project("home", None)).unwrap();
        let names: Vec<String> = block_on(db.projects())
            .unwrap()
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names, ["home", "Work"]);

        let chat =
            block_on(db.create_chat_in("c".into(), None, None, None, Some(work.id))).unwrap();
        assert_eq!(chat.project_id, Some(work.id));
        let loose = block_on(db.create_chat("l".into(), None, None)).unwrap();
        block_on(db.set_chat_project(loose.id, Some(home.id))).unwrap();
        block_on(db.set_chat_project(chat.id, None)).unwrap();
        block_on(db.set_chat_project(chat.id, Some(work.id))).unwrap();

        assert_eq!(
            block_on(db.set_project_instructions(work.id, "  Answer briefly. "))
                .unwrap()
                .as_deref(),
            Some("Answer briefly.")
        );
        assert_eq!(
            block_on(db.rename_project(work.id, " Job ")).unwrap(),
            "Job"
        );
        block_on(db.delete_project(work.id)).unwrap();
        let chats = block_on(db.chats()).unwrap();
        assert_eq!(chats.len(), 2);
        assert!(
            chats
                .iter()
                .find(|c| c.id == chat.id)
                .unwrap()
                .project_id
                .is_none()
        );
        assert_eq!(
            chats.iter().find(|c| c.id == loose.id).unwrap().project_id,
            Some(home.id)
        );
    }

    #[test]
    fn a_removed_model_leaves_the_project() {
        let dir = TestDir::new();
        let db = open(&dir);
        let new = crate::models::NewModel {
            path: "D:/m.gguf".into(),
            ownership: crate::models::Ownership::Imported,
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
        let crate::Added::New(model) = block_on(db.add_model(new)).unwrap() else {
            panic!("new model expected");
        };
        let model = model.id;
        let project = block_on(db.create_project("p", Some(model))).unwrap();
        assert_eq!(project.model_id, Some(model));
        block_on(db.remove_model(model)).unwrap();
        assert_eq!(block_on(db.projects()).unwrap()[0].model_id, None);
    }
}
