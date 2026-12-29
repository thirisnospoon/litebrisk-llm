<p align="center">
  <img src="assets/litebrisk-llm.png" width="96" height="96" alt="Litebrisk LLM logo">
</p>

<h1 align="center">Litebrisk LLM: run AI models on your own Windows PC, offline and free</h1>

<p align="center">
  The easy way to run a local LLM on Windows. Pick a model, click Download, start
  chatting. No account, no subscription, no command line, and nothing you type leaves
  your computer. A free, open-source ChatGPT-style app built on llama.cpp.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-Windows%2011%20x64-blue" alt="Platform: Windows 11 x64">
  <img src="https://img.shields.io/badge/license-GPL--3.0-green" alt="License: GPL-3.0">
  <img src="https://img.shields.io/badge/status-early%20development-orange" alt="Status: early development">
</p>

<p align="center">
  <a href="https://github.com/thirisnospoon/litebrisk-llm/releases/latest">Download</a>
  · <a href="#how-to-run-an-llm-locally-on-windows-in-three-clicks">Three clicks</a>
  · <a href="#will-it-run-on-my-computer">Will it run on my PC</a>
  · <a href="#litebrisk-llm-compared-with-lm-studio-ollama-jan-and-gpt4all">Compared with LM Studio and Ollama</a>
  · <a href="#frequently-asked-questions">FAQ</a>
</p>

![Litebrisk LLM on Windows 11: Qwen3 14B running locally answers with a comparison table and Rust code, its thinking folded away](docs/images/litebrisk-llm.png)

## What is Litebrisk LLM?

Litebrisk LLM is a desktop app that runs large language models (LLMs), the kind of AI
behind ChatGPT, directly on your Windows computer. You download a model once, and from
then on you can chat with it on a plane, in a basement, or during the next internet
outage your provider calls "planned maintenance".

It is made for people who have never heard the words GGUF, quantization or VRAM, and
would like to keep it that way. If you can install a program and click a button, you can
run a local AI model. If you are the person your family calls to fix the printer, you
will also find everything you expect: an OpenAI-compatible API, tool calls, JSON schemas
and a model browser for all of Hugging Face.

