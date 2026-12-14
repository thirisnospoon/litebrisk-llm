# 0019. Saved readings of long chats

Accepted, 2026-12-14.

## Decision

Before a model answers, it reads the whole conversation into its cache (the KV cache). On
this machine's graphics card a 14B model reads about 300 tokens a second, so going back to
an 8,000-token chat costs close to half a minute before the first word, every time: the
runtime has one slot (ADR 0002), and opening another chat, an API request, measuring
speed, the idle stop or closing the app all replace or drop it. llama.cpp can write a
slot's cache to a file and read it back in about a second.

The app keeps that file for long chats:

- The runtime starts with `--slot-save-path <data>\readings\`. Nothing else in the folder
  is reachable through it: the runtime takes only a bare file name.
- After a reply in the chat finishes, if the conversation took at least 2,048 tokens of
  context, the app asks the runtime to save slot 0 as `c<chat id>-m<model id>.bin`, unless
  it saved this chat in this session and the chat has not grown by a quarter since. A file
  is large (about 115 KB a token for Qwen3 0.6B, 160 KB for Qwen3 14B), so writing it after
  every reply would wear the disk; an older file is still correct, the runtime reads the
  part it lacks. A shorter chat reads again in a few seconds and is not worth the disk.
- Before a reply, if the slot does not already hold this chat on this model and the file
  exists, the app asks the runtime to restore it. The runtime then reuses whatever the
  restored cache shares with the conversation as sent and reads only the rest, so an
  edited, regenerated or trimmed chat is still correct, just less of a saving.
- The app remembers which chat the slot holds and forgets it whenever anything else uses
  the slot (the local APIs, measuring speed) or the runtime stops.

Limits and cleanup:

- The folder is capped at 2 GiB. After each save, the oldest files go until the rest fit;
  a single file larger than the cap is not kept.
- A chat's files go when the chat is deleted, a model's when the model is removed, and at
  start, files of chats or models no longer listed. Files with any other name are left
  alone: the app did not write them.
- A file the runtime refuses to restore (another runtime version, another context layout,
  a damaged file) is deleted and the reply goes on, reading the conversation as before.
- Settings > Storage shows the folder's size, says what it is for, and has Clear.

Models that read images are left out for now: saving a slot that holds images has not
been tested with the pinned runtime.

Saving and restoring follow the slot's order: while a reading is being saved, the next
chat reply and local API requests wait for it, or the slot could already hold their
conversation when the runtime writes it. A restore that the runtime refuses with 400
deletes the file; a timeout or a broken connection leaves it.

Chat and model ids are reused after the newest one is deleted, so a file is restored only
if it was written after its chat was created and its model added; an older one is deleted.

The data folder layout (ADR 0005) gains `readings\`. Saved readings hold what the model
read, which is the conversation itself in another form: they are treated like the chats
in `app.sqlite3`, kept in the data folder only and deleted with the chat.

## Rejected

- Saving every chat. Most chats are short and re-read in seconds; the cap would churn on
  files nobody needs.
- Several slots (`--parallel` above 1) so that recent chats stay in memory. Each slot
  reserves its share of context memory up front, which on a 28 GB shared-memory machine
  costs more than the disk.
- Saving before the reply instead of after. The file would miss the reply the model just
  wrote, which is the start of the next question's context.
- A cap in the settings. One number with Clear next to it is enough until someone needs
  more; 2 GiB holds an 8,000-token chat of a 14B model or several shorter ones.

## Failure modes

- Disk full or the folder not writable: the save fails and the chat is not affected; the
  next visit reads the conversation as before.
- The app closes during a save: the runtime dies with it (job object, ADR 0002), the file
  may be partial; restoring it fails, it is deleted, the reply reads the chat as before.
- The runtime is busy saving when the next message is sent: the request waits behind the
  save, a second or two.
- Restore is slower than reading (a slow disk, a tiny model): it costs a little time once;
  the 2,048-token floor keeps this to chats where reading is the larger cost. Measured
  here with Qwen3 0.6B: reading 3,020 tokens took 3.7 s, restoring them 0.2 s.
- A chat too long for the context is trimmed from the start (the divider in the chat);
  its saved reading then shares nothing with what is sent, so trimming deletes it.
- Models whose templates rewrite earlier replies (Qwen3 drops the thinking of past
  turns) match the saved reading only up to the last reply; every turn before it is still
  reused.
- A chat deleted while its reading is being saved: the file is written after the chat's
  files were removed and goes at the next start.

## Threat model

The file names come from integer ids only; the runtime refuses names with path parts.
The files are written and read only by the runtime the app started, from the app's own
data folder; something that can replace them can replace the runtime itself, so they
add no new boundary. They contain the conversation in the model's internal form, so
they never leave the data folder, are not logged, and are deleted with their chat.
