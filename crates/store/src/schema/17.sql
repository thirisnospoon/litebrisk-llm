-- Starred replies (docs/adr/0028-starred-replies.md): when a reply was starred, NULL when it
-- is not.
ALTER TABLE messages ADD COLUMN starred_at INTEGER;

CREATE INDEX messages_starred ON messages (starred_at) WHERE starred_at IS NOT NULL;
