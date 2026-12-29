//! Operating-system services the rest of the workspace needs: process memory and windows, job
//! objects that end child processes together with the app, system memory and graphics
//! adapters.
//!
//! Windows only for now. Every `unsafe` block in the workspace lives in this crate.

#![cfg_attr(
    windows,
    expect(
        unsafe_code,
        reason = "Windows API calls; each block states why it is sound"
    )
)]

#[cfg(not(windows))]
compile_error!("Litebrisk LLM runs on Windows only for now; see docs/architecture.md.");

mod handle;

pub mod credential;
pub mod disk;
pub mod gpu;
pub mod install;
pub mod job;
pub mod listener;
pub mod memory;
pub mod process;
pub mod secret;
pub mod system;
pub mod taskbar;
pub mod window;
