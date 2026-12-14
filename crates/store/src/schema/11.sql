-- Remote servers (docs/adr/0016-remote-servers.md, schema 11): OpenAI-compatible servers
-- the user added and the models they list. Keys are in Credential Manager, never here.
CREATE TABLE remote_servers (
    id         INTEGER PRIMARY KEY,
    name       TEXT    NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    base_url   TEXT    NOT NULL CHECK (length(base_url) BETWEEN 1 AND 2000),
    has_key    INTEGER NOT NULL CHECK (has_key IN (0, 1)),
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE remote_models (
    id        INTEGER PRIMARY KEY,
    server_id INTEGER NOT NULL REFERENCES remote_servers (id) ON DELETE CASCADE,
    model     TEXT    NOT NULL CHECK (length(model) BETWEEN 1 AND 800),
    UNIQUE (server_id, model)
) STRICT;

-- A chat runs on a local model or a remote one; a removed remote model leaves it on none.
ALTER TABLE chats ADD COLUMN remote_model_id INTEGER REFERENCES remote_models (id) ON DELETE SET NULL;
