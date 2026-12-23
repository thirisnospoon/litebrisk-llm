-- Saved prompts (docs/adr/0006-database.md, schema 15): texts the user puts into the message
-- box by typing `/`.
CREATE TABLE prompts (
    id         INTEGER PRIMARY KEY,
    text       TEXT    NOT NULL CHECK (length(text) > 0),
    created_at INTEGER NOT NULL
) STRICT;
