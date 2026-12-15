# 0012. The local API

Accepted, 2026-12-13.

## Decision

Other programs on this computer can use the models through an OpenAI-compatible API that the
app serves on the loopback address. It is off until the user turns it on in Settings > Local
API, and it lives in its own crate, `api`.

### What it serves

- `GET /v1/models`: the models in My models whose files are present.
- `POST /v1/chat/completions`: text messages, streamed (`"stream": true`) or not. Accepted
  fields: `model`, `messages`, `stream`, `stream_options.include_usage`, `temperature`,
  `top_p`, `max_tokens`, `max_completion_tokens`, `stop`, `seed`, `presence_penalty`,
  `frequency_penalty`, and since ADR 0018 tools and `response_format`. Unknown fields are
  ignored. Images and audio are refused with 400 and a message that says so, because a
  client that silently loses them gives wrong answers.
- Nothing else. Every other path is 404; there is no web page, no embeddings endpoint and
  no way to reach the runtime's own endpoints (slots, props, metrics) through it.
- A second, keyless style on port 11434 is ADR 0017.

The app builds the request it sends to `llama-server` from those fields, so a caller cannot
pass runtime options the app did not choose. Each line of the runtime's answer is parsed,
its `model` set to the id the caller used, and written again; a line that is not JSON ends
the answer with an error event.

A model's id is its file name without `.gguf`, in lower case; when two files share a name,
the later one gets `-2`, `-3` and so on. A request without `model`, or with an empty one,
uses the loaded model, or else the first model in My models that will likely run.

### One runtime, shared with the chat

The app runs one model at a time (ADR 0002), and the API uses the same runtime as the chat.
The UI still owns its lifecycle: the API asks the UI for a lease on a model and gets back
the runtime's port and key, or a refusal.

- The model the caller asked for is loaded: lease granted.
- No model is loaded, or another one is loaded and nothing is being written: the requested
  model is loaded, as if a chat had asked for it, and the status bar shows it. A load takes
  as long as it takes in the chat; the caller waits.
- Another model is writing a reply, in the chat or for another caller: 503 with
  `Retry-After: 5` and a message naming the model in use. The app never switches models
  under a running reply.
- The chat, in turn, never switches models while an API reply runs: sending to another model
  says that the local API is answering with this one.
- Requests for the loaded model while it is busy go to the runtime, which takes them one at
  a time (`--parallel 1`). At most four API requests are in flight; a fifth gets 503.

A lease is released when the answer ends, fails or the caller hangs up. Hanging up closes
the connection to the runtime, which stops generating. API use counts as use: the model
unloads 30 minutes after the last reply of either kind.

API requests and replies are not saved and do not appear in the chats.

### Listening

- `127.0.0.1` only, on a port the user picks (12345 until changed). The port is taken when
  the API is turned on or the app starts with it on; if it is in use, Settings says so and
  the API stays off. Changing the port restarts the listener. The same port on `::1` is
  taken too when it can be, since programs that look up `localhost` may try IPv6 first;
  without it, `127.0.0.1` still answers. Both are loopback only.
- Every request needs `Authorization: Bearer <key>`. The key is 32 random bytes from the
  system generator, shown in Settings with Copy and New key, and kept in Windows Credential
  Manager, not in `settings.json`. A wrong or missing key gets 401 after the comparison,
  which takes the same time whatever the key.
- The `Host` header must name `127.0.0.1`, `[::1]` or `localhost` with the API's port, which stops
  DNS rebinding: a web page that points its own host name at 127.0.0.1 sends its own name.
- A request carrying an `Origin` header is refused with 403, and no CORS header is ever
  sent. Browsers add `Origin` to every cross-site request; programs do not. So a web page
  cannot use the API even if it learns the key, and a pre-flight never succeeds.
- `Content-Type: application/json` is required for the POST; a body is at most 8 MiB, with
  at most 4,096 messages. Headers are read within 10 seconds and at most 64 KiB of them. At
  most 16 connections are open at once; more wait in the system's backlog.

The listener runs on the network thread's Tokio runtime (ADR 0007), with hyper's HTTP/1.1
server, which the build already contains through reqwest. Incoming connections on loopback
are not network access in the sense of ADR 0007: Work offline does not stop the API, the
same as it does not stop the runtime's own server.

### Logs

Nothing about requests is written to disk: no bodies, no model output, no key.

## Alternatives rejected

- Pointing callers at `llama-server` directly. Its port changes with every start, it exists
  only while a model is loaded, its key is the app's own secret, and it serves endpoints
  (slots, props, metrics) the app does not want exposed. It also cannot load a model on
  request or refuse a switch under a running reply.
- A queue for requests to another model. Callers that fire several requests at once would
  switch models back and forth, each switch costing seconds to minutes of loading. A clear
  503 with the model in use lets the caller decide.
- Allowing browsers with a CORS allow list. Web front ends that call the API from the page
  would work, but any page the user visits could try keys. Turning this on can come later as
  a separate, explicit setting.
- No key. Every program and every user session on the computer could then use the models,
  and a key costs a caller one line of configuration.
- `axum`: convenient routing for two endpoints, at the cost of another dependency tree.
- Listening on the local network. Out of scope for the first version (spec), and it needs
  TLS to keep the key secret.

## Failure modes

- The port is taken by another program: the API stays off and Settings says which port and
  what to do. Nothing retries in the background.
- The runtime cannot load the model or stops during a reply: the caller gets 500 with the
  reason the chat would show, or an error event in a stream, and the lease is released.
- The caller hangs up mid-answer: the runtime is told by the closed connection, the lease is
  released, the model idles as after a chat reply.
- The model is deleted from My models during a reply: the runtime stops, the caller gets an
  error event, the same as the chat.
- The key cannot be read from Credential Manager: Settings says so and offers New key; the
  API does not start without one.
- The app exits: the listener and any answers in flight end with it; callers see the
  connection close.

## Threat model

The API is a door into the app for anything running as this user, and for web pages the
user opens.

- Other programs of the same user can read Credential Manager and so the key; the key keeps
  out other users of the computer and anything that does not have the user's rights. That
  is the intended boundary.
- Web pages: refused by the `Origin` and `Host` checks before the key is looked at, so even a
  leaked key does not let a page in.
- Hostile requests: every size and count is bounded before parsing, JSON is parsed into
  fixed types, and only the accepted fields reach the runtime. A request cannot name a file,
  a path or a runtime option.
- Callers vs. chats: the API has no access to chats, instructions or settings; it sees only
  the list of model ids and the model's answers to its own messages.
- Callers vs. the user: a caller can keep a model loaded and the computer busy. The status
  bar shows when the API is answering, and turning the API off ends every request at once.
