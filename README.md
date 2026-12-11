<p align="center">
  <img src="assets/litebrisk-llm.png" width="96" height="96" alt="Litebrisk LLM logo">
</p>

<h1 align="center">Litebrisk LLM: run language models on your own Windows computer</h1>

<p align="center">
  A small native app for downloading and chatting with local LLMs, offline, for people
  who want to know whether a model fits before they spend an hour downloading it.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-Windows%2011%20x64-blue" alt="Platform: Windows 11 x64">
  <img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-green" alt="License: MIT or Apache-2.0">
  <img src="https://img.shields.io/badge/status-early%20development-orange" alt="Status: early development">
</p>

<p align="center">
  <a href="#building-from-source">Build from source</a>
  · <a href="#frequently-asked-questions">FAQ</a>
  · <a href="docs/architecture.md">Architecture</a>
  · <a href="CHANGELOG.md">Changelog</a>
</p>

Litebrisk LLM downloads a model, tells you in plain words whether it will run on this
machine, and lets you chat with it. No account, no command line, no cloud. Inference runs
in [llama.cpp](https://github.com/ggml-org/llama.cpp)'s server as a separate process; the
app around it is written in Rust on [GPUI](https://www.gpui.rs/), the GPU-rendered UI
framework behind the Zed editor. The window itself is a 10.6 MB executable that idles at
about 23 MB of memory. The model will use gigabytes. The window around it does not have to.

> [!WARNING]
> **Litebrisk LLM is in early development and there is no release yet.** You can build it
> from source, download one of nine models (or import your own GGUF file), see whether it
> fits and chat with it on the graphics card or the processor. Settings and the data
> format may change between versions.
> Bug reports are welcome: [open an issue](https://github.com/thirisnospoon/litebrisk-llm/issues).

![Litebrisk LLM with a chat open: a reply with a heading, a Python code block and a list](docs/images/litebrisk-llm.png)

## Why Litebrisk LLM?

Running a model locally is easy once you know what Q4_K_M means, how much memory the KV
cache takes at 32K context, and which of the 47 files in a repository is the one you want.
Most people do not, and should not have to.

- **Fit before download.** Every model shows a verdict before you download it: Runs well,
  Runs with reduced settings, Will not fit or Unknown, with one line of reason and the
  memory it needs for weights, context and overhead, shown separately. The estimate comes
  from llama.cpp's own planner, not from a formula we made up.
- **One number to set.** You say how much memory models may use, or keep the default,
  which leaves a quarter of it, and at least 4 GB, to everything else. The app gives each
  model the longest context that fits in that, up to 32K tokens, and runs it on the
  graphics card where it can. No layer counts, no batch sizes, no KV cache arithmetic.
- **Small and quiet.** No Electron, no browser engine, no background service. The runtime
  starts with your first message and stops after 30 minutes without one. While nothing
  happens, the app uses no CPU at all; we measured.
- **One folder.** Models, downloads, the runtime, chats and settings live in
  `%USERPROFILE%\Litebrisk LLM`, a folder you can see, measure, clean and move. Models you
  import stay where they are and are never deleted by the app.
- **Offline and private.** No telemetry, no analytics, no accounts. The network is used
  only for a download you started, and only with GitHub and Hugging Face. Work offline in
  Settings turns it off entirely.

## What it does today

- Offers nine models, from Qwen3 0.6B (0.6 GB) to Qwen3 32B (19.8 GB), with Phi-4 mini and
  gpt-oss 20B between, and recommends one for this computer. Each is pinned to a commit and
  checked against its SHA-256 after download. Downloads show progress, can be cancelled
  and resume where they stopped.
- Imports any GGUF file you already have. Partial or damaged files are refused with the
  reason; a file that disappeared or changed size is marked as such.
- Downloads llama.cpp from its GitHub releases (36.8 MB with Vulkan for graphics cards,
  24.4 MB for the processor alone), checks it against the hash the app carries and unpacks
  only the files it needs.
- Runs models on AMD, Intel and NVIDIA graphics cards through Vulkan, on integrated ones
  too. On a Radeon 680M that reads long messages about 7 times and writes replies about
  1.7 times as fast as the processor. If the card cannot load a model, the model runs on
  the processor and the app says so.
- Settings > Models: graphics card or processor only, the memory models may use, and the
  context length. Every verdict is measured against that memory.
- Chats: replies stream as they are written, rendered as Markdown with headings, lists,
  tables and code blocks with a Copy button. Stop or Esc ends a reply and keeps the text
  so far. A model's thinking folds away. Chats are saved as you go.
- Shows the runtime's memory apart from the app's, because "the app uses 6 GB" and "the
  model uses 6 GB" are different complaints.
- Light and dark themes following Windows, keyboard navigation, and a status bar that only
  shows things that change.

### What it does not do (yet)

- No CUDA. Vulkan covers NVIDIA cards too; CUDA will ship as experimental.
- No model search beyond the nine built-in picks. Browsing Hugging Face is planned.
- No local API for other programs. Planned, and off by default when it arrives.
- No installer and no release builds. Windows 10 is untested.

If you need all of that today, LM Studio and Ollama exist and work well. We will be here
when you want something smaller.

## Performance and memory usage

Measured with `cargo xtask budget` on the release build, Windows 11, Ryzen 7 7735HS,
Radeon 680M, 28 GB RAM, with an empty data folder.

| Metric | Measured | Limit checked in CI |
|---|---|---|
| `litebrisk-llm.exe` size | 10.6 MB | 20 MB |
| Startup, process start to visible window | 0.33 s | 0.5 s |
| App process, idle, private working set | 22.6 MB | 80 MB |
| Idle CPU over 10 s | 0 cycles | 10 M cycles |
| Qwen3 0.6B loaded, runtime process | about 1.1 GB | not checked |

The runtime is reported separately from the app, always. Its memory depends on the model
and the context length, which is exactly what the fit verdict is for.

Details and method: [docs/budget.md](docs/budget.md).

## Building from source

You need Windows 11 x64 and the Rust toolchain; `rust-toolchain.toml` pins the version and
rustup installs it on the first build.

```powershell
git clone https://github.com/thirisnospoon/litebrisk-llm
cd litebrisk-llm
cargo run --release -p litebrisk-llm
```

The first release build takes a few minutes; the result is
`target\release\litebrisk-llm.exe`. The app downloads llama.cpp itself the first time it
needs it.

The data folder defaults to `%USERPROFILE%\Litebrisk LLM`. Set `LITEBRISK_LLM_DATA` to use
another one, or put an empty file named `portable` next to the executable to keep
everything in a `Litebrisk LLM` folder beside it.

Checks and project tasks are described in [CONTRIBUTING.md](CONTRIBUTING.md).

## Architecture

The UI is one GPUI crate; everything else is a plain Rust library tested without a window.
llama-server runs as a child process in a Windows Job Object, so it dies with the app
whatever happens, and listens only on `127.0.0.1` with a random key per start.

| Crate | Purpose |
|---|---|
| `litebrisk-llm` | Window, pages, wiring |
| `runtime` | Runtime packages, starting and stopping llama-server, the fit planner, chat streaming, model downloads |
| `gguf` | Reading GGUF headers, bounded and defensive |
| `markdown` | Parsing replies as they stream; only the unfinished tail is parsed again |
| `net` | The one HTTP client: allowed hosts, Work offline, resumable pinned downloads |
| `store` | The data folder, settings and the SQLite database |
| `platform` | Every Windows API call and all `unsafe` |
| `domain` | Types and rules, no I/O |

Design notes are in [docs/architecture.md](docs/architecture.md) and the decisions behind
them in [docs/adr](docs/adr).

## Frequently asked questions

**What is Litebrisk LLM?**
A native Windows app for running large language models locally: download a model, see
whether it fits, chat with it. Free and open source.

**Does it need an internet connection?**
Only to download a model or the runtime. After that it works fully offline, and Work
offline in Settings makes sure of it.

**Which models does it run?**
Any GGUF model llama.cpp can load. Three Qwen3 models are offered for download; others can
be imported from a file.

**Will a model run on my computer?**
That is the question the app answers before you download anything. The verdict is an
estimate from llama.cpp's planner and is labelled as one; after the model loads, the same
bar shows measured numbers.

**Does it use my GPU?**
Not yet. The first release runs on the processor; Vulkan support is next. Integrated GPUs
that share system memory are treated as one memory pool.

**Does it send my chats anywhere?**
No. Chats are stored in the data folder on your computer. Logs never contain prompts or
replies.

**How is it different from LM Studio or Ollama?**
LM Studio is a full-featured desktop app built on Electron. Ollama is a command-line tool
and service with a large model library. Litebrisk LLM is smaller in every sense: fewer
features, a native window, one folder, and a fit verdict in plain words before you
download. It is also far less mature.

## Related

Litebrisk LLM is part of the Litebrisk family of small native tools, next to
[Litebrisk IDE](https://github.com/thirisnospoon/litebrisk-ide), a lightweight Python IDE.

## Contributing

Issues and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for the checks
a change must pass. Bug reports may be emotional, as long as they include the model, the
Windows version and steps to reproduce.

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
