# 0004. Memory fit from llama.cpp's own planner, before download

Accepted, 2026-12-09.

## Decision

Before a model is downloaded, the app shows whether it fits this machine and how its memory
splits into weights, context (KV cache) and compute buffers, on the GPU and in RAM. The
numbers come from `llama-fit-params.exe`, which ships with the runtime and runs the same
planner `llama-server` uses when it loads the model.

The planner needs the file's GGUF header, not its weights:

1. The app reads the header over an HTTP range request: up to 64 MB, parsed with limits on
   every count and length.
2. It writes the header into a sparse file the size of the full model. The rest of the
   file takes no disk space.
3. It runs the planner on that file.

A file already on the computer goes straight to step 3. The planner runs twice, each run in
a job object with a cleared environment and a 10 s timeout:

- `llama-fit-params -m <file> -c <context>` fits the model to the free memory and prints
  the settings it chose, such as `-c 4096 -ngl -1`, or fails when nothing fits.
- `llama-fit-params -m <file> -c <context> -ngl <layers> -fitp on` prints the memory each
  device would use with those settings: weights, context and compute buffers, in MiB. It
  fails only when the file is not a model llama.cpp can read, which tells that apart from
  a model that does not fit.

The per-device line leaves out weights the processor backend copies into buffers of its
own: on the CPU runtime most of a Q4_K model moves to `CPU_REPACK`, and the line shows only
the rest (692 of 2,375 MiB for Qwen3 4B Q4_K_M). The second run is therefore verbose, and
the extra host rows of the log's memory table are added to the host's weights. The printed
numbers are read up to 64 KB; the log is read up to 16 MB, line by line, keeping only the
table's rows, so a model with many layers cannot make the app hold its whole log.
The context the estimate is made for, and the memory it is measured against, are set by
ADR 0009: the longest context that fits the memory for models.

Measured for Qwen3-0.6B Q8_0 (639 MB) on the Radeon 680M: the header is 5.95 MB, the
sparse file takes 5.7 MB on disk, the planner answers in 0.4 s, and its numbers are the
same as for the complete file (1364 MiB on the GPU at 4K context, 4524 MiB at 32K).

The verdict is one of Runs well, Runs with reduced settings, Will not fit or Unknown, with
one line that says why. Runs with reduced settings means only part of the model fits on
the graphics card. When the model fits but more memory is in use now than leaves room for
it, the line says so. The numbers are labelled as estimates. After a model loads, the same
bar shows what was measured.

## Why

llama.cpp already knows how each architecture lays out its tensors and buffers, and keeps
that knowledge current. A formula of our own would disagree with it on every new
architecture and quantization type.

## Rejected

- Our own estimate from the tensor table: duplicates llama.cpp and drifts from it.
- Hugging Face metadata alone (parameter count, file size): no context cost, no split
  between GPU and RAM.
- Downloading the model first: the point is to know before spending the bandwidth.

## Failure modes

- No runtime downloaded yet: Unknown, with the way to install it. A rough figure of our own
  would be exactly the formula this decision rejects.
- The planner times out, cannot start or prints something unexpected: Unknown, with the
  reason. The process is ended with its job.
- The header is larger than 64 MB or malformed: Unknown, with the reason.

Integrated GPUs share system memory. Vulkan reports most of the RAM as device memory (18 GB
of 28 GB on the 680M), so the app shows one pool there instead of adding GPU and RAM
together. The CPU runtime has one pool, system memory; this matters once the Vulkan runtime
is installed.

## Threat model

The header comes from the network and is hostile until parsed. The app's own parser
bounds every count and string before anything is written. The planner is llama.cpp code
running in its own process with a timeout, like the server.

## Not yet verified

- How close the estimate is to the memory the server actually uses on the GPU. Process
  memory is measured; per-process GPU memory needs a separate source.
- Header sizes of models with very large vocabularies.
- CUDA and discrete GPUs.
