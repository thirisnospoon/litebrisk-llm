# Architecture

Two processes: the app, and llama.cpp's `llama-server` doing the inference. The app starts
the server when a model is needed, talks to it over HTTP on the loopback interface and stops
it when the model is unloaded or the app exits. A crash in the server does not take the app
down, and the app's memory can be measured apart from the model's.

A document attached to a chat is read by a third one, the app's executable started again for that
file alone and gone a moment later (ADR 0024).

## Crates

| Crate | Owns | Depends on |
|---|---|---|
| `litebrisk-llm` | The window and the UI. Thin: it wires library crates to views. | everything below, `gpui` |
| `platform` | Windows API calls: process memory and windows, the title bar, the taskbar button, notifications and the shortcut that works in every program (ADR 0029), free disk space, job objects, system memory, graphics adapters, random keys, owner-only files and Credential Manager. All `unsafe` code. | `windows` |
| `domain` | Types and rules with no I/O: memory estimates and the verdicts drawn from them (ADR 0004). | nothing |
| `gguf` | Reading GGUF headers with a limit on every count and length, and the names of models in several files (ADR 0025). No I/O of its own. | `thiserror` |
| `documents` | Documents attached to chats (ADR 0024): the text of text files, PDF and Word files, read in a second process of the app's own executable with a memory and a time limit. Chats written as Word files: only links to the web and to mail addresses act in them. | `markdown`, `platform`, `pdf-extract`, `roxmltree`, `zip` |
| `markdown` | Replies as Markdown: parsed into blocks and styled runs for drawing, the unfinished tail of a streaming reply parsed again as it grows. Code blocks colored by a small lexer per language family, once per block, up to 64 KB. Nothing in a reply acts: links are not followed, images are not fetched. | `pulldown-cmark` |
| `net` | The one HTTP client (ADR 0007): allowed hosts, Work offline, pinned downloads that resume and can be cancelled. Requests to the runtime's server on loopback. Its thread starts with the first request. | `reqwest`, `rustls` |
| `runtime` | llama.cpp runtime packages (ADR 0003): the pinned builds, one or more archives each, installing one into the data folder. The models offered for download and downloading them (ADR 0008). Running its memory planner and planning the longest context within the memory limit (ADR 0004, 0009). Planning a file from its header alone, and the cache of such headers (ADR 0010). Which architectures the pinned build runs (ADR 0025). Starting `llama-server`, telling from its log why it stopped, streaming chat replies from it, fitting a conversation to its context and cancelling replies (ADR 0002). | `domain`, `gguf`, `net`, `platform`, `zip` |
| `hub` | Hugging Face for Discover (ADR 0010): searching for GGUF models, a repository's files at one commit, the start of a file. Every answer capped, every name checked before it reaches a URL or a path. | `gguf`, `net` |
| `store` | The data folder (ADR 0005): where it is, the lock that keeps one copy of the app on it, moving it, `settings.json`, and `app.sqlite3` on its own thread (ADR 0006): models with their own settings, chats and messages. Importing a model file in place. | `gguf`, `rusqlite` |
| `update` | Installing and updating the app (ADR 0011): the signed release manifest, checking for a newer version, the setup's payload, putting a release's files in place and taking them out again. | `net`, `platform`, `ring`, `zip` |
| `api` | The local OpenAI-compatible API (ADR 0012): the listener on 127.0.0.1, the checks every request passes, requests rebuilt for the runtime and its answers passed back. It asks the app for a lease on the runtime; it never starts one. | `net`, `hyper` |
| `setup` | `litebrisk-llm-setup.exe`, the installer and uninstaller: a window of its own and a silent mode. | `gpui`, `platform`, `update` |
| `xtask` | Project tasks: budget, layering, notices, the release files and the update signing key. Not shipped. | `platform`, `update`, `zip` |

Planned, each added with its first real use:

| Crate | Owns |
|---|---|
| `domain`, later | The runtime state machine. |

`cargo xtask layers` enforces the rules:

- only `litebrisk-llm` and `setup`, the two programs with a window, reach GPUI, so library
  crates are tested without a UI; nothing depends on `litebrisk-llm`;
- `domain` depends on nothing in the workspace;
- only `platform` uses the Windows API directly.

## Decisions

The reasoning behind the design is in [adr](adr):

- [0001](adr/0001-ui-stack.md) UI on GPUI, no component library
- [0002](adr/0002-inference-runtime.md) llama-server as a child process, and how it is started
- [0003](adr/0003-runtime-packages.md) Runtime packages: pinned upstream builds, verified
- [0004](adr/0004-memory-fit.md) Memory fit from llama.cpp's own planner, before download
- [0005](adr/0005-data-folder.md) One data folder
- [0006](adr/0006-database.md) One SQLite database, one thread
- [0007](adr/0007-network.md) Network access and offline mode
- [0008](adr/0008-model-downloads.md) Model downloads
- [0009](adr/0009-backends-and-memory-limit.md) Graphics cards, a memory limit and the
  longest context that fits
- [0010](adr/0010-discover.md) Discover: finding models on Hugging Face
- [0011](adr/0011-installer-and-updates.md) The installer and updates
- [0012](adr/0012-local-api.md) The local API
