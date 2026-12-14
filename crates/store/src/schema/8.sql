-- Images attached to messages (docs/adr/0014-images-in-chats.md). The pictures are files in
-- `images\`, named by their content; a row says which message shows which, in what order.
CREATE TABLE attachments (
    id         INTEGER PRIMARY KEY,
    message_id INTEGER NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    position   INTEGER NOT NULL CHECK (position >= 0),
    file       TEXT    NOT NULL CHECK (length(file) = 68),
    width      INTEGER NOT NULL CHECK (width > 0),
    height     INTEGER NOT NULL CHECK (height > 0),
    UNIQUE (message_id, position)
) STRICT;

CREATE INDEX attachments_file ON attachments (file);
