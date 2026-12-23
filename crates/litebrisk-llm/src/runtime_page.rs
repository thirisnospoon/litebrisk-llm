//! Installing llama.cpp when it is first needed, and Settings > Network: working offline.

use std::path::PathBuf;

use futures::StreamExt;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div, px};
use net::{Cancel, DownloadError, Progress};
use runtime::{CPU, CUDA, InstallError, Package, Stage, VULKAN, for_machine};

use crate::format;
use crate::shell::{Shell, secondary, title};
use crate::text::tr;
use crate::widgets::checkbox;

pub(crate) enum RuntimeState {
    Checking,
    Missing {
        /// Bytes a stopped download left, to resume from.
        downloaded: u64,
    },
    Installing {
        stage: Stage,
        cancel: Cancel,
    },
    Installed(PathBuf),
}

/// The NVIDIA driver release, such as 581, from the version Windows reports for it, such as
/// "32.0.15.8129": the last digit of the third part and the fourth part spell "58129".
pub(crate) fn nvidia_release(version: &str) -> Option<u32> {
    let parts: Vec<u32> = version
        .split('.')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    let [_, _, third, fourth] = parts[..] else {
        return None;
    };
    (fourth < 10_000).then(|| ((third % 10) * 10_000 + fourth) / 100)
}

/// The package wanted: CUDA when it is turned on and an NVIDIA card is there, otherwise the
/// one for this computer (ADR 0003, 0009).
fn wanted(cuda: bool, nvidia: bool, has_gpu: bool) -> &'static Package {
    if cuda && nvidia {
        &CUDA
    } else {
        for_machine(has_gpu)
    }
}

