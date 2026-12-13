# 0009. Graphics cards, a memory limit and the longest context that fits

Accepted, 2026-12-11. Extends 0003 (runtime packages) and 0004 (memory fit).

## Decision

### One package for the graphics card and the processor

llama.cpp's Vulkan build for Windows is its processor build plus `ggml-vulkan.dll`, and it
loads its backends at run time. The app installs the Vulkan package (38.6 MB download,
about 93 MB unpacked) when DXGI lists a hardware graphics adapter, and the processor
package (25.6 MB) when it lists none. Vulkan covers AMD, Intel and NVIDIA cards with no
extra install; CUDA stays a later, separate package (D14 in the plan).

On a machine with the processor package installed and a graphics adapter present,
Settings offers the Vulkan package. Either package runs on the processor alone with
`-dev none`, which the app passes to both the planner and the server when the user picks
Processor only, and as a fallback.

Measured on the Radeon 680M with Qwen3 0.6B Q8_0: prompt processing 2,099 tok/s on Vulkan
against 300 on the processor, generation 84 against 60 (`llama-bench`), and 76 against 44
in a chat in the app.

### Fallback

When the server exits while loading a model on the graphics card, the app starts it once
more with `-dev none` and says that the model runs on the processor because the graphics
card could not load it. A second failure is reported as before, with the log lines. The
fallback lasts until the model is unloaded; the setting is not changed behind the user's
back.

### A memory limit

Models may use a set amount of system memory: by default the total minus a reserve for
Windows and other programs, the larger of 4 GB and a quarter of the total (21 GB of 28 GB,
12 GB of 16 GB, 4 GB of 8 GB). Settings > Models sets it to a fixed number of gigabytes
instead.

Which memory the limit covers depends on the graphics adapter:

- No graphics card, or Processor only: everything the model uses.
- An integrated graphics card, which borrows system memory: everything the model uses,
  on the card and off it, because both come out of the same memory.
- A discrete graphics card: the part that stays in system memory. The card's own memory
  is filled by llama.cpp's planner, which keeps 1 GB of it free.

Which kind a card is comes from the runtime, not from Windows. With `-v` as its first
argument, the planner logs each Vulkan device with `uma: 1` for a card that shares system
memory, and the free memory of each device it uses. Windows is no help here: it reports
4 GB of dedicated memory for the Radeon 680M, the same as a small discrete card. A Vulkan
device the log does not describe counts as shared, so the limit covers it.

### The longest context that fits

The context length is a setting: Automatic, or 4K, 8K, 16K, 32K or 64K tokens. Automatic picks
the longest context that fits the limit, up to 32K tokens and never past what the model
was trained for. More than 32K costs memory up front, since the KV cache is allocated when
the model loads, and few chats need it; a fixed choice reaches further.

A model can set its own context and where it runs, from its row in My models; the rest of
the settings, and every model that sets nothing, follow Settings > Models. Its verdict and
memory bar are planned with what it sets. A model that ran out of memory while loading
offers a 4K context for itself in one click.

The planner's numbers grow linearly with the context: for Qwen3 0.6B the KV cache is
exactly 112 MiB per 1,024 tokens, and the compute buffers grow by under 1 MiB per 1,024.
So the app runs the planner at 4,096 and 8,192 tokens, takes the line through the two
totals, and solves it for the limit. The result is rounded down to a multiple of 1,024 and
checked at that length, which gives the estimate shown and the placement; if it comes out
over the limit, the app tries 10% shorter, once. The check is two runs (placement, then
the memory per device), so a plan is four runs, about 2 s of one core per model, in the
background, one model at a time. A chat on a model My models has not planned yet plans it
before it loads.

The verdict follows from that:

- Runs well: it fits the limit with at least 8K tokens of context (or the model's
  maximum, if that is shorter).
- Runs with reduced settings: it fits, but only with a shorter context, or only partly
  on the graphics card.
- Will not fit: not even 2K tokens fit the limit. The reason names the limit and where to
  change it when the model would fit in the computer's memory without it.

Models offered for download carry the planner's numbers at 4K and 8K tokens, measured on
the header in a sparse file as in 0004, so the same rule gives their verdict before
download.

## Why

The user should not have to know what a KV cache is to get the longest chat memory their
computer allows, nor have the app take all the memory and leave Windows paging. One limit
in gigabytes is something a person can reason about; per-device offload counts are not.

## Rejected

- Letting `llama-server --fit` choose the context with `-c 0`. It fills the graphics
  card's memory, not a system memory limit, and on an integrated card that memory is all
  of the system's: it chose 40,960 tokens (4.5 GB of KV cache) for a 0.6 GB model.
- A slider for GPU layers, threads or batch size. llama.cpp's planner sets them better
  than a person guessing, and the limit is the one number that matters to the user.
- Our own formula for memory per token: the same objection as in 0004. The two probe
  runs give llama.cpp's own numbers, and the check runs confirm the answer.
- Deciding integrated or discrete from DXGI's dedicated memory. It is 4 GB on the 680M,
  where the firmware reserve can be set higher still, so no threshold separates the two.
- Installing both packages: 25.6 MB of download and 50 MB of disk for files the Vulkan
  package already holds.

## Failure modes

- The planner is unavailable or fails: the verdict is Unknown with the reason, and a chat
  starts with 4,096 tokens, as before.
- A Vulkan driver that lists a device and then fails to allocate: the server exits while
  loading, and the fallback runs it on the processor.
- Memory taken by other programs after the estimate: the server fails to load, and the
  error, read from llama.cpp's log, says so and offers a shorter context for the model or
  to close other programs. The verdict already warns
  when free memory is below what the model needs.
- A future runtime changes its log: devices are no longer described, every Vulkan card
  counts as shared and the limit covers all of a model's memory. Discrete cards then get
  less room than they have, never more; the planner tests catch the change on update.
