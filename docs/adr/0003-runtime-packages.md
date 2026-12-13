# 0003. Runtime packages: pinned upstream builds, verified

Accepted, 2026-12-09.

## Decision

The app does not ship llama.cpp in its installer. It downloads the official Windows build
from the llama.cpp releases on GitHub the first time a model is loaded, for the backend this
machine can use:

| Backend | Archive | Extracted | When |
|---|---|---|---|
| CPU | 25.6 MB | 50 MB | always works |
| Vulkan | 38.6 MB | 106 MB | default with a GPU |
| CUDA 13 | 235 MB + 426 MB runtime | 830 MB | NVIDIA, turned on in Settings > Models, experimental |

Each app release pins one llama.cpp build (now b12977, the build behind release v1.1.1)
and carries the SHA-256 of every archive it may download, in the source. A download whose
hash differs is deleted and reported. The hash comes from the app, not from the download
server, so a changed file on GitHub cannot pass.

Archives are extracted into `runtimes\<build>-<backend>\` in the data folder: only the
files the server and the memory planner need (25 of the CPU archive's 52), into a temporary
folder that is renamed when complete. A package can be more than one archive: CUDA is the llama.cpp build plus NVIDIA's CUDA
libraries, which llama.cpp publishes apart; both are pinned and unpacked into the same folder,
and a file name the second archive repeats refuses the install. The archives are deleted once
they are unpacked. The previous
runtime is kept until the new one has loaded a model once, so an update can be rolled back.

CUDA is off by default and offered only when Windows lists an NVIDIA card. It needs driver
580 or newer and a Turing or newer card; the setting shows the driver version Windows reports
and says when it is too old. It is experimental because no NVIDIA card was available to test
it on: the build was checked here to start, plan and answer on the processor. Turning it off
goes back to Vulkan; until Vulkan is installed, the CUDA runtime keeps serving, since it holds
the processor backends too.

## Why

- The app stays under its 20 MB size limit, and a machine downloads one backend, not all.
- Upstream builds are what llama.cpp tests. Building our own would mean a GPU build farm.
- Pinning means a llama.cpp change never reaches users without passing through a release
  of this app.

## Rejected

- Bundling all backends: 700 MB, most of it CUDA for machines that have no NVIDIA GPU.
- Following the latest llama.cpp build: new builds appear daily and break flags.
- Trusting the digest GitHub publishes: it comes from the same place as the file.

## Failure modes

- Offline or GitHub unreachable: the load fails with a message that names the runtime
  download; a model already working keeps working.
- The download stops: it resumes with an HTTP range request from the partial file.
- The archive is hostile: only entries whose whole name is in the app's list of files are
  written, so no entry name can reach outside the runtime folder. A listed entry that is a
  link or a folder, appears twice, or fails its checksum refuses the archive, and so does an
  archive with more than 200 entries or more than 1 GB extracted, all archives of a package together.
- A Vulkan or CUDA runtime loads but cannot use the GPU: the app falls back to CPU and says
  why.
- The CUDA runtime fails on an old driver or card: the load error is shown with a pointer
  to turn CUDA off; the Vulkan runtime is one click away.
