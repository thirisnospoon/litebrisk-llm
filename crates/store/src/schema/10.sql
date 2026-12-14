-- Projects (docs/adr/0006-database.md, schema 10): chats kept together, with instructions
-- sent before each chat's own and a model new chats in it start on.
CREATE TABLE projects (
    id           INTEGER PRIMARY KEY,
    name         TEXT    NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    instructions TEXT,
    model_id     INTEGER REFERENCES models (id) ON DELETE SET NULL,
    created_at   INTEGER NOT NULL
) STRICT;

-- Deleting a project keeps its chats, out of any project.
ALTER TABLE chats ADD COLUMN project_id INTEGER REFERENCES projects (id) ON DELETE SET NULL;

CREATE INDEX chats_by_project ON chats (project_id) WHERE project_id IS NOT NULL;
