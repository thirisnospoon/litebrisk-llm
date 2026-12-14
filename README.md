<p align="center">
  <img src="assets/litebrisk-llm.png" width="96" height="96" alt="Litebrisk LLM logo">
</p>

<h1 align="center">Litebrisk LLM: run local LLMs on Windows, offline</h1>

<p align="center">
  A free, open-source desktop app for running large language models on your own PC.
  Download a GGUF model such as Qwen3, gpt-oss or Phi-4, see whether it fits your memory
  before you download it, and chat with it offline on an AMD, Intel or NVIDIA graphics card
  or on the processor. Built on llama.cpp, written in Rust.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-Windows%2011%20x64-blue" alt="Platform: Windows 11 x64">
  <img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-green" alt="License: MIT or Apache-2.0">
  <img src="https://img.shields.io/badge/status-early%20development-orange" alt="Status: early development">
</p>

<p align="center">
  <a href="#install-and-build">Install</a>
  · <a href="#which-models-run-on-my-pc">Which models run on my PC</a>
  · <a href="#litebrisk-llm-compared-with-lm-studio-ollama-jan-and-gpt4all">Compared with LM Studio and Ollama</a>
  · <a href="#frequently-asked-questions">FAQ</a>
  · <a href="CHANGELOG.md">Changelog</a>
</p>

