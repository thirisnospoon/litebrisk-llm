# 0001. UI on GPUI, no component library

Accepted, 2026-12-09.

## Decision

The UI is written in Rust on GPUI, pinned to an exact crates.io release (`=0.2.2`). The app
draws with its own small set of widgets. There is no component library on top of GPUI.

GPUI is patched in `third_party/gpui` for a memory leak and for idle wakeups on Windows
(see `PATCHES.md` there). The copy goes once a release has the fixes.

## Why

The budget (docs/budget.md) asks for a window that costs tens of megabytes and starts in
under half a second. An empty GPUI window measured 4.6 MB on disk, 226 ms to a visible
window, 18 MB private memory and no CPU use while idle. GPUI draws on the GPU through
DirectX, shapes text with DirectWrite, and handles long scrolling lists without a retained
widget tree.

The UI needs about ten widgets: buttons, a text input, a list, a memory bar, a progress bar,
a menu. Writing them is less code than keeping up with a library's API.

## Rejected

- WebView2 (Tauri and similar): the WebView2 runtime is several processes and well over
  100 MB before the app draws anything.
- gpui-component: dozens of dependencies and frequent breaking changes, for widgets this app
  mostly does not use.
- egui: immediate mode, no platform text shaping, weaker IME and accessibility.
- Slint: GPL or a royalty-free license with attribution terms; this project was
  MIT OR Apache-2.0 when the choice was made (it is GPL-3.0 since 0.3.0).
- Win32 or WinUI directly: ties every view to one platform and to a large binding layer.

## Consequences

- GPUI 0.x breaks its API between releases. The pin keeps builds reproducible; an update is
  a deliberate change with the budget run before and after.
- Every GPUI update means carrying our patches forward, or dropping them once upstream has
  the same fixes. The idle CPU check in `cargo xtask budget` catches a lost fix.
- Accessibility depends on what GPUI exposes, which today is little. Every state that a color
  shows is also shown in text.