> [!WARNING]
> **Litebrisk LLM is in early development.** Version 0.2 works today, and settings and the
> data format may still change. Bug reports are welcome:
> [open an issue](https://github.com/thirisnospoon/litebrisk-llm/issues).

## How to run an LLM locally on Windows in three clicks

1. **Install.** Download `litebrisk-llm-<version>-setup.exe` from the
   [latest release](https://github.com/thirisnospoon/litebrisk-llm/releases/latest) and
   run it. No administrator rights needed.
2. **Pick a model.** The app shows nine good models and marks the one recommended for your
   computer. Click Download.
3. **Type.** That is it. The app fetches the inference engine by itself, checks it, loads
   the model and answers.

There is no step four. We looked.

## Why run AI locally instead of in the cloud?

- **Private.** Your questions, documents and late-night thoughts stay on your disk. Nobody
  trains on them, reads them or sells them, because nobody else ever sees them.
- **Offline.** Once a model is downloaded, the app needs no internet at all. Work offline
  in Settings makes that a promise rather than a habit.
- **Free.** No subscription, no tokens to buy, no "you have reached your limit, come back
  in 4 hours". The only cost is electricity, and your laptop fan's opinion of you.
- **Yours.** Models do not change overnight, get retired or start refusing what they
  answered yesterday. The file on your disk is the model you chose.

## Will it run on my computer?

This is the question Litebrisk LLM answers first, before you download a single gigabyte.
Every model shows a plain verdict:

- **Runs well**
- **Runs with reduced settings**
- **Will not fit**
- **Unknown**

Next to it is a memory bar: how much the model needs against what your computer has,
with one line of plain reason. The estimate comes from llama.cpp's own memory planner, not
from a guess about parameters, and it says it is an estimate. After the model loads, the
same bar shows what was really used.

A rough guide, if you like numbers. The verdict for your own computer is the real answer.

| Your computer | Models to start with |
|---|---|
| 8 GB of memory | Qwen3 0.6B to 4B, Phi-4 mini |
| 16 GB of memory | Qwen3 8B |
| 24 to 32 GB, or a graphics card with 16 GB | Qwen3 14B, gpt-oss 20B |
| 32 GB and up | Qwen3 30B-A3B, 32B |

The app picks the context length and how much goes on the graphics card for you. There
are no layer counts to tune, which is a shame only if tuning layer counts was your hobby.

## Features

### Chat with local AI models

- Replies stream as they are written and render as Markdown: tables, lists, and code
  blocks with colors for about 20 languages and a Copy button.
- Regenerate a reply or edit an earlier message, and keep every version: the arrows under
  a message switch between them.
- Continue a reply that was stopped or cut off, and save a chat as Markdown.
- Type / in the empty message box for prompts you saved.
- When a chat outgrows the model's context, your own earlier messages still go along,
  shortened, so the model remembers the names and numbers you gave it.
- Give a chat its own instructions (a system prompt), or put chats in a project that
  shares instructions and a model.
- The interface speaks English, Russian and Ukrainian, and follows the language of Windows
  unless told otherwise.
- Search all chats with Ctrl+K, by title or by anything said in them.
- Ask about a document: attach or drop a PDF, a Word file or any text file, from a contract to a
  log. Any model can read them, and the file never leaves your computer unless you choose a
  remote server. Scanned pages without text are not supported yet.
- Attach, drop or paste images for models that can see, such as Gemma 3 and Qwen2.5-VL.
- Thinking models such as Qwen3 and gpt-oss think as much as you choose (off, low, medium
  or high), and the thinking folds away under the answer.

### Fast where it matters

- The model starts loading while you type your first message.
- Going back to a long chat, the app loads what the model already read from disk instead
  of making it read the whole conversation again. With Qwen3 0.6B a 3,000-token chat went
  from 3.7 seconds to 0.2.
- Large models write faster with a small helper that guesses the next words, such as Qwen3
  0.6B for Qwen3 14B. The large model checks every guess, so the answers stay its own.
- Find the fastest settings tries a model on your graphics card, on the processor and
  with its helper, and switches to the winner in one click. Integrated graphics sometimes
  lose that race; now you will know.

### Find any GGUF model on Hugging Face

Nine models are built in, and Discover searches all of Hugging Face for the rest:
fine-tunes, coding models, vision models, uncensored and distilled variants. Search as you
type, sort by downloads, trending, likes or newest, filter by size. The list shows the models
that can run on your computer and says what it left out and why. For every file the
app reads only its header, a few megabytes, and tells you whether it fits before you
download the other 18 GB. Models split into several files download as one. Gated models such
as Llama and Gemma download with your Hugging Face token. A `.gguf` file you already have can
be imported, or simply dropped on the window.

### Downloads that behave

Downloads show progress, pause and resume, and a paused one can be deleted. Every file is
pinned to a commit and checked against its SHA-256, so what you run is exactly what you
asked for.

### For developers: a local OpenAI-compatible API

Turn on Settings > Local API and other programs on your computer can use your models:

- `POST /v1/chat/completions` and `GET /v1/models` on `127.0.0.1`, with a key kept in
  Windows Credential Manager.
- Tool calls and structured output: `tools`, `tool_choice` and `response_format` with a
  JSON schema. The model's output is constrained to the schema by llama.cpp's grammar, so
  arguments are valid JSON that matches it, not valid JSON on a good day.
- An `/api/chat`, `/api/generate`, `/api/tags` style listener on port 11434 for editor
  extensions and chat apps that only speak that dialect.
- Web pages cannot reach either of them, and API requests are not saved in your chats.

### Use a bigger computer from a smaller one

Settings > Remote servers adds any server that speaks the OpenAI API, such as llama-server
on the gaming PC in the next room or a hosted service. Its models appear in the chat's
model list, and the model button always says where your words are going.

## AMD, Intel and NVIDIA graphics cards

Litebrisk LLM runs models on the graphics card through llama.cpp's Vulkan backend: AMD
Radeon, Intel Arc, NVIDIA GeForce, and integrated graphics such as the Radeon 680M. On a
680M that means reading long messages about 7 times and writing about 1.7 times as fast as
the processor alone. No graphics card? The processor build works everywhere, just at a
more contemplative pace. CUDA for NVIDIA is available in Settings > Models as an
experiment; it has not been tested on NVIDIA hardware, which the maintainers do not have.

## Light enough to forget it is running

The app around the model is a native Rust program, not a web browser in disguise.

| | Litebrisk LLM | Limit checked in CI |
|---|---|---|
| Program size | 13.7 MB | 20 MB |
| Start to window | 0.36 s | 0.5 s |
| Memory while idle | 22 MB | 80 MB |
| CPU while idle | practically none | 10 M cycles per 10 s |

The memory goes to the model, where it belongs. The model runs in its own process and its
memory is always shown apart from the app's. Method and history:
[docs/budget.md](docs/budget.md).

## Private by design

- No telemetry, no analytics, no accounts, no crash reports sent anywhere. We do not know
  you use the app, which is how it should be.
- The network is used only for something you started: a download from GitHub (llama.cpp)
  or Hugging Face (models), or a remote server you added. Work offline turns it all off.
- Everything lives in one folder, `%USERPROFILE%\Litebrisk LLM`, that you can see,
  measure, back up and move. Models you import stay where they are and are never deleted.
- The inference engine listens only on `127.0.0.1` with a new random key each start, and
  closes with the app whatever happens. Logs never contain your messages or the replies.
- Tokens and keys go to Windows Credential Manager, never into files.

## Litebrisk LLM compared with LM Studio, Ollama, Jan and GPT4All

All of these run local LLMs, and LM Studio and Ollama are far more mature. Litebrisk LLM is
the small, quiet one that answers "will it run?" with llama.cpp's own planner before you
download.

| | Litebrisk LLM | LM Studio | Ollama | Jan | GPT4All |
|---|---|---|---|---|---|
| Interface | Native window | Desktop app (Electron) | Command line, service, desktop app | Desktop app (Tauri) | Desktop app (Qt) |
| Source | GPL-3.0 | Closed | MIT | Apache-2.0 | MIT |
| Engine | llama.cpp | llama.cpp, MLX | Own engine and llama.cpp | llama.cpp | llama.cpp |
| Platforms | Windows | Windows, macOS, Linux | Windows, macOS, Linux | Windows, macOS, Linux | Windows, macOS, Linux |
| Local API | OpenAI-compatible, tools and JSON schemas, off by default | Yes | Yes | Yes | Yes |

If you need macOS, Linux or a large model library today, use one of the others. If you
want a light app that tells you plainly what will run, you are in the right place.

## Supported models

Any model in [GGUF](https://huggingface.co/docs/hub/gguf) format that llama.cpp can load.
The built-in list covers small and large computers:

| Model | Download | Good for |
|---|---|---|
| Qwen3 0.6B, 1.7B, 4B | 610 MB to 2.3 GB | Quick questions on any computer |
| Phi-4 mini | 2.3 GB | Reasoning, maths, long documents |
| Qwen3 8B, 14B | 4.7 and 8.4 GB | Everyday writing and coding |
| gpt-oss 20B | 11.3 GB | Strong reasoning |
| Qwen3 30B-A3B, 32B | 17.3 and 18.4 GB | The best answers, on 32 GB of memory and up |

## Install

Download `litebrisk-llm-<version>-setup.exe` from the
[latest release](https://github.com/thirisnospoon/litebrisk-llm/releases/latest) and run
it. It installs for the current user in `%LOCALAPPDATA%\Programs\Litebrisk LLM` and adds a
shortcut to Start. Uninstall it from Settings > Apps; your models, chats and settings stay
in their folder. Prefer no installer? The release also has a portable zip: unpack it
anywhere and run `litebrisk-llm.exe`.

The files are not code-signed yet, so Windows SmartScreen may look worried. Choose More
info, then Run anyway. To check a file, compare its hash with the release's `SHA256SUMS`:

```powershell
Get-FileHash .\litebrisk-llm-0.4.0-setup.exe
```

Updates are off until you turn on Settings > General > Check for updates. The app then
asks GitHub at most once a day and installs a new version only when you click Update.

## Build from source

You need Windows 11 x64 (Windows 10 is untested) and the Rust toolchain;
`rust-toolchain.toml` pins the version and rustup installs it on the first build.

```powershell
git clone https://github.com/thirisnospoon/litebrisk-llm
cd litebrisk-llm
cargo run --release -p litebrisk-llm
```

The result is `target\release\litebrisk-llm.exe`. On first use the app downloads llama.cpp
(36.8 MB with graphics card support, 24.4 MB for the processor), checks it against the
SHA-256 it carries and unpacks it into the data folder. Set `LITEBRISK_LLM_DATA` to use
another data folder, or put an empty file named `portable` next to the executable to keep
everything beside it.

## Frequently asked questions

**How do I run an LLM locally on Windows without the command line?**
Install Litebrisk LLM, pick a model, click Download, type. The app downloads llama.cpp and
the model, checks both, and opens a chat. No terminal, Python, Docker or deep breathing
exercises.

**Is it a free, offline alternative to ChatGPT?**
It is free, works offline, and your chats never leave your computer. Models that run on a
home PC are smaller than the ones in the cloud, so expect simpler answers from small
models and slower ones from large models. A 14B model on a good laptop is a capable
assistant; a 0.6B model is an enthusiastic intern.

**I am not good with computers. Can I still use it?**
Yes. That is who it is for. The app recommends a model for your computer, says in plain
words whether it will run, and every error message says what happened and what to do.

**How much RAM or VRAM do I need?**
It depends on the model and on how long a conversation it keeps in mind, which is why the
app shows the estimate for your computer before you download. Small models run in a few
gigabytes; 30B models want 24 GB or more. On integrated graphics, system memory and
graphics memory are one pool, and the app shows them as one.

**Does it work on AMD graphics cards?**
Yes. It uses Vulkan, which runs on AMD Radeon and integrated graphics, as well as on Intel
and NVIDIA.

**Can I use GGUF files I already downloaded?**
Yes. Import a `.gguf` file or drop it on the window. It stays where it is and is never
moved or deleted.

**Can I run uncensored or distilled models?**
Yes, if they are in GGUF format. To llama.cpp they are ordinary models. Tick Uncensored in
Discover to find them, or import a file you have.

**What is quantization, and which file should I pick?**
Quantization stores a model's weights with fewer bits so it needs less memory, like a JPEG
for brains. Q4_K_M is a good balance for most people; Q6_K and Q8_0 are closer to the
original and larger. The built-in models are already the right file, and Discover
suggests one file per model.

**Does it send my chats anywhere?**
No. Chats are stored in the data folder on your computer. The only exception is a remote
server you add yourself, and the chat says so on the model button.

**Can other programs use my models?**
Yes. Turn on Settings > Local API for an OpenAI-compatible API on `127.0.0.1` with a key,
including tool calls and JSON-schema output. For programs that only know the `/api/chat`
style and send no key, the same page can also answer on port 11434.

**Is there a macOS or Linux version?**
Not now. The app is built for Windows first.

## Architecture

The UI is one GPUI crate; everything else is a plain Rust library tested without a window.

| Crate | Purpose |
|---|---|
| `litebrisk-llm` | Window, pages, wiring |
| `runtime` | Runtime packages, starting and stopping llama-server, the fit planner, chat streaming, model downloads |
| `hub` | Hugging Face search and file lists, bounded and pinned |
| `gguf` | Reading GGUF headers, bounded and defensive |
| `markdown` | Parsing replies as they stream; only the unfinished tail is parsed again. Coloring code |
| `api` | The local APIs: checks, limits, tools and schemas, and passing requests to the runtime |
| `net` | The one HTTP client: allowed hosts, Work offline, resumable pinned downloads |
| `store` | The data folder, settings and the SQLite database |
| `platform` | Every Windows API call and all `unsafe` |
| `domain` | Types and rules, no I/O |

Design notes are in [docs/architecture.md](docs/architecture.md) and the decisions behind
them in [docs/adr](docs/adr).

## Related

Litebrisk LLM is part of the Litebrisk family of small native tools, next to
[Litebrisk IDE](https://github.com/thirisnospoon/litebrisk-ide), a lightweight Python IDE.

## Contributing

Issues and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for the checks
a change must pass. A bug report helps most with the model, the Windows version, the
graphics card and the steps to reproduce.

Security issues: see [SECURITY.md](SECURITY.md).

## License

Litebrisk LLM is free software under the [GNU General Public License v3.0](LICENSE), with
one additional term allowed by its section 7(b): keep the credit line below (see
[NOTICE](NOTICE)).

Up to 0.2.0 it was MIT OR Apache-2.0. Then I read the fine print, saw that it lets anyone
rename the app, close the source and sell it without a word about where it came from,
clutched my head, and switched to GPLv3. Fork it, change it, even sell it: just keep it
open and keep this line in the About section and the notices:

```
This software is based on Litebrisk LLM developed by Andrii Yelshyn
Original project: https://github.com/thirisnospoon/litebrisk-llm
```

For you as a user nothing changes: the license covers the app itself, not your chats, not
the models and not what you build on its local API. Work, closed projects, anything goes.

Releases up to 0.2.0 stay under MIT OR Apache-2.0, as they were published. Third-party
licenses are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

Models have their own licenses, independent of this one. The app shows each model's
license before you download it. llama.cpp is MIT licensed and downloaded at run time.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in the work by you shall be licensed as above, under GPL-3.0 with the same
additional term.
