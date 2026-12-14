# 0005. One data folder

Accepted, 2026-12-09.

## Decision

Everything the app writes lives in one folder, `%USERPROFILE%\Litebrisk LLM` by default:

```
Litebrisk LLM\
  models\<author>\<repo>\<file>.gguf
  downloads\                 partial downloads, same volume as models
  runtimes\<build>-<backend>\
  app.sqlite3                the model list and chats (ADR 0006), with -wal and -shm
  app.lock                   held while the app runs, so one copy uses the folder
  images\                    images attached to messages, with thumbnails (ADR 0014)
  readings\                  saved readings of long chats, capped at 2 GiB (ADR 0019)
  cache\                     Hugging Face responses, capped at 50 MB
  logs\                      rotated, capped at 10 MB
  settings.json
```

The only thing outside it is a one-line file, `%LOCALAPPDATA%\Litebrisk LLM\location`,
holding the folder's path when the user moved it. With a file named `portable` next to the
executable, the folder sits next to the executable and nothing is written elsewhere.

The folder is found in this order: the `LITEBRISK_LLM_DATA` environment variable (a full
path, for development and tests), the `portable` marker, the pointer, then
`%USERPROFILE%\Litebrisk LLM`. A pointer to a folder that is not there, for example on a
drive that is unplugged, stops the app with that message; it never starts over in a new
empty folder.

`settings.json` is written atomically (a temporary file in the same folder, flushed, then
renamed over the old one). A file that cannot be read is renamed to
`settings.invalid.json` and the defaults are used, with a notice in the window, so the
next save does not destroy what the user had. Keys the app does not know are kept on save.

A Storage view shows each part with its size and what cleaning it does. Moving the folder
to another drive copies it, checks the copy, switches the pointer and then deletes the old
folder:

1. The user picks a folder; the data folder becomes `Litebrisk LLM` inside it, which must
   be new or empty and outside the current one. The space it needs is checked first. A
   download, an install, an update download or a reply in progress stops the move before
   it starts.
2. The model is unloaded, the local API closes, and the window shows only the move, so
   nothing writes to the old folder meanwhile.
3. Every file but the lock and the database is copied and then read back and compared
   byte for byte. Links are refused, not followed: the old folder is deleted later, and a
   link could lead out of it. The database is copied by SQLite, and `settings.json` is
   written from memory.
4. A note `moved-from` with the old path goes into the new folder, then the pointer is
   written atomically (or removed, when the new folder is the default one).
5. The app starts again from the new folder and closes. The new copy waits for the old
   one to end, then deletes from the old folder each file that has a copy of the same
   size, the old database and lock, and the folders left empty. Anything else stays, and
   the app says how many files stayed and where.

A move is offered only for the default folder and one moved before: a folder set by
`LITEBRISK_LLM_DATA` or a portable copy moves with them.

Models the user imports in place stay where they are. The app lists them apart and never
deletes them.

## Why

The user should be able to see what the app stores, clean it and move it, without hunting
through AppData, Temp and the registry. The user profile root is visible in Explorer and,
unlike Documents and Desktop, is not synced by OneDrive by default; nobody wants 20 GB of
models uploaded.

## Rejected

- One container file: llama-server maps model files from disk, models are deleted one by
  one, and a damaged 50 GB container loses everything.
- `%LOCALAPPDATA%`: hidden from most users, which is the problem this solves.
- Documents: often synced to OneDrive.

## Failure modes

- The folder is on a drive that is gone: the app says which path it expected and offers to
  pick another location or create a new folder. It never silently creates an empty one in
  the default place.
- A move is interrupted or cancelled: the pointer changes only after the copy is complete
  and checked, so the old folder stays in use, and the partial copy (in a folder that was
  new or empty) is deleted. A crash after the switch leaves the note, and the next start
  finishes the deletion.
- Disk full during a download: the download pauses with a message; space is checked before
  it starts.
- Two copies of the app: the second one finds the database locked and says that the app is
  already running.
