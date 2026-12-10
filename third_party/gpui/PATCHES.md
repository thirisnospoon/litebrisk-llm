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

`src/taffy.rs` spells two literals as `0.0_f32` and `1.0_f32`: as a path dependency GPUI's
warnings show in every build, and the current compiler warns about the untyped ones.

This copy goes once a GPUI release has both fixes.