Litebrisk LLM is a local AI chat app for Windows: a private, offline alternative to
cloud chatbots that runs open-weight models on your own hardware. Nothing you type leaves
the computer, there is no account, and once a model is downloaded it works without an
internet connection. Inference runs in [llama.cpp](https://github.com/ggml-org/llama.cpp)'s
`llama-server`; the app around it is a native Rust program on
[GPUI](https://www.gpui.rs/), the GPU-rendered UI framework behind the Zed editor. It is a
13 MB executable that idles at about 24 MB of memory, so the memory goes to the model.

> [!WARNING]
> **Litebrisk LLM is in early development.** Version 0.2 works today: find a GGUF model on
> Hugging Face or import your own file, see whether it fits, and chat with it. Settings and
> the data format may still change.
> Bug reports are welcome: [open an issue](https://github.com/thirisnospoon/litebrisk-llm/issues).

![Litebrisk LLM on Windows 11: Qwen3 14B running locally answers with a comparison table and Rust code, its thinking folded away](docs/images/litebrisk-llm.png)

## Run large language models locally on Windows

- **Chat with local models.** Replies stream as they are written and render as Markdown,
  with tables and code blocks you can copy. Regenerate a reply, edit an earlier message,
  give a chat its own instructions (a system prompt), and stop a reply with Esc. Chats are
  saved on your disk as you go.
- **Versions and projects.** Regenerate and Edit keep what they replace, so you can go
  back to an earlier answer. Projects group chats under shared instructions and a model.
  Search chats (Ctrl+K) finds any chat by what was said in it.
- **Images.** Models that read images, such as Gemma 3 and Qwen2.5-VL, take pictures you
  attach, drop or paste.
- **Thinking models.** For reasoning models such as Qwen3 and gpt-oss you choose how much
  the model thinks before it answers: off, low, medium or high. The thinking folds away
  under the reply.
- **Fast first reply.** The model starts loading while you type your first message, and
  stays loaded for 30 minutes after the last one, then frees the memory. Going back to a
  long chat, the model loads what it already read from disk instead of reading the whole
  conversation again.
- **Models on other computers.** Add a server that speaks the OpenAI API, such as
  llama-server on a stronger machine on your network, and pick its models in any chat.
  The model button always says where a chat runs.
- **Your names for models.** Rename a model to something you will recognise; its real name
  stays visible next to it.
- **Downloads you control.** Model downloads show progress, pause and resume, and can be
  cancelled with the partial file deleted. Every file is pinned to a commit and checked
  against its SHA-256.

## Which models run on my PC?

This is the question the app answers first. Every model shows a verdict before you
download it: **Runs well**, **Runs with reduced settings**, **Will not fit** or
**Unknown**, with a bar of the memory it needs against what your computer has. Hover the
bar for the split between weights, context (the KV cache) and overhead.

The estimate comes from llama.cpp's own memory planner, not from a rule of thumb about
parameters and quantization, and it is labelled as an estimate. Once a model has written
replies on your computer, its card also shows the speed it reached there, in tokens per
second, and Measure speed shows whether this model runs faster on the graphics card or
the processor.

You set one number, the memory models may use, or keep the default. The app gives each
model the longest context that fits, up to 32K tokens, and puts as much of it on the
graphics card as fits. There are no layer counts or batch sizes to tune.

## Supported models

Any model in [GGUF](https://huggingface.co/docs/hub/gguf) format that llama.cpp can load.
The app offers nine to download, picked to cover small and large computers:

| Model | Download | Good for |
|---|---|---|
| Qwen3 0.6B, 1.7B, 4B | 610 MB to 2.3 GB | Quick questions on any computer |
| Phi-4 mini | 2.3 GB | Reasoning, maths, long documents |
| Qwen3 8B, 14B | 4.7 and 8.4 GB | Everyday writing and coding |
| gpt-oss 20B | 11.3 GB | Strong reasoning |
| Qwen3 30B-A3B, 32B | 17.3 and 18.4 GB | The best answers, on 32 GB of memory and up |

Discover searches Hugging Face for any other GGUF model: fine-tunes, distilled and
uncensored variants, coding and vision models. Sort by downloads, trending or likes,
filter by size and kind, and open a model to see every file with its quantization, size
and license. Before you download a file, the app reads only its header, a few megabytes,
and asks llama.cpp's planner whether it fits. A GGUF file you already have can be
imported from disk.

## GPU support: AMD, Intel and NVIDIA through Vulkan

Litebrisk LLM runs models on the graphics card through llama.cpp's Vulkan backend, which
works on AMD Radeon, Intel Arc and NVIDIA GeForce cards and on integrated graphics such as
the Radeon 680M. On a Radeon 680M that reads long messages about 7 times and writes
replies about 1.7 times as fast as the processor alone. If a model does not fit the card,
the app runs it on the processor and says so. Computers without a suitable graphics card
get a processor-only build. On NVIDIA cards, CUDA can be turned on in Settings > Models; it
is experimental, since it has not been tested on NVIDIA hardware by the maintainers.

## Private and offline

- No telemetry, no analytics, no accounts, no crash reports sent anywhere.
- The network is used only for a download you started, and only with GitHub (for
  llama.cpp) and Hugging Face (for models), or with a remote server you added yourself.
  Work offline in Settings turns it off completely.
- Everything lives in one folder, `%USERPROFILE%\Litebrisk LLM`: models, the runtime,
  chats and settings. You can see, measure, back up and move it. Models you import stay
  where they are and are never deleted by the app.
- llama-server listens only on `127.0.0.1` with a random key for each start, and runs in a
  Windows job object, so it closes with the app whatever happens. Logs never contain your
  messages or the model's replies.

## Litebrisk LLM compared with LM Studio, Ollama, Jan and GPT4All

All of these run local LLMs, and LM Studio and Ollama are far more mature. Litebrisk LLM is
the small one, and the one that answers "will it run?" with llama.cpp's own planner before
you download.

| | Litebrisk LLM | LM Studio | Ollama | Jan | GPT4All |
|---|---|---|---|---|---|
| Interface | Native window | Desktop app (Electron) | Command line, service, desktop app | Desktop app (Tauri) | Desktop app (Qt) |
| Source | MIT or Apache-2.0 | Closed | MIT | Apache-2.0 | MIT |
| Engine | llama.cpp | llama.cpp, MLX | Own engine and llama.cpp | llama.cpp | llama.cpp |
| Platforms | Windows | Windows, macOS, Linux | Windows, macOS, Linux | Windows, macOS, Linux | Windows, macOS, Linux |
| Local API for other programs | OpenAI-compatible, with tools and JSON schemas, off by default | Yes | Yes | Yes | Yes |

If you need other platforms or a large model library today, use one of the others.
Litebrisk LLM is for people who want a quiet, light app that tells them plainly what will
run.

## Performance

Measured with `cargo xtask budget` on the release build, Windows 11, Ryzen 7 7735HS,
Radeon 680M, 28 GB RAM, with an empty data folder.

| Metric | Measured | Limit checked in CI |
|---|---|---|
| `litebrisk-llm.exe` size | 13.1 MB | 20 MB |
| Startup, process start to visible window | 0.28 s | 0.5 s |
| App process, idle, private working set | 24.0 MB | 80 MB |
| Idle CPU over 10 s | 0.8 M cycles | 10 M cycles |

The model runs in its own process and its memory is always shown apart from the app's.
Method and history: [docs/budget.md](docs/budget.md).

## Install and build

Download `litebrisk-llm-<version>-setup.exe` from the
[latest release](https://github.com/thirisnospoon/litebrisk-llm/releases/latest) and run
it. It installs for the current user in `%LOCALAPPDATA%\Programs\Litebrisk LLM`, without
administrator rights, and adds a shortcut to Start. Uninstall it from Settings > Apps;
your models, chats and settings stay in their folder. If you prefer no setup, the
release also has a portable zip: unpack it anywhere and run `litebrisk-llm.exe`.

The files are not code-signed yet, so Windows SmartScreen may warn about the setup; choose
More info, then Run anyway. To check a file, compare its hash with the release's
`SHA256SUMS`:

```powershell
Get-FileHash .\litebrisk-llm-0.2.0-setup.exe
```

Updates are off until you turn on Settings > Updates > Check for updates. The app then
asks GitHub once a day at most and installs a new version only when you choose Update.

To build from source you need Windows 11 x64 (Windows 10 is untested) and the Rust
toolchain; `rust-toolchain.toml` pins the version and rustup installs it on the first
build.

```powershell
git clone https://github.com/thirisnospoon/litebrisk-llm
cd litebrisk-llm
cargo run --release -p litebrisk-llm
```

The result is `target\release\litebrisk-llm.exe`. On first use the app downloads
llama.cpp (36.8 MB with graphics card support, 24.4 MB for the processor), checks it
against the SHA-256 it carries and unpacks it into the data folder.

The data folder defaults to `%USERPROFILE%\Litebrisk LLM`. Set `LITEBRISK_LLM_DATA` to use
another one, or put an empty file named `portable` next to the executable to keep
everything in a `Litebrisk LLM` folder beside it.

## Frequently asked questions

**How do I run an LLM locally on Windows without the command line?**
Install Litebrisk LLM, open it, and pick a model from the list or find one in Discover. It
shows whether the model fits your computer, downloads it and llama.cpp, and opens a chat. No terminal, Python or
Docker is involved.

**Is it a free, offline alternative to ChatGPT?**
It is free and works offline, and your chats never leave your computer. Open models that
run on a home PC are smaller than the models behind cloud chatbots, so expect simpler
answers from small models and slower ones from large models.

**How much RAM or VRAM do I need?**
It depends on the model and on how long a conversation it keeps in mind, which is why the
app shows the estimate for your computer before you download anything. Small models run in
a few gigabytes; 30B models want 24 GB or more. On integrated graphics, system memory and
graphics memory are one pool and are shown as one.

**Does it work on AMD graphics cards?**
Yes. It uses Vulkan, which runs on AMD Radeon cards and integrated graphics, as well as on
Intel and NVIDIA.

**Can I use GGUF files I already downloaded?**
Yes. Import a `.gguf` file or drop it on the window. The file stays where it is and is
never moved or deleted.

**Can I run uncensored or distilled models?**
Yes, if they are in GGUF format. To llama.cpp they are ordinary models. Tick Uncensored
in Discover to find them on Hugging Face, or import a file you have.

**What is quantization, and which file should I pick?**
Quantization stores a model's weights with fewer bits so it needs less memory. Q4_K_M is a
good balance for most people; Q6_K and Q8_0 are closer to the original and larger. The
built-in models are already the right file. In Discover the app suggests one file of each
model, Q4_K_M where there is one, and the verdict tells you whether it fits.

**Does it send my chats anywhere?**
No. Chats are stored in the data folder on your computer and are not sent anywhere.

**Can other programs use my models?**
Yes. Turn on Settings > Local API: it serves an OpenAI-compatible API on `127.0.0.1` with
a key, so tools that speak to OpenAI can use a model on this computer instead. Tool calls
and structured output (`tools`, `response_format` with a JSON schema) are supported, and
the model's output is constrained to the schema. For programs that only know the
`/api/chat` style and send no key, the same page can also answer on port 11434. API
requests are not saved in your chats.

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

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option. Third-party licenses are in
[THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

Models have their own licenses, independent of this one. The app shows each model's
license before you download it. llama.cpp is MIT licensed and downloaded at run time.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
