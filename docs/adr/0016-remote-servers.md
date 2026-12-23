# 0016: Remote servers

## Decision

Settings > Remote servers adds a server that speaks the OpenAI chat API: llama-server or
another copy of this app on a stronger computer, vLLM, LM Studio, or a hosted service. A
chat can then run on one of its models. This is the one feature in which what the user
types leaves the computer, so it is off until a server is added, and every place that
shows such a chat says where its messages go.

A server is a name, a base URL and, optionally, a key.

- The base URL is `https://` for any host. Plain `http://` is accepted only for an IP
  address on this computer or the local network (127.0.0.0/8, 10.0.0.0/8, 172.16.0.0/12,
  192.168.0.0/16, 169.254.0.0/16, ::1, fc00::/7, fe80::/10) or `localhost`: a host name over
  plain HTTP could resolve anywhere, and the key and the chat would cross the internet
  unencrypted. No user name or password in the URL, no query, no fragment.
- The key goes to Windows Credential Manager under `Litebrisk LLM/remote server <id>`,
  never to the database, settings or logs. The server's row is written first, since the
  key's name needs its id, then the key; if Windows refuses the key, the row is deleted
  again. A crash between the two leaves a server marked as having a key it lacks, and the
  first request says the key is missing. Removing the server deletes the key, and says so
  if Windows refuses. It is sent as a bearer token to that server only.
- Change key replaces the key in place, or forgets it when the field is left empty. The
  server must first answer `GET <base>/models` with the new one, so a mistyped key does not
  replace a working one. The server cannot be removed while that runs: the key would be
  written after its server was gone.
- Adding a server asks `GET <base>/models` and keeps the model ids it lists: at most 200,
  each at most 200 characters of printable text, without control or bidirectional
  formatting characters. Refresh models asks again; an empty answer changes nothing,
  since some servers list only the models they have loaded. Models no longer listed are
  removed unless a chat is on one: that chat keeps it, and the server says whether it
  still answers.

A chat on a remote model sends `POST <base>/chat/completions` with the model id, the
messages (the instructions first), `stream: true` and the temperature. Nothing
llama.cpp-specific is sent: other servers refuse fields they do not know. Images are not
sent; the attach button says so. The conversation is not trimmed, because only the server
knows how it counts tokens; when it is too long, the server's error is shown. The reply is
read with the parser chats on this computer use.

The remote HTTP client follows no redirects (a redirect would carry the chat to a host the
user did not add), and otherwise works like the other network access (ADR 0007): the
system proxy, certificates checked by Windows. A server on this computer or the local
network is reached directly, never through the proxy, which would carry its plain-http
traffic and key off the network. The model list must arrive within 20 s and be at most
4 MB; a reply fails when nothing arrives for 120 s, and is stopped past 16 MB of stream;
the body of an error answer is read for at most 10 s. Work offline refuses remote requests
before they connect, and turning it on stops a remote reply being written.

What shows it:

- The model list in a chat groups remote models under their server's name and host.
- The model button reads "<model> on <host>", and the empty chat says what is sent where.
- The local runtime is not started for it, and its replies are saved without a local
  model, so they do not count in the speeds shown for local models.

The local API (ADR 0012) serves only models on this computer. It never relays to a remote
server: a program on this computer must not reach the network through the app.

## Rejected

- Remote models in My models beside the files. Everything there is about files and
  memory on this computer; a remote model has neither, and mixing them would make "fits"
  and "downloaded" mean two things.
- Following redirects to the same host. The rule would be one more thing to get right,
  and a server that redirects its API is misconfigured.
- Counting tokens with a tokenizer guessed from the model's name. A wrong count trims the
  wrong messages silently; the server's own error is honest.
- Plain HTTP to any host with a warning. Users click through warnings; the chat and the
  key are exactly what must not travel in clear text.

## Failure modes

- Unreachable, refused, a TLS error, 401/403, 404, 429, 5xx: the reply fails with the
  status and at most 4 KB of the server's message, and the chat keeps what was written.
- A server that streams forever: the reply can be stopped, and stopping closes the
  connection. A line over 1 MB or a stream that goes quiet for 120 s fails the reply.
- A key that cannot be read from Credential Manager: the request is not sent and the
  server's row says so.
- Deleting a server removes its key and its models; its chats stay, without a model.

## Threat model

The server is hostile input: its model list and its replies are bounded and parsed as
data, as the runtime's are. Its replies are shown as Markdown with the same rules as local
replies (no HTML, no scripts, links shown, not followed on their own).

The chat's content and the key reach the server the user typed, and nothing else: no
redirects, no other host, no telemetry. Logs record the error class and the server id,
never the URL's path, the key or the conversation.
