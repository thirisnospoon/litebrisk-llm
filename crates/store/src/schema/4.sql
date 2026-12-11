-- A name the user gave a model, shown instead of the file's own (docs/adr/0006-database.md).
ALTER TABLE models ADD COLUMN label TEXT;
