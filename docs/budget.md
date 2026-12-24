# Budget

The model may use gigabytes; the app around it should not. These limits apply to the
release build and are checked by `cargo xtask budget` in CI. A change that goes over one is
a bug unless the pull request makes the case for raising it.

| Measure | Limit | Measured 2026-12-24 |
|---|---|---|
| `litebrisk-llm.exe` size | 20 MB | 15.1 MB |
| Process start to visible window, median of 5 | 500 ms | 327 ms |
| Idle private working set, 5 s after start | 80 MB | 24.2 MB |
| Idle CPU over 10 s | 10 M cycles | 1.4 M cycles |

Measured on the reference laptop: Ryzen 7 7735HS, Radeon 680M, 28 GB RAM usable, Windows
11, NVMe SSD, with an empty data folder, so the window shows the models to download.

Start time moves with the machine's state more than with the code: on 2026-12-10 it was
331 ms, and on 2026-12-11 the build of that same commit measured 454 ms, against 438 ms
for the change measured that day; later that day a build from before the updater measured
448 ms against 409 ms for the build with it. On 2026-12-23 the commit before the languages
measured 436 to 453 ms and the build with them 452 to 456 ms. Later that day, creating the
Direct3D device once instead of twice took the start from 476 to 342 ms, and from 540 to 388
ms in a second pair of runs. Most of what is left is that device (about 220 ms) and
DirectWrite (about 50 ms). On 2026-12-24, with
other builds running for most of the day, 0.3.0 and the build with documents both took about
230 ms in the quiet minutes and 500 ms and more in the busy ones. Compare builds on the same
day, not across days.

The setup, `litebrisk-llm-<version>-setup.exe`, is 12.0 MB: the 5.6 MB installer with the
6.4 MB release zip appended.

Chats, measured on 2026-12-23 with a chat of 1,000 messages and a server that streams a
36 KB reply (prose, 250 lines of code, a table of 250 rows) at 200 tokens a second:

| Measure | Drawn whole | Drawn in strips |
|---|---|---|
| Private working set with the chat open (limit 120 MB) | 23 MB | 24 MB |
| Private working set while the reply streams | 47 MB | 21 MB |
| UI processor time over 30 s of streaming | 60% of one core | 17% of one core |

Other builds were running during these, so read them as a comparison, not as absolute
numbers. Replies are drawn in strips (a list item, a table row, 32 lines of code), and
only the strips on screen are laid out.

The scrollbar of a conversation goes by estimated heights. Measuring every message to know
them exactly took a chat of 1,000 messages from 25 to 98 MB.

The text cursor blinks for four seconds after the last key and then stays on, so an idle window
draws nothing.

The measured window opens in front and takes the keyboard. Moving the mouse over it or
typing during the 10 idle seconds makes it draw, and the idle CPU line then reads in the
hundreds of millions of cycles; such a run is repeated with hands off.

## Dependencies

What each dependency added to the release binary when it came in:

| Dependency | Adds | Why |
|---|---|---|
| `rusqlite` with SQLite bundled | 1.8 MB | The model list and chats (ADR 0006). The same SQLite on every machine. |
| `pulldown-cmark` without its HTML writer | 0.4 MB | Replies as Markdown. The parser Litebrisk IDE already uses for long documents; the alternatives either render HTML or pull in a syntax highlighter. |
| `reqwest`, `rustls` on `ring`, `zip` with Deflate only | 2.3 MB | Downloading and unpacking the runtime (ADR 0003, 0007). Tokio, hyper and ring were already in the build through GPUI; `aws-lc-rs` is left out. |
| `pdf-extract` | about 1.2 MB with the rest of the change | The text of a PDF attached to a chat (ADR 0024). Nothing of it runs in the app's own process. |

## How

`cargo xtask budget [--build] [--exe PATH] [--runs N]`

- Startup runs from the process creation time the system records to the moment the main
  window is visible. The first frame follows within a few milliseconds; an exact first-frame
  time needs a probe inside the app.
- Idle memory is the private working set: what Task Manager shows as "Memory". The full
  working set, shared pages included, is printed next to it.
- Idle CPU is the processor cycles all threads of the process use in 10 s while nothing
  happens (`QueryProcessCycleTime`). CPU times from `GetProcessTimes` advance in 15.6 ms
  steps and cannot tell a quiet app from one that wakes a few times a second.

The inference runtime is a separate process and is not part of these numbers. Its memory
is reported in the app next to the model that uses it.

## Idle

Unpatched GPUI 0.2.2 woke the UI thread on every display refresh: 238 M cycles per 10 s
with nothing on screen changing, against 0.0–0.8 M with the fix. The patched copy in `third_party/gpui` ticks only while a
window has something to draw (see `PATCHES.md` there). Checked with a probe app: no draws
while idle, one draw per update from a background task, 60 draws per second during an
animation, draws on mouse input and resize, and none again once it all stops.
