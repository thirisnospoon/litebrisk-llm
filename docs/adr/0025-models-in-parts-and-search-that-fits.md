# 0025. Models in several files, and a search that lists what can run

Accepted, 2026-12-24. Changes ADR 0008 and ADR 0010.

## The problem

Discover listed whatever Hugging Face returned. Of the 50 most downloaded GGUF repositories,
8 were dropped as not answering in text, and 10 more could not run on a 28 GB computer: too
large in every version, an architecture the pinned llama.cpp does not know, or not a chat
model. The same model came up to nine times from different uploaders.

Repositories split their files more and more, some below 25 GB. The app left the parts out and
offered what remained: for the most downloaded model that was only its speculative decoding
helpers, one of which was even suggested.

## Decision

### Models in parts

A model is one or more files. `name-00001-of-00003.gguf` and its siblings in one folder are one
model with the size of all of them. A set with a part missing is not listed. The limit is 100
parts.

- Verdict: the header of every part is fetched, 8 MB of the first and 1 MB of the others at
  first, and written as a sparse file under the same numbering. The planner then reads them as
  llama.cpp would.
- Download: each part is pinned by its own size and SHA-256. Free space is checked for all of
  them before the first byte. The first part comes last, so a first part in `models\` means a
  whole model. Deleting an unfinished download deletes the finished parts too.
- The list keeps the path of the first part and the size of all; nothing changes in the
  database. The other paths follow from the name. Picking any part to import adds the model,
  and a missing part is named. Deleting a model deletes every part.

Helpers for speculative decoding (`mtp-`, `dflash`, `draft-`, or in a folder named `MTP`) and
adapters (`LoRA`) are not listed: they do nothing on their own.

### What the search lists

A result is listed when the app has reason to think it runs here. The others are counted under
the list with the reason, and shown on request.

| Reason | How it is known |
|---|---|
| llama.cpp does not support it | The architecture Hugging Face read from the file is not in the pinned build |
| Not a chat model | The architecture is an encoder, a projector, a speech model or a helper |
| Too large | The smallest version is larger than the memory for models |
| No files to download | No whole model in the repository |

The architectures are a list in `runtime`, taken from the pinned build's `llama-arch.cpp` and
checked against its `llama.dll` by a test. A repository without an architecture is listed.

File sizes are not in the search answer. The app asks for the file list of a repository
(`GET /api/models/<repo>/tree/main?recursive=true`, the cap of ADR 0010) before it lists it, at
most six at a time and only for the 15 rows on the page; Show more asks for the next 15. Answers
are kept until the app closes. A row appears once everything above it is known, so the list
grows downwards and nothing jumps. If the file list cannot be read the row appears without a
size.

The row shows the version the app would suggest, its size, and whether it takes most of the
memory. This is a comparison of file size with memory, not the verdict of ADR 0004: weights that
do not fit certainly do not run, and the page of the repository runs the planner for the rest.

Uploads that name the same original model (`base_model:quantized:`) are one row, the first that
fits, with the others behind it. Uncensored versions are kept apart from the original.

The page of a repository shows one version per level of quality, and all of them on request.

## Rejected

- Estimating the size from the parameter count: names lie. `Qwen4-35B-A3B` holds 56 billion
  parameters. The count is used only to skip a request when even 1.5 bits per weight would not
  fit.
- Checking all 50 results at once: 50 requests per search, against Hugging Face's limit of a few
  hundred in five minutes.
- Merging the parts into one file after the download: twice the disk space for no gain.
- Hiding without saying so: a person looking for a certain model must learn why it is missing.

## Failure modes

- Hugging Face refuses more requests: rows appear without sizes, and the search still works.
- A repository replaces its files between the list and the page: the page reads them again at
  one commit, and the download is pinned to that.
- A part is deleted or changed after the download: the size of all parts no longer matches, and
  the model is marked as changed or missing.
- The download stops between parts: finished parts stay in `models\` without the first one,
  the model is not listed, and the download resumes with the part that is missing.

## Threat model

As ADR 0010. The part count comes from a file name, so it is capped before anything is allocated
or a path is built. Every part's name passes the same check as any other file name.
