-- Pinned chats (docs/adr/0006-database.md, schema 14): listed above the projects and the
-- other chats.
ALTER TABLE chats ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1));
