-- What a model runs with when it differs from the app's settings; NULL follows them
-- (docs/adr/0006-database.md). A context of 0 is Automatic.
ALTER TABLE models ADD COLUMN context_tokens INTEGER CHECK (context_tokens >= 0);
ALTER TABLE models ADD COLUMN run_on TEXT CHECK (run_on IN ('auto', 'processor'));
