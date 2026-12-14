# 0007. Network access and offline mode

Accepted, 2026-12-09.

## Decision

The app uses the network only for something the user started, and says what it talks to.
Every request goes through one crate, `net`, which owns one HTTP client on one background
thread.

- The thread and its Tokio runtime start on the first request, not at launch. With nothing
  in flight the thread sleeps: no timers, no keep-alive pings.
- `reqwest` with rustls. The crypto is `ring`, already in the build; certificates are
  checked by Windows (`rustls-platform-verifier`), so company root certificates and
  revocation work as they do in the browser. The system proxy settings are used.
- Connect timeout 15 s, and a request with no data for 30 s fails. No cookies. The user
  agent names the app and its version, nothing else.
- Requests may start only at hosts the app knows: `github.com` for runtime packages and
  `huggingface.co` for models (ADR 0008). Redirects must stay on HTTPS and on those services'
  download hosts (`*.githubusercontent.com`, `*.huggingface.co`, `*.hf.co`); anything else
  stops the request.
- Settings > Network has **Work offline**. When it is on, `net` refuses every request before
  it opens a connection, and the app says so where a download would start. Models and
  runtimes already on the computer keep working: the runtime's own server is local
  (ADR 0002) and is not network access in this sense.
- Requests to the runtime's server use a second client on the same thread: no proxy, no
  redirects, a 2 s connect timeout, and an address that is always `127.0.0.1`; callers
  pick only the port. A streamed answer is read in lines of at most 1 MB, and an error
  answer keeps at most 4 KB for its message.
- Servers the user added in Settings > Remote servers (ADR 0016) are the one exception to
  the host list: a third client reaches only the address the user typed, follows no
  redirects, and is refused by Work offline like the rest.

### Downloads

A download is pinned: the app knows the file's size and SHA-256 before it starts (ADR 0003
for runtimes, ADR 0008 for models).

1. Free space is checked first, for the file and what it unpacks to.
2. Bytes go to `downloads\<name>.part` in the data folder, hashed as they arrive.
3. A `.part` file from an earlier attempt is resumed with an HTTP range request. If the
   server answers with the whole file instead, the download starts over.
4. More bytes than the pinned size stop the download. At the end the size and hash must
   match, or the `.part` file is deleted and the user is told the download was damaged.
5. Cancel stops the transfer at once and keeps the `.part` file for the next attempt.
   Progress reaches the UI at most ten times a second.

## Why

One place for network code makes the promises above checkable: a reviewer reads one crate
to know everything the app can send. Starting the runtime lazily keeps the idle app at zero
wakeups. Windows certificate checking matters to people behind company proxies, who
otherwise see TLS errors with no way to fix them.

## Rejected

- WinHTTP through the Windows API: no TLS code in the binary, but more `unsafe` code, a
  callback API that is hard to cancel cleanly, and a different client from the rest of the
  Litebrisk family.
- `reqwest` with its default crypto, `aws-lc-rs`: needs NASM to build and adds about 2 MB,
  while `ring` is already in the build. `ring` has no post-quantum key exchange; that
  protects the secrecy of traffic, and these downloads are public files checked by hash.
- A download manager with parallel ranges: one stream fills a home connection; parallel
  ranges add complexity and load on the servers for little gain.
- An allow-list of IP addresses or certificate pinning: breaks with every CDN change, and
  the content hash already guarantees the file.

## Failure modes

- No network, DNS failure, proxy refusal, TLS failure: the request fails with the class of
  error ("cannot reach github.com", "the connection was refused by a proxy") and nothing
  else changes.
- A stalled connection: fails after 30 s without data; the `.part` file is kept.
- The disk fills up: the write fails, the download stops, the `.part` file is kept.
- The app is closed mid-download: the `.part` file is kept and resumed next time.
- The server sends something else (a different size, an HTML error page): the size or the
  hash does not match and the file is discarded.

## Threat model

The network is hostile. A changed or substituted file is caught by the pinned hash, which
comes with the app, not from the server. Responses are bounded by the pinned size. A
redirect to an unexpected host stops the request, so a compromised redirect cannot send the
app to a tracker or a local address. Requests carry no user data: the URL names a public
file, and there are no cookies or identifiers. The one exception is a Hugging Face token
the user chose to add (ADR 0013), sent to `huggingface.co` itself and never to a host it
redirects to.
