# gpui 0.2.2, patched

GPUI from https://github.com/zed-industries/zed (`gpui` on crates.io), Apache-2.0,
release 0.2.2 without its examples, plus the changes below. The workspace uses it through
`[patch.crates-io]` in the root `Cargo.toml`. `README.md` is GPUI's own; the crate's docs
include it.

`App::window_invalidators_by_entity` kept an entry for every entity that was ever drawn or
notified, released ones too. In a long session the map grows by a few kilobytes a minute and
never shrinks. `src/app.rs` now removes an entry when no window tracks the entity any more,
when a notified entity has no window, and when the entity is released. The changed lines are
marked `patch:`.

On Windows a thread waited for every display refresh and invalidated every window, so the
UI thread woke 60 to 144 times a second even when nothing changed. The thread now waits
for a `FrameDemand` (`src/platform/windows/vsync.rs`) before each tick. A window asks for
a tick when it receives any message but `WM_PAINT` and when it presents a frame; the
platform window asks when a task is dispatched to the main thread. A tick that draws
nothing asks for nothing, so the thread sleeps until the next message. Animation keeps
ticking because every animated frame presents. A lost GPU device is noticed at the next
tick instead of within one refresh. Changed lines in `platform.rs`, `window.rs`,
`events.rs` and `vsync.rs` are marked `patch:`.

Windows sends mouse moves to the window under the pointer when windows around it change,
though the pointer has not moved. GPUI took each one for input, and after input it presents
the active window on every display refresh for a second. `src/platform/windows/events.rs`
now drops a move with the position, button and modifiers of the last one; the pointer
leaving the window clears that memory (`last_mouse_move` in `window.rs`; `MouseMoveEvent`
in `src/interactive.rs` gains `PartialEq`). The changed lines are marked `patch:`.

`src/taffy.rs` spells two literals as `0.0_f32` and `1.0_f32`: as a path dependency GPUI's
warnings show in every build, and the current compiler warns about the untyped ones.

`src/text_system/line_wrapper.rs` broke lines before any character it did not know as part of
a word: `don’t` split at the apostrophe, and a question mark or a closing bracket could start
a line. Typographic apostrophes and closing marks now stay with the word before them. A long
address still breaks at `/` and `&`.

`src/elements/text.rs` kept the first measurement of a line that may not wrap, usually made
before its width was known, so `text_ellipsis` cut such text without an ellipsis. It now
measures again when the width to cut to changes, keeps the runs whole for that second
measurement, cuts only text that does not fit once shaped, and gives a known width as many
lines as an available one. Changed lines are marked `patch:`.

`src/platform/windows/directx_devices.rs` created a Direct3D device to check the adapter,
dropped it and created the same one again. It now keeps the first, which takes 130 to 150 ms
off the start on the reference laptop.

This copy goes once a GPUI release has these fixes.
