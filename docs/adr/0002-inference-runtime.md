# 0002. llama-server as a child process

Accepted, 2026-12-09.

## Decision

Inference runs in llama.cpp's `llama-server.exe`, started by the app when a model is first
needed and stopped when the model is unloaded, after the idle timeout (30 minutes by
default) or when the app exits. The app talks to it over HTTP on `127.0.0.1`.

The app starts it like this:

- The environment is cleared. llama-server reads every option from a `LLAMA_ARG_*`
  variable, so an inherited environment could turn on any feature. Only `SystemRoot` and a
  `PATH` that holds the runtime folder are set.
- Flags are explicit: `--host 127.0.0.1`, a free port the app picked, `--api-key-file`,
  `--no-webui`, `--cors-origins localhost`, `--no-cors-credentials`, `--parallel 1`,
  `-lv 4`, the model and the context. GPU layers join them with the GPU runtimes. Nothing
  else. Log level 4 is the lowest that reports buffer sizes; it adds about 30 lines per
  reply and none per token. Level 5 logs each request with the conversation in it, so a
  test fails on any other level.
- Never passed: `--tools`, `--agent`, `--mcp-*`, `--ui-mcp-proxy`, `--connect`,
  `--log-prompts-dir`. A test lists the arguments the app builds and fails on any of these.
- The API key is 32 random bytes from the system's generator, new for every start, written
  to `server.key` in the data folder and deleted once the server answers. The file is
  created new (never over an existing one) with a protected access list that has one entry,
  full access for its owner, so it inherits nothing from the folder. The key is not on the
  command line, which every process of the user can read.
- The server's log goes to a pipe the app reads. The last 20 lines, without color codes,
  stay in memory to explain a crash and are shown only then. They can contain fragments of
  a request, so they are never written to disk. The app also reads from it the size of
  every buffer the model is loaded into (weights, KV cache, compute), by device.
- The process is created suspended and without a console, put into a job object with
  `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, then resumed. If the app dies in any way, Windows
  ends the server with it.
- The app kills only the process it started, by handle, never by name: the user may run
  other copies of llama-server.

A conversation is fitted to the context by the app, not the server. Context shift stays
off (the default), so the server refuses a prompt that does not fit with
`exceed_context_size_error` instead of quietly dropping its first tokens, the instructions
among them. Before each reply the app lays the conversation out with `/apply-template`,
counts it with `/tokenize`, and leaves room for the reply: 2,048 tokens, or the thinking
budget and 2,048, or 8,192 for unbounded thinking, at most half the context. If it does not
fit, the oldest turns are dropped until it takes about 60% of the room, starting at a
message of the user; the point is kept in the chat (ADR 0006), so the prompt starts the
same way at every send and the server keeps reusing its cache. One trim makes the server
read the whole conversation again; dropping a turn per message would make it do so every
time. The user's own messages from the dropped turns still go along,
shortened (ADR 0023). Earlier thinking is never sent back: it is shown, not part of the conversation.

Every request asks for `return_progress`, so the chat can show how far the server has read
a long conversation, and the final `timings` give the context the chat now takes.

The server says nothing about how far a load is. While it starts, the app compares the bytes
Windows has counted as read by the process with the size of the files it loads and shows the
percentage. On the processor the file is mapped into memory and nothing is counted, so no
percentage is shown.

## Why

- A crash in the runtime (a driver fault, a bad model file) does not take the app down. The
  app shows what happened and offers to start it again.
- The model's memory is reported apart from the app's, honestly: as the buffers llama.cpp
  allocated, not the server's working set. Windows trims the working set under memory
  pressure and leaves out memory the graphics driver holds, so with Qwen3 14B on a Radeon
  680M it fell from 8.4 GB to 49 MB while the buffers, 13.6 GB, matched the GPU memory
  Task Manager counts for the process (13.8 GB).
- llama.cpp ships tested Windows builds for CPU, Vulkan and CUDA. Using them as they are
  avoids building and shipping a GPU toolchain with the app.

Measured with build b12977 on the reference laptop, Qwen3-0.6B Q8_0, context 4096:

| | CPU | Vulkan (Radeon 680M) |
|---|---|---|
| Ready after start | 0.89 s | 1.94 s |
| First streamed token | 0.11 s | 0.37 s |
| Slot free after the client disconnects | 0.05 s | 0.03 s |
| Decode | 49 tok/s | 72 tok/s |
| Process stopped after terminate | 0.12 s | 0.06 s |

`/health` answers without the key; every other route returns 401 without it. `/` returns
404 with `--no-webui`. `/tools` returns 403.

## Rejected

- Linking llama.cpp into the app: a crash or a driver hang takes the UI with it, memory
  cannot be told apart, and the binary carries every backend.
- Ollama or another daemon: a second app to install, its own model store outside the data
  folder, and a service running when the app is closed.

## Failure modes

- The server exits or crashes: the app sees the process end, marks the model as stopped
  and shows the exit code and the last lines of the server log. No automatic restart loop.
- The server does not answer within 60 s of start, or a request stalls: the app kills it
  and says so. Loading a large model from a slow disk can take longer; the limit grows with
  the file size.
- The port is taken between picking and binding: the server exits, the app retries once
  with another port.
- The user cancels a reply: the app closes the HTTP stream; llama-server stops generating
  for that slot (measured above). The next reply starts within 0.2 s.
- The user cancels while the model loads: the app ends the process.
- A reply sends nothing for 5 minutes: the request fails. Reading a long prompt on a slow
  processor can take minutes before the first token, so the limit is generous.
- The model is removed from the list while the server runs it: the reply is cancelled and
  the server stopped. While a reply streams, the chat's model cannot be changed; another
  model starts only with the next message, after the old server is stopped.
- Counting the conversation fails: it is sent as it is. If it does not fit, the server
  refuses it and the chat says the conversation no longer fits the context.
- A single message is too long for the context with room for a reply: it is saved but not
  sent, and the chat says so.
- The model repeats the same text: the app checks the end of the reply every 256 bytes for
  one piece, up to 400 bytes long, repeated over at least 1,200 bytes, and stops the reply
  if it finds one. A reply asked to repeat something that much is stopped too.
- A reply is cut off by a crash of the app or the computer: it is saved every 2 seconds
  while it streams, and found marked as streaming at the next start it is marked as cut
  off. It is never sent again on its own.

## Threat model

- Other users on the same machine: the server listens on loopback only and needs the key.
- Web pages in a browser can send requests to localhost. They do not have the key, and the
  CORS flags above make the server refuse a request that carries another site's `Origin`
  (403) and allow no origin in a preflight. Without those flags llama-server echoes any
  origin back and allows credentials; checked against b12977.
- Other processes of the same user can read the app's memory anyway; the key does not
  protect against them and is not meant to.
- A hostile model file: llama.cpp parses it in the server process, which runs with the
  user's rights and no more. A crash there is a failed load, not a failed app.
