# Changelog

All notable changes are listed here. The project follows
[Semantic Versioning](https://semver.org/).

## Unreleased

### Added

- Large models write faster with a helper: a small model with the same tokenizer, such
  as Qwen3 0.6B for Qwen3 14B, guesses the next words and the large model checks them.
  The answers are the large model's own. The app picks the helper from the models you
  have, plans its memory with the large model's (the context is never shortened for it)
  and starts without it if it cannot load. My models shows "Writes faster with ..." on
  the model; its settings turn the helper off, and offer Qwen3 0.6B (610 MB) for larger
  Qwen3 models that have none. Models that read images run without one.
- Measure speed is now Find the fastest settings: it tries the model on the graphics
  card, on the processor and with its helper, times three short chat replies each way,
  and shows writing and reading speed, the time to the first word and the memory used.
  When another way writes at least 10% faster than the model's settings, one button
  switches to it. Runs are kept, up to 20 per model, with the llama.cpp build, so a new
  runtime or driver can be compared with the last run.

### Fixed

- A model loaded on the processor only showed far too little memory in use after loading
  (1.7 GB for Qwen3 14B, which takes about 10 GB): pieces of the mapped file past the 64th
  were not counted.
- Turning on Work offline now stops a remote reply being written, instead of letting it
  finish.
- The local APIs also answer on `::1`, so programs that look up `localhost` and try IPv6
  first, such as those built on Node.js, reach them.

## 0.2.0 - 2026-12-14

### Added

- Settings > Local API can also answer on port 11434 in the `/api/chat`, `/api/generate`,
  `/api/tags` and `/api/show` style, for editor extensions and chat apps that only know
  that style and send no key. Off until you turn it on; any program on this computer can
  then use your models through it, web pages cannot. Images are refused there, and it
  cannot download or delete models.
- Both local APIs accept tools and structured output: `tools`, `tool_choice` and
  `response_format` (JSON or a JSON schema) on `/v1/chat/completions`, `tools` and
  `format` on port 11434, with tool calls and tool results in the conversation. The
  runtime constrains what the model writes to the schema, so tool arguments and
  structured answers are valid JSON that matches it. The app passes tool calls to the
  program that asked; it never runs tools itself.
- Going back to a long chat no longer means waiting while the model reads the whole
  conversation again. After a reply in a chat over 2,048 tokens the app saves what the
  model read to the `readings` folder and loads it back before the next reply, also after
  a restart. At most 2 GB is kept, the oldest going first; Settings > Storage shows the
  size and clears it. Readings are deleted with their chat or model. Models that read
  images are not saved this way.
- Settings > Remote servers adds a server that speaks the OpenAI API, such as llama-server
  or LM Studio on another computer, or a hosted service. Its models appear in each chat's
  model list under the server's name and the host messages are sent to, and the model
  button says where a chat runs. Plain http is accepted only to an IP address on your own
  network. Keys are kept in Windows Credential Manager and sent only to their server;
  Work offline stops remote chats too. Images are not sent to remote models.
- Settings > Local API serves your models to other programs on this computer through an
  OpenAI-compatible API: `GET /v1/models` and `POST /v1/chat/completions`, streamed or not.
  It is off until you turn it on, listens on `127.0.0.1` only (port 12345 by default), and
  needs the key shown there, which is kept in Windows Credential Manager. Requests from
  web pages are refused. A request for another model loads it, unless a reply is being
  written; the chat likewise does not switch models while the API is answering. API
  requests are not saved in your chats.
- Report a problem, in Settings > About and on the banner when a model fails, opens a
  GitHub issue with this computer's Windows version, processor, graphics card and driver,
  memory, llama.cpp build and the model's details filled in. You see all of it before
  anything is sent; paths and your user name are removed, and chats are never included.
- CUDA for NVIDIA cards, experimental. Settings > Models offers it when Windows lists an
  NVIDIA card; it downloads llama.cpp's CUDA 13 build and NVIDIA's CUDA libraries (661 MB)
  and needs driver 580 or newer and a GeForce 16, RTX 20 or newer card. It has not been
  tested on NVIDIA hardware by the maintainers. Turning it off goes back to Vulkan.
- Each model can set its own context length and run on the processor only, from the
  settings button on its row in My models. The row shows what it sets, and its verdict and
  memory bar follow it.
- Settings > Storage moves the data folder to another folder or drive. It copies
  everything, checks the copy byte for byte, starts again from the new folder and then
  deletes the old one. Cancelling, or a crash before the switch, leaves the old folder in
  use.
- Gated models such as Llama and Gemma can be downloaded with a Hugging Face access token,
  added in Settings > Network. The token is checked with Hugging Face, kept in Windows
  Credential Manager and sent only to huggingface.co. Without one the app works as before.
- Images in chats, for models that read them, such as Gemma 3, Qwen2.5-VL and SmolVLM.
  Attach up to 8 images with the button in the message box, by dropping files on the chat
  or by pasting. Discover downloads a model's image file (mmproj) with it, My models marks
  such models Reads images, and its size counts in the memory estimate. Images are scaled
  to 1,536 px, stored without their metadata in `images\` in the data folder, and deleted
  with their chat.
- Measure speed, in a model's settings in My models, loads it on the graphics card and on
  the processor and shows how fast each reads and writes. When the other one writes
  faster here, one click sets the model to run on it. Integrated graphics are sometimes
  slower than the processor; this shows whether they are on this computer.
- Projects keep chats together under a name, in the chat list. A project has
  instructions sent before each chat's own and a model its new chats start on. A chat's
  menu moves it into a project, a new one or out. Deleting a project keeps its chats.
- Regenerate and Edit keep what they replace. Under a message answered again or
  rewritten, the arrows beside "2 / 3" show the other versions, each with the
  conversation that followed it.
- Search chats, above the chat list (Ctrl+K), finds chats by their title or by what was
  said in them, with the matching words shown. Opening a result scrolls to the message
  that matched. The search runs on this computer against an index in the database.
- Code in replies is colored: keywords, strings, comments and numbers, for Rust, Python,
  JavaScript and TypeScript, C and C++, C#, Java, Kotlin, Go, Swift, PHP, Ruby, shell,
  PowerShell, SQL, JSON, YAML, TOML, CSS and HTML.

### Changed

- Discover searches as you type, once typing pauses. It can sort by newest, filters sizes
  up to 4B and 4B to 8B separately, and remembers the order and filters. Show more loads
  up to 200 results, and the list says how many the size filter hides. Each result shows
  when it was last updated and whether it needs a Hugging Face account, and repositories
  you already downloaded from are marked.
- Model sizes in Discover come from the repository's name where it gives one. Hugging
  Face's own count sometimes covers only the image projector, which put 27B models under
  small ones.
- Discover no longer offers importance matrices, embedding models or rerankers, which
  cannot chat.
- When a model fails to load, the chat says why, from llama.cpp's log: not enough memory
  (with a button to use a 4K context for that model), a damaged or incomplete file, a kind
  of model this llama.cpp does not run, or a missing library (with a button to install
  llama.cpp again, or to turn CUDA off).

## 0.1.0 - 2026-12-13

The first release.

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
- The app downloads llama.cpp from GitHub when it is first needed, with the first model or
  from the chat: the build for graphics cards (Vulkan, 36.8 MB) when the computer has one,
  the processor build (24.4 MB) when not. It is checked against the hash the app carries
  and unpacked. The download shows its progress, can be cancelled, and resumes where it
  stopped.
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
- The message box sets how the model answers. Thinking: off, low, medium or high for
  Qwen3, where low and medium end the thinking after about 1,000 and 4,000 tokens and the
  model then answers; low, medium or high for gpt-oss; not shown for models whose thinking
  cannot be changed. Style: Precise, Balanced or Creative.
- The app has its icon in the window, the taskbar and File Explorer.
- With no model yet, the app offers the models that fit this computer, from nine: Qwen3
  0.6B to 32B, Phi-4 mini and gpt-oss 20B, each with what it needs from this computer
  before you download it, and one marked as recommended. Download shows progress and can
  be paused and resumed later, or cancelled, which deletes what was downloaded; the file
  is checked against the hash the app carries. My models offers the ones not downloaded
  yet.
- The chat's model starts loading as soon as you start typing, so it is ready, or nearly,
  when you send. If nothing is sent it unloads after the same 30 minutes as after a reply.
- A model can be given a name of your own with the pencil next to it in My models. The
  model's own name is shown beside it, and in the model menu; hovering over the model
  in the message box shows its own name, size and file.
- A downloaded model can be deleted from My models, which removes its file. Imported models
  are only taken off the list; their files stay where they are.
- Discover, in the side panel, searches Hugging Face for GGUF models: by name, sorted by
  downloads, trending or likes, filtered by size (up to 8B, 9B to 20B, over 20B) and by
  kind (uncensored, coding, reasoning, reads images, roleplay). Models that do not answer
  in text, such as image and speech models, are left out. With nothing searched it starts
  with three of the built-in models picked for this computer.
- Opening a model in Discover lists its files with quantization and size, the license,
  and whether it needs a Hugging Face account. The suggested file, Q4_K_M where there is
  one, comes first with its verdict; Will it fit? gets the verdict for any other. The app
  reads only the file's header for this, a few megabytes, keeps it in the cache folder
  (50 MB at most) and asks llama.cpp's planner, so the verdict means the same as for a
  file on disk. Download pins the file to the commit and checks its SHA-256, pauses and
  resumes like the built-in models, and puts it in `models\<author>\<repo>\`.
- My models has Find more models, which opens Discover, in place of the list of built-in
  models.
- A chat that outgrows the model's context keeps going: the oldest messages are no longer
  sent to the model, many at once so it can keep reusing what it already read, and a line
  in the chat shows where the model's view starts. The instructions are always sent. A
  message too long for the context on its own is refused with the reason. The message box
  shows how much of the context the chat takes, such as "3.2K of 32K tokens".
- While the model reads a long conversation before it answers, the reply shows how far it
  has got.
- A reply in which the model keeps writing the same text over and over is stopped, with a
  note to regenerate it or try a larger model.
- Thinking runs at a temperature of at least 0.6 whatever the style, as Qwen3 recommends;
  colder thinking goes round in circles.
- Replies are shown as Markdown: headings, lists, quotes, tables and code blocks with a
  Copy button. Links in a reply are shown but not opened, and images are not loaded.
- New look: one side panel with New chat (Ctrl+N), My models, the chats and Settings; the
  conversation in a centered column; the model is picked in the message box, with its
  verdict; chat actions are in a menu; a status bar shows the loaded model and downloads.
  The memory it gives for the loaded model is what llama.cpp allocated for it; with a
  graphics card that has memory of its own, the card's share is given apart.
- A setup, `litebrisk-llm-<version>-setup.exe`, installs the app for the current user in
  `%LOCALAPPDATA%\Programs\Litebrisk LLM` without administrator rights, with a shortcut in
  Start and optionally on the desktop. It updates an installed copy in place. Uninstall from
  Settings > Apps removes the program and its shortcuts and leaves models, chats and
  settings in their folder, saying where it is. `--silent` installs or uninstalls without
  a window.
- Settings > Updates: Check for updates, off until you turn it on, asks github.com once a
  day at most, when the app starts, whether there is a newer version; Check now asks at
  once. A newer version is shown in the status bar. Update downloads it, checks it against
  the release's signed list of files and installs it; Restart now starts the new version.
  Skip this version stops the app offering it. Nothing is checked while Work offline is
  on.

### Fixed

- The end of a long reply, and the Copy and Regenerate buttons under it, were hidden under
  the message box.
- Menus in a chat close when you click outside them or press Esc, and open above the
  message box instead of over it.
- The memory estimate left out most of the weights of Q4_K models on the processor
  runtime, so such models looked smaller than they are.
- Starting a second copy of the app on the same data folder shows that it is already
  running instead of opening a second window on the same data.
