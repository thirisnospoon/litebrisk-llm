# 0008. Model downloads

Accepted, 2026-12-10.

## Decision

The app offers three models to download, chosen for being small, permissive and from one
family, so the choice is speed against quality and nothing else: Qwen3 1.7B (Q8_0,
1.8 GB), Qwen3 4B (Q4_K_M, 2.5 GB) and Qwen3 8B (Q4_K_M, 5.0 GB), Apache-2.0, from the
`Qwen` organization on Hugging Face. They show where a chat would otherwise be empty, and
at the bottom of My models until downloaded. Searching Hugging Face comes later, with
Discover.

Each is pinned in `runtime::models` like a runtime package (ADR 0003): the repository, the
commit, the file name, the size and the SHA-256 that Hugging Face lists as the file's LFS
object id. The URL is
`https://huggingface.co/<author>/<repo>/resolve/<commit>/<file>`, so a later push to the
repository cannot change what is fetched. The download follows ADR 0007: free space first,
bytes into `downloads\<author>--<repo>--<file>.part`, resumed by range request, hashed as
they arrive. A finished file is renamed into `models\<author>\<repo>\<file>` (same volume,
so a rename) and added to the list as managed.

Before download each card shows the verdict and memory bar of ADR 0004. The numbers are
carried with the pin: `llama-fit-params` from the pinned runtime, run on the file's first
32 MB in a sparse file of the full size, which is all the planner reads. They are for the
processor runtime at a 4,096-token context and are labelled as estimates; once the file is
here the planner runs on it as on any other.

One download runs at a time. If the runtime is missing, downloading a model installs it
too, since a chat needs both.

Deleting a managed model takes it off the list, stops the runtime if it has the model
loaded, and deletes the file, retrying for two seconds while the runtime lets go of it. The
file is deleted only if it lies under `models\`, whatever the database says. Imported files
are never deleted (ADR 0005).

## Why

A person with no model file cannot use the app at all; three tested choices with their
cost shown are the shortest path to a first chat. Pinning by commit and hash means the app
installs exactly what was measured.

## Rejected

- Searching Hugging Face on first run: a long list of unfamiliar names is the problem this
  is meant to remove. It comes with Discover.
- Reading the remote header at run time to estimate memory: it needs the runtime, a network
  round trip per card and a sparse file before the user has decided anything. The three
  pins carry measured numbers instead.
- Downloading straight into `models\`: a partial file there would look like a model.

## Failure modes

- No network, Work offline on, a host that is not allowed, or a redirect off the allowed
  hosts: the download fails with that reason on the card, and the `.part` file stays for a
  resume.
- Wrong bytes: the hash check fails, the `.part` file is deleted, the card says so.
- Not enough space: refused before the first byte, with the sizes.
- The app closes mid-download: the next Download resumes from the `.part` file.
- The file lands but adding it to the list fails: the card says so; Download again finds
  the file in place and only adds it.
- Delete while the runtime has the file open: the runtime is stopped first; if the file is
  still held after two seconds, the model is off the list and the message names the file to
  delete by hand.

## Threat model

Hostile input is what the server sends. Size and SHA-256 are carried by the app, so a
compromised mirror or a man in the middle can make a download fail but cannot make the
app keep other bytes. The file is still a GGUF that llama.cpp parses (ADR 0002 covers the
runtime as a separate process); the app's own reader bounds the header (ADR 0006).
