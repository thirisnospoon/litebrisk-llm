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
- Settings > Runtime downloads llama.cpp (24.4 MB, from GitHub), checks it against the
  hash the app carries and unpacks the files it needs. The download shows its progress, can
  be cancelled, and resumes where it stopped.
- Settings > Network has Work offline, which stops all network access. The app connects
  only to download something you asked for, and only to GitHub.
- My models shows whether each model fits this computer: Runs well, Runs with reduced
  settings, Will not fit or Unknown, with the reason and the estimated memory for weights,
  context and overhead. The estimate comes from llama.cpp's own planner and needs the
  runtime.
- Chats: talk to a model on this computer. Replies stream in as they are written and show
  their speed; Stop or Esc ends one, and the text so far is kept. A model's thinking, when it
  has any, is kept apart and folds away. Chats are saved as you go; a reply cut off when the
  app closes is marked as such. The runtime starts with the first message and stops after
  30 minutes without one; the chat shows how much memory the model takes. If the runtime
  stops unexpectedly, the chat says so and shows its last log lines.
- The app has its icon in the window, the taskbar and File Explorer.
- With no model yet, the app offers three to download: Qwen3 1.7B, 4B and 8B, each with
  what it needs from this computer before you download it. Download shows progress, can be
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
