# 0017. The keyless compatible API

Accepted, 2026-12-14.

## Decision

Many programs (editor extensions, chat front ends, scripts) talk to local models through a
second API style: `/api/chat`, `/api/generate`, `/api/tags` and `/api/show` on port 11434,
with newline-delimited JSON instead of server-sent events and no key. Settings > Local API
gets a second switch, off by default, that serves this style so those programs work
unchanged. It is a second listener of the `api` crate, with the same runtime lease, the
same limits and the same checks as ADR 0012, except the key.

### No key

Programs that speak this style never send one, so the listener accepts requests without
`Authorization`. That makes it weaker than the OpenAI-style API, and the setting says so
in words: any program on this computer can use the models through it. What still holds:

- `127.0.0.1` (and `::1`, as in ADR 0012) only, so nothing on the network reaches it.
- The `Host` check stops DNS rebinding, and a request with `Origin` gets 403, so web pages
  cannot use it at all. Without the key these two checks are the whole defence against
  pages, and they stay before everything else.
- It can only do what the OpenAI-style API does: answer with the models in My models. It
  cannot pull, push, copy, create or delete models, and it cannot see chats.

The port is 11434, the one these programs assume, and it is not a setting: a program that
can be told another port can be told to use the OpenAI-style API. If the port is taken,
most likely by another server of this kind, the switch says so and stays off.

### What it serves

- `GET /` and `HEAD /`: 200, a one-line text; programs use it to see that a server is up.
- `GET /api/version`: `{"version": "0.9.0"}`. Programs read the version to decide which
  fields they may send; 0.9.0 is the release whose request and answer format this
  follows, including `think` and the `thinking` field.
- `GET /api/tags`: the models of `GET /v1/models`, with `name` and `model` set to the same
  id, the file size, and `details` (`format: "gguf"`, the architecture as `family`, the
  size label as `parameter_size`, the quantization as `quantization_level`). No `digest`:
  the app does not hash model files, and an invented one would be a lie.
- `POST /api/show`: `details` as above, `model_info` with the architecture and the trained
  context length, and `capabilities: ["completion"]`. Programs read the context length
  from it.
- `POST /api/chat` and `POST /api/generate`: rebuilt as a `/v1/chat/completions` request
  for the runtime and its answer rewritten as this style's lines, streamed unless the
  request says `"stream": false` (this style streams by default). `generate` becomes a
  chat with the `system` text, if any, and the `prompt`.
- Everything else is 404, including `pull`, `push`, `create`, `copy`, `delete`, `ps` and
  `embed`.

Accepted request fields: `model` (a trailing `:latest` is dropped, since these programs
add it), `messages`, `prompt`, `system`, `stream`, `think` (a boolean, or a level, taken
as on), and in `options`: `temperature`, `top_p`, `top_k`, `min_p`, `num_predict`,
`stop`, `seed`, `repeat_penalty`, `presence_penalty`, `frequency_penalty`. `num_ctx` and
`keep_alive` are ignored: the context is the model's setting in the app and the app unloads
the model on its own timer (ADR 0002); `context`, the old token list, is ignored. `tools`
and `format` are passed on as ADR 0018 describes. Images, `raw`, `template` and `suffix`
are refused with 400, as ADR 0012 refuses what it cannot do, because a program that
silently loses them gives wrong answers.

Answers carry `done_reason` (`stop` or `length`), and on the last line `prompt_eval_count`,
`eval_count` and their durations from the runtime's timings, in nanoseconds as this style
expects. Errors are `{"error": "<message>"}` with the same status codes as ADR 0012; an
error during a stream is one such line, then the stream ends.

## Rejected

- One listener that answers both styles on the OpenAI-style port. The two need different
  rules about the key, and one door with two locks is the weaker lock.
- A key that programs may send if they can. They cannot, so it would be off in practice
  and only add a setting.
- Calling it by the name of the program that defined the style. The app does not use
  another product's name in its interface; Settings describes it by the port and the
  paths, which is what a user configuring a program sees.
- Serving model management (`pull`, `delete`). Downloads go through Discover, with the
  fit check and pinned hashes (ADR 0008); a second, unchecked way in would bypass both.

## Failure modes

As ADR 0012: a busy model gets 503 with `Retry-After`, a load failure 500 with the reason,
a caller hanging up stops the runtime. Each listener has its own limits of four requests
in flight and 16 connections; the runtime answers one request at a time either way, and a
request for another model while one is being written is refused, whichever door it came
through.

Unlike ADR 0012, a `Content-Type` other than JSON is accepted: the documented `curl -d`
examples for this style send a form type. A browser cannot use that as a way in, because
every cross-site POST from a page carries `Origin`.

## Threat model

The difference from ADR 0012 is that the key no longer keeps out other programs of the
same user or other users' programs that can reach the user's loopback port. On Windows,
loopback ports are reachable from every session on the computer, so on a shared computer
another user could use the models while this is on. The setting text says "any program
on this computer", and it is off until turned on. Web pages remain refused by `Origin`
and `Host`; hostile requests meet the same bounds and fixed types as ADR 0012; logs hold
no requests or answers.
