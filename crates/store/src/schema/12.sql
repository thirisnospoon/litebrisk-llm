-- Helper models (docs/adr/0020-helper-models.md, schema 12). `vocab` names the model's
-- tokenizer as read from its header; NULL means not read yet, '' read and not named.
-- `helper` is 'off' when the user turned the model's helper off; NULL is Automatic.
ALTER TABLE models ADD COLUMN vocab TEXT CHECK (length(vocab) <= 400);
ALTER TABLE models ADD COLUMN helper TEXT CHECK (helper IN ('off'));
