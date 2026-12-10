-- Chats and their messages (docs/adr/0006-database.md).
CREATE TABLE chats (
    id         INTEGER PRIMARY KEY,
    title      TEXT    NOT NULL,
    -- The model the chat runs on; a chat outlives a model removed from the list.
    model_id   INTEGER REFERENCES models (id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE INDEX chats_by_update ON chats (updated_at DESC);
CREATE INDEX chats_by_model ON chats (model_id);

CREATE TABLE messages (
    id                INTEGER PRIMARY KEY,
    chat_id           INTEGER NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
    seq               INTEGER NOT NULL CHECK (seq >= 0),
    role              TEXT    NOT NULL CHECK (role IN ('system', 'user', 'assistant')),
    content           TEXT    NOT NULL,
    -- The model's thinking, when the runtime kept it apart from the answer.
    reasoning         TEXT,
    status            TEXT    NOT NULL
                      CHECK (status IN ('done', 'streaming', 'cancelled', 'failed', 'interrupted')),
    tokens_per_second REAL    CHECK (tokens_per_second >= 0),
    created_at        INTEGER NOT NULL,
    UNIQUE (chat_id, seq)
) STRICT;
