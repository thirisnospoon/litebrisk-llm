-- Instructions the model follows in a chat, and what a model's chat template lets the app
-- set about its thinking (docs/adr/0006-database.md).
ALTER TABLE chats ADD COLUMN instructions TEXT;
-- NULL until the file's header has been read for it.
ALTER TABLE models ADD COLUMN thinking TEXT CHECK (thinking IN ('none', 'switch', 'levels'));
