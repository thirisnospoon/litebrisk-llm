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

### Schema 7

`crates/store/src/schema/7.sql` adds `message_search`, an FTS5 index of
`messages.content` for Search chats. It is an external-content table: it stores the index,
not a second copy of the text, and three triggers keep it in step with inserts, deletes
and content updates, so no code path can forget it. The migration builds it from the
messages already there. The tokenizer is `unicode61` with diacritics removed, which folds
case for Cyrillic and other scripts as well as Latin. Thinking text is not indexed.

A search quotes each word, so nothing typed is read as FTS syntax, and treats the last
word as a prefix. Titles are matched in Rust on the lowered text. One entry per chat, at
most 50, from at most 500 index hits. A reply being written is re-indexed with each save,
every two seconds.

Rejected: `LIKE '%word%'` over the messages, which reads every message for every key, and
a contentless index, which cannot produce the snippet shown under each result.

### Schema 8

`crates/store/src/schema/8.sql` adds `attachments`: the images a message carries, by file
name in `images\`, position and size in pixels, deleted with the message (ADR 0014). The
pictures themselves are files, not blobs.

### Schema 9

`crates/store/src/schema/9.sql` keeps branches. Answering again or rewriting a message no
longer deletes the messages it replaces: they move, by `chat_id`, to a chat row that is
not listed, with `branch_of` the chat and `branch_at` the `seq` of the first of them. The
messages keep their ids, so their attachments and their place in the search index stay
as they are; search lists only what a chat shows. A branch made inside messages that are
later set aside moves with them, so the tree is kept however deep it gets. Switching to a
branch is one transaction: the shown messages from `branch_at` on are set aside as a
branch, the chosen branch's messages and branches move back, and its empty row goes.
Messages that say nothing (a reply that failed before its first word) are deleted, not
kept. Deleting a chat deletes its branches through `ON DELETE CASCADE`.

The ways at one place are ordered by the id of their first message, which is the order
they were written in.

Rejected: a `parent_id` on every message, with the shown path as a walk from a stored
leaf. It is the general form, but every read of a chat, the context trim and search
would have to walk the tree; keeping the shown path as plain `seq` order leaves all of
them as they are.

### Schema 10

`crates/store/src/schema/10.sql` adds `projects`: a name, instructions and the model new
chats in it start on, and `chats.project_id`. A project's instructions are sent before
the chat's own, as one system message, so the runtime sees what it saw before. Deleting a
project sets `project_id` to NULL: its chats stay, in no project; deleting chats is a
separate choice the user makes per chat. A removed model leaves the projects that named it
through `ON DELETE SET NULL`, as it leaves chats.

### Schema 11

`crates/store/src/schema/11.sql` adds `remote_servers` (a name, the checked base URL and
whether a key is kept in Credential Manager; never the key), `remote_models` (the ids a
server listed, unique per server) and `chats.remote_model_id`. A chat on a remote model
has `model_id` NULL, so nothing treats it as a file on this computer. Refreshing a
server's list keeps the rows of models still listed, so their chats stay on them; a model
that is gone, or a removed server, leaves its chats with no model through
`ON DELETE SET NULL`. Replies from a remote model are saved with no `model_id`, so they
do not count in the speeds shown for local models (ADR 0016).

### Schema 12

`crates/store/src/schema/12.sql` adds two columns to `models` for helper models
(ADR 0020): `vocab`, what names the model's tokenizer as read from its header (NULL for a
row listed before this schema, read again at start; empty when the header names none),
and `helper`, `'off'` when the user turned the model's helper off, NULL for Automatic.

### Schema 13

`crates/store/src/schema/13.sql` adds `speed_runs` and `speed_trials` for Find the fastest
settings (ADR 0021): per run the model, the runtime folder name, the context and the time,
and per way it ran (processor or not, helper or not) the speeds, the time to the first
token, the memory and the helper's guesses. Numbers only. At most 20 runs per model; a
model's runs go with it.

### Schema 14

`crates/store/src/schema/14.sql` adds `chats.pinned`: 1 lists the chat above the projects and
the other chats, whichever project it is in.

### Schema 15

`crates/store/src/schema/15.sql` adds `prompts`: texts the user saved to put into the message
box by typing `/`. They belong to no chat, and are cut like a chat's instructions. A prompt has
no name of its own; the list shows its first line.

### Schema 16

`crates/store/src/schema/16.sql` adds `documents`: the name, the pages and the text of each
document attached to a message (ADR 0024). They go with their message, move with it into a
branch, and are copied when the message is edited. A chat is listed with the names and lengths
only; the texts are read when the chat is sent.

### Schema 17

`crates/store/src/schema/17.sql` adds `starred_at` to `messages`: when the user starred a reply
(ADR 0028), and a partial index over the starred ones. The star moves with its message into a
branch and back.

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
