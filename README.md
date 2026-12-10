<img src="assets/litebrisk-llm.png" alt="" width="96" align="right">

# Litebrisk LLM

Run large language models on your own Windows computer: pick a model that fits your
hardware, download it and chat with it, offline, without accounts or a command line.

A native app written in Rust on [GPUI](https://www.gpui.rs/), with
[llama.cpp](https://github.com/ggml-org/llama.cpp) doing the inference in a separate
process.

> [!WARNING]
> Early development. You can import a GGUF model file, see whether it fits and chat with
> it; downloading models comes next. The plan is in
> [docs/architecture.md](docs/architecture.md) and the decisions behind it in
> [docs/adr](docs/adr).

## Goals

- The app stays small. The model may use gigabytes; the window around it should not. Limits
  are in [docs/budget.md](docs/budget.md) and checked on every change.
- Before you download a model you see whether it will run on this machine and how much
  memory it will take, on the GPU and in RAM.
- Models, downloads, runtimes and chats live in one folder you can see, clean and move.
- Nothing leaves the computer except the model and runtime downloads you start.

## Building

Windows 11 x64 (Windows 10 22H2 is untested), with the Rust toolchain pinned in `rust-toolchain.toml` (rustup
installs it on the first build).

```
cargo build --release
```

The binary is `target\release\litebrisk-llm.exe`. Checks and project tasks are described in
[CONTRIBUTING.md](CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option. Third-party licenses are in
[THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

Models have their own licenses, independent of this one. The app shows each model's
license before you download it.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
