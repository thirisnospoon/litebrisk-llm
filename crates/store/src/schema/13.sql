-- Speed runs (docs/adr/0021-finding-the-fastest-settings.md, schema 13): what Find the
-- fastest settings measured, so that a later run can be compared with it. Numbers only.
CREATE TABLE speed_runs (
    id       INTEGER PRIMARY KEY,
    model_id INTEGER NOT NULL REFERENCES models (id) ON DELETE CASCADE,
    runtime  TEXT    NOT NULL CHECK (length(runtime) BETWEEN 1 AND 100),
    context  INTEGER NOT NULL CHECK (context > 0),
    ran_at   INTEGER NOT NULL
) STRICT;

CREATE INDEX speed_runs_by_model ON speed_runs (model_id, ran_at);

CREATE TABLE speed_trials (
    run_id        INTEGER NOT NULL REFERENCES speed_runs (id) ON DELETE CASCADE,
    processor     INTEGER NOT NULL CHECK (processor IN (0, 1)),
    helper        INTEGER NOT NULL CHECK (helper IN (0, 1)),
    write         REAL    NOT NULL CHECK (write > 0),
    read          REAL    NOT NULL CHECK (read > 0),
    first_word_ms INTEGER NOT NULL CHECK (first_word_ms >= 0),
    memory        INTEGER CHECK (memory >= 0),
    guessed       INTEGER CHECK (guessed >= 0),
    kept          INTEGER CHECK (kept >= 0),
    PRIMARY KEY (run_id, processor, helper)
) STRICT;
