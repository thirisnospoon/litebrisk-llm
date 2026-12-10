-- The model list (docs/adr/0006-database.md).
CREATE TABLE models (
    id             INTEGER PRIMARY KEY,
    path           TEXT    NOT NULL UNIQUE COLLATE NOCASE,
    ownership      TEXT    NOT NULL CHECK (ownership IN ('imported', 'managed')),
    size_bytes     INTEGER NOT NULL CHECK (size_bytes >= 0),
    modified_at    INTEGER NOT NULL,
    header_bytes   INTEGER NOT NULL CHECK (header_bytes >= 0),
    name           TEXT    NOT NULL,
    architecture   TEXT,
    size_label     TEXT,
    file_type      TEXT,
    context_length INTEGER CHECK (context_length > 0),
    added_at       INTEGER NOT NULL
) STRICT;
