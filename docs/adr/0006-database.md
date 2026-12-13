# 0006. One SQLite database, one thread

Accepted, 2026-12-09.

## Decision

The model list, chats and generation records live in `app.sqlite3` in the data folder
(ADR 0005). Model files and settings stay outside it.

- `rusqlite` with SQLite bundled, so the version is the same on every machine.
- One connection, owned by one thread. Every read and write goes to that thread as a job;
  the UI thread awaits the answer and never touches the database itself.
- WAL journal, `synchronous = NORMAL`, `foreign_keys = ON`, a 5 s busy timeout. A crash
  of the app loses nothing that was committed; a power cut can lose the last few
  transactions but never corrupts the file.
- Tables are `STRICT`. Times are UTC Unix seconds. Paths are stored as text and must be
  valid Unicode; a path that is not is refused when it is added.
- Schema versions are counted in `PRAGMA user_version`. Each migration runs in one
  transaction together with the version bump. A database from a newer version of the app
  is not opened, and the app says so, rather than being changed by code that does not know
  its schema.

One copy of the app uses a data folder at a time. At start it opens `app.lock` in the
folder with no sharing; Windows releases it when the process ends, however it ends. A
second copy finds the file locked and says that the app is already running.

### Schema 1

As `crates/store/src/schema/1.sql` creates it:

```sql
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
```

`path` compares without case, as Windows does, so one file is listed once. Sizes and
times are checked to fit a signed 64-bit integer on the way in. `imported` files stay
where the user keeps them; the app never deletes or moves them, and removing one removes
only the row. `managed` files are the ones the app downloaded into `models\`.

### Schema 2

`crates/store/src/schema/2.sql` adds chats and their messages:

```sql
CREATE TABLE chats (
    id         INTEGER PRIMARY KEY,
    title      TEXT    NOT NULL,
    model_id   INTEGER REFERENCES models (id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE messages (
    id                INTEGER PRIMARY KEY,
    chat_id           INTEGER NOT NULL REFERENCES chats (id) ON DELETE CASCADE,
    seq               INTEGER NOT NULL CHECK (seq >= 0),
    role              TEXT    NOT NULL CHECK (role IN ('system', 'user', 'assistant')),
    content           TEXT    NOT NULL,
    reasoning         TEXT,
    status            TEXT    NOT NULL
                      CHECK (status IN ('done', 'streaming', 'cancelled', 'failed', 'interrupted')),
    tokens_per_second REAL    CHECK (tokens_per_second >= 0),
    created_at        INTEGER NOT NULL,
    UNIQUE (chat_id, seq)
) STRICT;
```

A chat outlives the model it ran on: removing the model leaves the chat with no model, and
the user picks another. Deleting a chat deletes its messages. `reasoning` holds the model's
thinking when the runtime keeps it apart from the answer; it is shown, never sent back to
the model. A reply is saved as `streaming` when it starts and every 2 seconds while it
streams; since only one copy of the app opens the folder, a `streaming` row found when the
database opens was cut off, and it becomes `interrupted`.

### Schema 3

`crates/store/src/schema/3.sql` adds two columns:

```sql
ALTER TABLE chats ADD COLUMN instructions TEXT;
ALTER TABLE models ADD COLUMN thinking TEXT CHECK (thinking IN ('none', 'switch', 'levels'));
```

`instructions` is what the model reads before every message of a chat, sent as a system
message first in the history. It is trimmed, at most 16 KB, and blank means none.

`thinking` records what the model's chat template lets a request set: `switch` when the
template reads `enable_thinking` (Qwen3), `levels` when it reads `reasoning_effort`
(gpt-oss), `none` otherwise. It is read from the header when a model is added. Rows from
schema 2 have NULL, and the app reads their headers once on start and fills it in; a file
that cannot be read stays NULL and the request leaves thinking to the template.

### Schema 4

`crates/store/src/schema/4.sql` adds `models.label`, a name the user gave the model. It
is one line, trimmed, at most 64 characters; blank or equal to the model's own name means
none, stored as NULL. The model's own name (`models.name`, from the header) is not
changed and is still shown next to the label.

Regenerating a reply or editing a message deletes the messages from that point on and
writes new ones; `seq` continues from the last kept message.

### Schema 5

`crates/store/src/schema/5.sql` adds two columns.

- `messages.model_id`: the model that wrote a reply, set when the reply finishes. My
  models shows a model's speed on this computer as the average of its last 20 finished
  replies. It is NULL for replies written before this version and after the model is
  removed.
- `chats.context_from`: the `seq` of the first message the model is sent, once older ones
  no longer fit its context; NULL sends all of them. The app sets it when it trims a
  conversation and keeps it between sends, so what the model reads starts the same way
  each time and the runtime can reuse its work. Deleting messages from that point or
  before it, to regenerate or edit, sets it back to NULL in the same transaction.

### Schema 6

`crates/store/src/schema/6.sql` adds what a model runs with when it should differ from
Settings > Models: `models.context_tokens` (0 for Automatic) and `models.run_on` (`auto` or
`processor`). NULL follows the app's settings. A `run_on` value a later version writes and
this one does not know also follows them.

A move of the data folder (ADR 0005) copies the database with `VACUUM INTO`, on the writer
thread, so the copy is consistent; the models inside the old folder are then listed at
their place in the new one, in one transaction on the copy.

## Why

A chat history is many small rows written as they arrive and read in pages. SQLite does
that in one file, with transactions, with no server, and is what the spec asks for. A
single thread with one connection makes write order obvious and keeps "two writers on the
database" from happening inside the app; the lock file keeps it from happening between
two copies of it.

## Rejected

- SQLx or another async driver: a second way of doing async, and more code, for a
  database with one user.
- JSON files per chat: no transactions, and a crash mid-write needs our own recovery.
- A connection pool: concurrent readers buy nothing at this size and bring back the
  question of who writes when.
- Storing the GGUF metadata as one JSON column: the list sorts and filters on these
  fields, and only a few are needed.

## Failure modes

- The file is locked by another copy: the app shows that it is already running and
  closes; nothing is written.
- The database is corrupt or from a newer version: the app shows the error and does not
  touch the file. Recovery from a copy is a later decision.
- A migration fails: its transaction rolls back and the database stays at the old version.
- The disk is full or a write fails: the operation reports an error to the view that asked
  for it; earlier data is intact.
- An imported file is moved or deleted outside the app: the list shows "File not found"
  for it and offers to remove it.

## Threat model

GGUF headers are hostile input (ADR 0004); only the bounded, parsed fields reach the
database, always through bound parameters, never through string-built SQL. The database
holds chat text, which is private: it is never logged, and it stays in the data folder.
