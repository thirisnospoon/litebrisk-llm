# 0018. Tools and structured output in the local APIs

Accepted, 2026-12-14.

## Decision

Both local APIs (ADR 0012, ADR 0017) pass tool definitions and output schemas to the
runtime instead of refusing them. The runtime turns each into a grammar and samples only
tokens the grammar allows, so a tool call's arguments and a structured answer match their
schema by construction, not by hoping the model follows instructions. This is what
programs that drive a model through tools (agents, editor assistants) need from a local
server, and llama.cpp does it with the chat templates it already reads (`--jinja`, on by
default in the pinned runtime).

The app does not run tools. It passes definitions in and calls out; the calling program
runs them and sends the results back as messages. Chats in the app do not use tools.

### OpenAI style

Accepted, checked and rebuilt field by field:

- `tools`: at most 64, each `{"type": "function", "function": {name, description,
  parameters}}`. A name is 1 to 64 of `A-Z a-z 0-9 _ -`; a description at most 4 KiB;
  `parameters` a JSON object. All schemas of a request together are at most 256 KiB as
  JSON.
- `tool_choice`: `"auto"`, `"none"`, `"required"`, or `{"type": "function", "function":
  {"name": ...}}` naming one of the tools.
- `parallel_tool_calls`: a boolean.
- `response_format`: `{"type": "text"}`, `{"type": "json_object"}`, or `{"type":
  "json_schema", "json_schema": {"name", "schema", "strict"}}` with a schema object of at
  most 256 KiB.
- Messages: `assistant` messages may carry `tool_calls` (at most 64, each with an `id` of
  at most 256 characters, `type: "function"`, and `function.name` and `function.arguments`,
  a string), and `tool` messages carry `tool_call_id` and text `content`.

The runtime's answer, including `tool_calls` and `finish_reason: "tool_calls"`, is passed
on as before, with only `model` rewritten. The old `functions` and `function_call` fields
stay refused: they predate `tools` and no current program sends only them.

### Keyless style

- `format`: `"json"` becomes `json_object`; an object is taken as the schema.
- `tools`: the same shape and limits as above.
- `tool` messages (with optional `tool_name`) and `assistant` messages with `tool_calls`
  whose `arguments` are a JSON object; the app gives each call an id (`call_<n>`, unique
  in the conversation), gives tool messages the ids of the calls they follow, in order,
  and turns the arguments into the string the runtime's templates expect. `/api/show`
  lists `tools` among a model's capabilities.
- In the answer, the runtime's streamed call pieces are put together by their index and
  sent as `message.tool_calls` with `arguments` parsed back into an object, on one line
  before the last. Arguments that are not a JSON object end the answer with an error
  line: with a grammar in force this means the runtime broke, and passing on half a call
  would be worse.

Schemas go to the runtime as the caller wrote them, after the size checks. A schema the
runtime cannot turn into a grammar gets its 400 with the runtime's message.

## Rejected

- Checking arguments against the schema in the app after generation. The grammar already
  guarantees it, and a validator for full JSON Schema is a large dependency for a check
  that cannot fail.
- Prompting the model with the tool list and parsing its free text. Every model family
  formats calls differently, small models stray, and the grammar path exists.
- Running tools in the app (a shell, files, the web). That is an agent, which is the job
  of the program calling the API, and it would turn the API into a way to make the app
  act on the computer.

## Failure modes

- What the grammar constrains is the call: its name is one of the tools and its
  arguments match the schema. Whether the model calls a tool at all is the model's
  choice with `auto`; with the pinned runtime and Qwen3's template, `required` did not
  force a call in testing, while `tool_choice` naming a function did. The model may also
  write text before a call.

- A model whose template has no tool support: the runtime falls back to its generic
  format; calls still match the schema, quality depends on the model.
- A schema with features the runtime's converter lacks: 400 from the runtime, passed on.
- A runtime that stops mid-call: the stream ends with an error event or line, as for text.

## Threat model

Tool definitions and schemas are caller input like messages: bounded in count and size
before parsing into fixed types, rebuilt with known keys only, never written to disk or
logs. A grammar from a hostile schema can be slow to sample; the size limit and the
existing one-request-at-a-time runtime bound the cost, and the caller can only hurt its
own request. The runtime's tool-call output is parsed as JSON into fixed fields before it
is passed on in the keyless style.
