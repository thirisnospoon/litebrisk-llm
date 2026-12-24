-- Documents attached to messages (docs/adr/0024-documents-in-chats.md): the text read from
-- each file when it was attached. The file itself is not kept.
CREATE TABLE documents (
    id         INTEGER PRIMARY KEY,
    message_id INTEGER NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    position   INTEGER NOT NULL CHECK (position >= 0),
    name       TEXT    NOT NULL CHECK (name <> ''),
    pages      INTEGER CHECK (pages > 0),
    text       TEXT    NOT NULL CHECK (text <> ''),
    UNIQUE (message_id, position)
) STRICT;
