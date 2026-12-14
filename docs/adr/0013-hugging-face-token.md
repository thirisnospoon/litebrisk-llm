# 0013. A Hugging Face token for gated models

Accepted, 2026-12-14.

## Decision

Some models on Hugging Face (Llama, Gemma, some Mistral releases) are gated: their files
download only for an account whose owner accepted the author's terms. The app can use a
Hugging Face access token for them. It is off until the user adds one in Settings > Network,
and the app works the same without it.

- The user creates a token with read access on huggingface.co and pastes it into the field.
  Save first asks `GET https://huggingface.co/api/whoami-v2` with it. Only a token Hugging
  Face accepts is kept; the account name it answers with is shown ("Signed in to Hugging
  Face as ...") and kept in `settings.json` for that line, so showing it needs no request.
- The token is kept in Windows Credential Manager as the generic credential
  `Litebrisk LLM/Hugging Face token`, never in `settings.json`, the database or a log. The
  field is cleared after Save and the token is not shown again. Remove token deletes the
  credential and the name.
- At start the app reads the credential and hands the token to `net`. A token that is in
  Credential Manager but no longer accepted fails the requests that need it with 401, which
  Discover reports with what to do.
- `net` adds `Authorization: Bearer <token>` only to requests whose URL is
  `https://huggingface.co/...` itself: the API calls of Discover (ADR 0010) and the start of
  each model download. Redirects to the file hosts (`*.hf.co`, `*.huggingface.co`) do not
  carry it: reqwest drops `Authorization` on a redirect to another host, and a test checks
  that. Those hosts serve signed URLs that need no token. GitHub never sees it.
- In Discover a gated repository is downloadable when there is a token. Its page says that
  the author's terms must be accepted on huggingface.co while signed in, with a button that
  opens the page in the browser; a download Hugging Face refuses (401 or 403) says the same.
  Without a token the page says what is needed and links to Settings > Network.
- For an account that may not download a gated repository, Hugging Face lists its files
  with the SHA-256 replaced by asterisks. A file without its hash cannot be pinned (ADR
  0008), so it is not offered; the page says the list is shown only to an account that may
  download. The file list is asked for with the token, so it appears once access is
  granted.

## Rejected

- Signing in with OAuth in the browser and a redirect to a local port: a listening server
  and a registered OAuth application for what a pasted read token does.
- Keeping the token in `settings.json`: the folder is meant to be copied and moved, and a
  bug report could ask for its contents.
- Sending the token on every Hugging Face request, or only on gated ones by guess: the
  rule "the exact host, and nothing it redirects to" is simple to check and needs no
  knowledge of which repository is gated.
- Masking the field while typing: the app's text field has no password mode, and the token
  is visible only while it is pasted. Adding one is a later change if asked for.

## Failure modes

- Credential Manager cannot be read at start: the app runs without a token and says so in
  Settings > Network. It cannot be written: Save reports the error and keeps nothing.
- Hugging Face is unreachable or Work offline is on when saving: nothing is kept; the
  message says why.
- The token is revoked later: gated downloads and the account line still show; a refused
  download says Hugging Face did not accept the token and asks to add a new one.

## Threat model

The token reads the user's private and gated repositories. It leaves the computer only to
`huggingface.co` over HTTPS with certificate checks. It is never in a URL, a command line,
a log or an error message; errors name the host and the status only. Hostile answers from
`whoami-v2` are capped at 64 KB and only the account name is read, checked to be short and
made of letters, digits, `-`, `_` and `.`.
