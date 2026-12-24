# 0010. Discover: finding models on Hugging Face

Accepted, 2026-12-11. Split models and what the search lists: changed by ADR 0025.

## Decision

Discover is a place in the side panel. It searches Hugging Face for GGUF models, shows each
file with the verdict and memory bar of ADR 0004 before anything is downloaded, and
downloads the file the user picks into `models\` as a managed model (ADR 0008).

### What is sent

All requests go through `net` (ADR 0007) to `huggingface.co`, only while Discover is open,
and none while Work offline is on. There are four kinds, each with a cap on the answer:

| Request | When | Answer cap |
|---|---|---|
| `GET /api/models?search=<text>&filter=gguf&sort=<order>&direction=-1&limit=<50 to 200>&expand[]=gguf&expand[]=downloads&expand[]=likes&expand[]=tags&expand[]=pipeline_tag&expand[]=gated&expand[]=createdAt&expand[]=lastModified`, with `&filter=<tag>` or `&pipeline_tag=<tag>` per kind | Discover opens (no text: the most downloaded), typing pauses, the user presses Enter or Search, changes the order or a kind, or presses Show more | 4 MB |
| `GET /api/models/<repo>?expand[]=sha&expand[]=gated&expand[]=tags&expand[]=downloads` | The user opens a result | 256 KB |
| `GET /api/models/<repo>/tree/<sha>?recursive=true` | Right after, at the commit just read | 2 MB, 1,000 entries |
| `GET /<repo>/resolve/<sha>/<path>` with `Range: bytes=0-N` | The verdict for one file is wanted | 64 MB |

The order is downloads, trending, likes or newest. A kind (uncensored, coding, reasoning,
reads images, roleplay) is a tag set by the model's author; Hugging Face ANDs its filters,
so a kind with two tags (uncensored is `uncensored` or `abliterated`) is two requests whose
answers are merged. The size filter (up to 4B, 4B to 8B, 9B to 20B, over 20B) is applied
to the answer. The size is the one in the repository's name (`27B`, `0.8B`, `360M`, the
first of `35B-A3B`), else Hugging Face's parameter count, which covers one file of the
repository and is ignored under 100 million; either is shown and filtered on but never
used for a verdict. Results the filter hides are counted under the list, and Show more
asks for 50 more, up to 200. Models whose `pipeline_tag` says they do not answer in text
(image, speech, embedding) are dropped, and so are repositories named as embedding or
reranker models; untagged ones stay, and the planner refuses what llama.cpp cannot load.
Importance matrices (`imatrix`) are not offered as model files.

The search runs 450 ms after the last key typed, and only if the words changed, so a word
is one request rather than one per letter. That still sends what is in the box when typing
pauses, which may be part of a word; the page already says that searching sends the words
to huggingface.co. The order, the size and the kinds are kept in `settings.json`; the words
are not.

The search text is the one piece of user input that leaves the computer; it goes to the
service the user chose to search. No account, token or cookie is sent, so private and
gated repositories are shown as such and cannot be downloaded.

### The verdict before download

The memory planner (ADR 0004) reads only the GGUF header and the tensor list. The app
fetches the start of the file, 8 MB first and more up to the header's own length when the
header is longer, at most [`gguf::MAX_HEADER_BYTES`], and keeps the bytes up to the
header's data offset. It writes those into a sparse file of the full length in
`cache\plan\`, runs the planner on it as ADR 0009 does for a local file, and deletes it.
The header is kept in `cache\headers\<sha256>.head`, inside the 50 MB cap of ADR 0005,
least recently used first out, so opening the same file again needs no network. Measured:
the planner gives the same numbers for a 9 GB file and for its 16 MB header in a sparse
file; Qwen3-0.6B's header is 5.9 MB. The verdict is labelled as an estimate like every
other.

One file is estimated at a time, and only the file the user is looking at: the one the app
suggests when a result opens, or one the user clicks. Without the runtime there is no
planner, and the card says so with a link to install it; the file can still be downloaded.

The suggested file is `Q4_K_M` when the repository has one; otherwise the largest file
that takes at most 60% of the memory for models; otherwise the smallest. It is listed
first and estimated when the repository opens, so it needs one header, not twenty; the
others are estimated when the user asks, Will it fit?

### What is listed

Files ending in `.gguf`, in one part. Not listed: files split into parts
(`-00001-of-00003.gguf`), vision projectors (`mmproj`), and anything under 16 MB. A
repository with none left says so. The repository's license comes from its `license:` tag
and is shown before download; a repository without one says "License not stated".

### Download

A download is pinned like a pick: the commit, the path, the size, and the SHA-256 that the
tree lists as the file's LFS object id, all read before the first byte. The file goes to
`models\<author>\<repo>\<path>` through `downloads\`, exactly as ADR 0008 describes; a
file in a folder of its repository keeps the folder. The runtime checks the names again
before they become a path, and refuses one that is not a plain name.
Repository and file names are checked before they become part of a URL or a path:
repository `[A-Za-z0-9._-]{1,96}/[A-Za-z0-9._-]{1,96}`, not `.` or `..`; file path of at
most 1,024 bytes, segments of those characters, ending in `.gguf`. Anything else is not
listed.

## Why

The nine picks cover a first chat. People who know which model they want, or want one the
picks lack, otherwise have to find a GGUF in a browser and import it, with no idea whether
it fits until it is downloaded. The planner on a fetched header gives the same numbers it
gives for a local file, so the verdict means the same thing everywhere.

## Rejected

- Estimating from the parameter count and quantization in the name: a formula of ours, which
  ADR 0004 rules out, and names lie.
- Estimating every file of a repository when it opens: about 20 files of up to 10 MB of
  header each, 200 MB of traffic to look at one page.
- Hugging Face's `gguf` summary in the model info (total parameters, context length): it
  covers one file of the repository and says nothing about the KV cache or the runtime's
  buffers.
- Searching on every keystroke: a request per letter. The pause above keeps it to one per
  word.
- Hugging Face's own `num_parameters` filter: it counts the same single file, so a 27B
  model with a 400M projector is found under "up to 4B".
- Downloading split models: llama.cpp loads them, but a download would be several pinned
  files with one verdict, and few people need them on a desktop. Later, if asked for.
- Signing in to Hugging Face for gated models: added later as an optional token
  (ADR 0013); nothing else in Discover needs it.

## Failure modes

- Offline, Work offline, a refused host, a timeout: the page shows what failed and Try again;
  nothing is cached from a failed answer. Leaving Discover cancels what it waits for.
- An answer over its cap, or JSON that does not read as expected: "Hugging Face sent an
  answer the app could not read", and nothing from it is shown.
- A header longer than 64 MB, or bytes that are not GGUF: the verdict is Unknown with the
  reason; the file can still be downloaded, and the planner runs on it when it is here.
- The volume does not support sparse files (FAT32, exFAT): the verdict is Unknown; nothing
  is written in full.
- The repository changes after it was opened: the download is pinned to the commit read
  then, so it gets the files that were shown.
- The download itself: as ADR 0008.

## Threat model

Hostile input is everything Hugging Face sends: JSON, file lists, headers. Each answer is
capped before it is parsed; names are checked against a strict pattern before they reach a
URL or a path, so a crafted repository cannot write outside `models\` or point a request at
another host; the header is read by the bounded reader (ADR 0006) and the planner, a
separate process (ADR 0004). The SHA-256 comes from the same service as the file, so it
protects against a damaged transfer or a tampered CDN, not against the repository itself;
the model is a data file run by llama.cpp in its own process, and the UI says who
published it.
