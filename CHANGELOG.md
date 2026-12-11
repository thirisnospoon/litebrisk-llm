# Changelog

All notable changes are listed here. The project follows
[Semantic Versioning](https://semver.org/).

## Unreleased

Nothing released yet.

### Added

- Light and dark themes. The theme follows Windows by default and changes with it;
  Settings > Appearance sets it to Light or Dark.
- Settings > Storage shows where the data folder is and opens it in File Explorer.
- The data folder can be set with `LITEBRISK_LLM_DATA`. If a moved data folder is missing,
  the app says so instead of starting with an empty one.
- A settings file that cannot be read is kept as `settings.invalid.json`, and the app
  starts with default settings and says so.
- My models lists model files with their name, size, quantization and location. Import a
  `.gguf` file with Import a GGUF file or by dropping it on the window; the file stays
  where it is and is never moved or deleted. Partial or damaged files are refused with the
  reason. A listed file that is gone or has changed size is marked as such.
- Settings > Runtime downloads llama.cpp from GitHub: the build for graphics cards
  (Vulkan, 36.8 MB) when the computer has one, the processor build (24.4 MB) when not. It
  is checked against the hash the app carries and unpacked. The download shows its progress, can
  be cancelled, and resumes where it stopped.
- Settings > Network has Work offline, which stops all network access. The app connects
  only to download something you asked for, and only to GitHub.
- My models shows whether each model fits this computer: Runs well, Runs with reduced
  settings, Will not fit or Unknown, with the reason and the estimated memory for weights,
  context and overhead. The estimate comes from llama.cpp's own planner and needs the
  runtime.
- Models run on the graphics card through Vulkan (AMD, Intel and NVIDIA), and on the
  processor for what does not fit. If the card cannot load a model, it runs on the
  processor and the status bar says so. On a Radeon 680M replies come about 1.7 times as
  fast as on the processor, and long messages are read about 7 times as fast.
- Settings > Models: run models on the graphics card or the processor only; how much
  memory models may use (by default all but 4 GB or a quarter of it, whichever is more);
  and the context length. Automatic takes the longest context that fits that memory, up to
  32K tokens, and every verdict and memory bar is measured against it.
- Chats: talk to a model on this computer. Replies stream in as they are written and show
  their speed; Stop or Esc ends one, and the text so far is kept. A model's thinking, when it
  has any, is kept apart and folds away. Chats are saved as you go; a reply cut off when the
  app closes is marked as such. The runtime starts with the first message and stops after
  30 minutes without one; the chat shows how much memory the model takes. If the runtime
  stops unexpectedly, the chat says so and shows its last log lines.
- Regenerate under the last reply asks the model again. Edit under a message you sent puts
  it back in the message box; sending replaces it and everything after it.
- Instructions for a chat, from the chat menu: a role, a language, how long to answer. The
  model reads them before every message.
- The message box sets how the model answers. Thinking: on or off for Qwen3, low, medium
  or high for gpt-oss, and not shown for models whose thinking cannot be changed. Style:
  Precise, Balanced or Creative.
- The app has its icon in the window, the taskbar and File Explorer.
- With no model yet, the app offers the models that fit this computer, from nine: Qwen3
  0.6B to 32B, Phi-4 mini and gpt-oss 20B, each with what it needs from this computer
  before you download it, and one marked as recommended. Download shows progress, can be
  cancelled and resumes; the file is checked against the hash the app carries. My models
  offers the ones not downloaded yet.
- A downloaded model can be deleted from My models, which removes its file. Imported models
  are only taken off the list; their files stay where they are.
- Replies are shown as Markdown: headings, lists, quotes, tables and code blocks with a
  Copy button. Links in a reply are shown but not opened, and images are not loaded.
- New look: one side panel with New chat (Ctrl+N), My models, the chats and Settings; the
  conversation in a centered column; the model is picked in the message box, with its
  verdict; chat actions are in a menu; a status bar shows the loaded model and downloads.

### Fixed

- The memory estimate left out most of the weights of Q4_K models on the processor
  runtime, so such models looked smaller than they are.
- Starting a second copy of the app on the same data folder shows that it is already
  running instead of opening a second window on the same data.