impl Shell {
    /// The runtime package for this computer and the settings.
    pub(crate) fn runtime_package(&self) -> &'static Package {
        wanted(self.settings.cuda, self.nvidia.is_some(), self.has_gpu)
    }

    /// Looks for a graphics adapter, the runtime on disk and a download to resume.
    pub(crate) fn check_runtime(&mut self, cx: &mut Context<Self>) {
        self.runtime = RuntimeState::Checking;
        let layout = self.layout.clone();
        let cuda = self.settings.cuda;
        let check = cx.background_executor().spawn(async move {
            // Listing adapters can fail on a machine without a graphics driver; the processor
            // runtime is the answer then.
            let adapters = platform::gpu::adapters().unwrap_or_default();
            let has_gpu = !adapters.is_empty();
            let nvidia = adapters
                .iter()
                .find(|a| a.vendor == platform::gpu::Vendor::Nvidia)
                .map(|a| a.driver.as_deref().and_then(nvidia_release));
            let wanted = wanted(cuda, nvidia.is_some(), has_gpu);
            let vulkan = layout.installed(&VULKAN);
            let cpu = layout.installed(&CPU);
            if let (Some(_), Some(old)) = (&vulkan, &cpu) {
                // The Vulkan runtime holds everything the processor one does. Nothing runs
                // from the old folder yet: this check comes before any model loads.
                let _ = std::fs::remove_dir_all(old);
            }
            // The wanted runtime if it is there, else one that works until it is.
            // CUDA holds the processor backends too, so it serves after CUDA is turned off.
            let installed = layout
                .installed(wanted)
                .or(vulkan)
                .or_else(|| layout.installed(&CUDA))
                .or(cpu);
            (has_gpu, nvidia, installed, layout.downloaded(wanted))
        });
        cx.spawn(async move |this, cx| {
            let (has_gpu, nvidia, installed, downloaded) = check.await;
            let _ = this.update(cx, |this, cx| {
                this.has_gpu = has_gpu;
                this.nvidia = nvidia;
                if matches!(this.runtime, RuntimeState::Checking) {
                    this.runtime = match installed {
                        Some(dir) => RuntimeState::Installed(dir),
                        None => RuntimeState::Missing { downloaded },
                    };
                    cx.notify();
                    this.estimate_next(cx);
                }
            });
        })
        .detach();
    }

    /// Installs the runtime for this computer: when none is installed, or to add graphics
    /// card support to a processor-only one.
    pub(crate) fn install_runtime(&mut self, cx: &mut Context<Self>) {
        let downloaded = match &self.runtime {
            RuntimeState::Missing { downloaded } => *downloaded,
            RuntimeState::Installed(_) if self.gpu_support_missing() => {
                self.layout.downloaded(self.runtime_package())
            }
            _ => return,
        };
        let package = self.runtime_package();
        let cancel = Cancel::new();
        let (progress, mut stages) = futures::channel::mpsc::unbounded();
        let install = cx.background_executor().spawn(runtime::install(
            &self.net,
            &self.layout,
            package,
            move |stage| {
                let _ = progress.unbounded_send(stage);
            },
            &cancel,
        ));
        self.runtime = RuntimeState::Installing {
            stage: Stage::Downloading(Progress {
                done: downloaded,
                total: package.size(),
            }),
            cancel,
        };
        self.runtime_error = None;
        cx.notify();

        // Progress arrives at most ten times a second; the stream ends with the install.
        cx.spawn(async move |this, cx| {
            while let Some(stage) = stages.next().await {
                let updated = this.update(cx, |this, cx| {
                    if let RuntimeState::Installing { stage: shown, .. } = &mut this.runtime {
                        *shown = stage;
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let result = install.await;
            let _ = this.update(cx, |this, cx| this.runtime_installed(result, cx));
        })
        .detach();
    }

    fn runtime_installed(&mut self, result: Result<PathBuf, InstallError>, cx: &mut Context<Self>) {
        match result {
            Ok(dir) => {
                self.runtime = RuntimeState::Installed(dir);
                // Another runtime can place models differently.
                self.replan(cx);
            }
            Err(InstallError::Download(DownloadError::Cancelled)) => self.check_runtime(cx),
            Err(error) => {
                self.runtime_error = Some(format::sentence(&error.to_string()).into());
                self.check_runtime(cx);
            }
        }
        cx.notify();
    }

    /// Turns CUDA on or off: the runtime is looked for again, and plans are made anew for
    /// it. A model already loaded keeps running until it unloads.
    pub(crate) fn set_cuda(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.settings.cuda == on {
            return;
        }
        self.cancel_install();
        self.settings.cuda = on;
        self.save_settings(cx);
        self.check_runtime(cx);
        self.replan(cx);
        cx.notify();
    }

    /// Deletes the installed runtime, which failed to load a file of its own, and offers the
    /// download again. Only while nothing runs from it.
    pub(crate) fn reinstall_runtime(&mut self, cx: &mut Context<Self>) {
        let RuntimeState::Installed(dir) = &self.runtime else {
            return;
        };
        if self.loaded_model_id().is_some() {
            return;
        }
        let dir = dir.clone();
        self.runtime = RuntimeState::Checking;
        let removed = cx
            .background_executor()
            .spawn(async move { std::fs::remove_dir_all(&dir) });
        cx.spawn(async move |this, cx| {
            let removed = removed.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = removed {
                    this.runtime_error =
                        Some(tr!("The old llama.cpp could not be deleted: {error}.", error).into());
                }
                this.check_runtime(cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn cancel_install(&mut self) {
        if let RuntimeState::Installing { cancel, .. } = &self.runtime {
            cancel.cancel();
        }
    }

    pub(crate) fn network_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(title(tr("Network")))
            .child(div().pt(px(8.)).child(tr(
                "Litebrisk LLM connects to the internet only to download something you asked \
                 for, such as llama.cpp from github.com. It sends nothing about you or your \
                 chats.",
            )))
            .child(div().pt(px(8.)).flex().child(checkbox(
                "work-offline",
                tr("Work offline"),
                self.settings.work_offline,
                t,
                cx.listener(|this, _, _, cx| {
                    let offline = !this.settings.work_offline;
                    this.set_work_offline(offline, cx);
                }),
            )))
            .child(secondary(
                t,
                tr(
                    "No connections at all. Models and llama.cpp already on this computer keep \
                     working.",
                ),
            ))
            .child(self.hf_section(cx))
            .into_any_element()
    }

    fn set_work_offline(&mut self, offline: bool, cx: &mut Context<Self>) {
        self.settings.work_offline = offline;
        self.net.set_offline(offline);
        if offline {
            self.cancel_install();
            // New connections are refused from now on; one already open would go on.
            self.stop_remote_reply();
        }
        self.save_settings(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_driver_versions_read_as_releases() {
        assert_eq!(nvidia_release("32.0.15.8129"), Some(581));
        assert_eq!(nvidia_release("31.0.15.5222"), Some(552));
        assert_eq!(nvidia_release("32.0.15.9000"), Some(590));
        assert_eq!(nvidia_release("32.0.15"), None);
        assert_eq!(nvidia_release("a.b.c.d"), None);
    }

    #[test]
    fn cuda_is_wanted_only_when_on_and_there_is_an_nvidia_card() {
        assert!(std::ptr::eq(wanted(true, true, true), &CUDA));
        assert!(std::ptr::eq(wanted(true, false, true), &VULKAN));
        assert!(std::ptr::eq(wanted(false, true, true), &VULKAN));
        assert!(std::ptr::eq(wanted(false, false, false), &CPU));
    }
}
