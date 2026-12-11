//! Installing llama.cpp when it is first needed, and Settings > Network: working offline.

use std::path::PathBuf;

use futures::StreamExt;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div, px};
use net::{Cancel, DownloadError, Progress};
use runtime::{CPU, InstallError, Package, Stage, VULKAN, for_machine};

use crate::format;
use crate::shell::{Shell, secondary, title};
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

impl Shell {
    /// The runtime package for this computer (ADR 0009).
    pub(crate) fn runtime_package(&self) -> &'static Package {
        for_machine(self.has_gpu)
    }

    /// Looks for a graphics adapter, the runtime on disk and a download to resume.
    pub(crate) fn check_runtime(&mut self, cx: &mut Context<Self>) {
        self.runtime = RuntimeState::Checking;
        let layout = self.layout.clone();
        let check = cx.background_executor().spawn(async move {
            // Listing adapters can fail on a machine without a graphics driver; the processor
            // runtime is the answer then.
            let has_gpu = platform::gpu::adapters().is_ok_and(|a| !a.is_empty());
            let wanted = for_machine(has_gpu);
            let vulkan = layout.installed(&VULKAN);
            let cpu = layout.installed(&CPU);
            if let (Some(_), Some(old)) = (&vulkan, &cpu) {
                // The Vulkan runtime holds everything the processor one does. Nothing runs
                // from the old folder yet: this check comes before any model loads.
                let _ = std::fs::remove_dir_all(old);
            }
            let installed = vulkan.or(cpu);
            (has_gpu, installed, layout.downloaded(wanted))
        });
        cx.spawn(async move |this, cx| {
            let (has_gpu, installed, downloaded) = check.await;
            let _ = this.update(cx, |this, cx| {
                this.has_gpu = has_gpu;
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
                total: package.size,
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
            .child(title("Network"))
            .child(div().pt(px(8.)).child(
                "Litebrisk LLM connects to the internet only to download something you \
                     asked for, such as the runtime from github.com. It sends nothing about \
                     you or your chats.",
            ))
            .child(div().pt(px(8.)).flex().child(checkbox(
                "work-offline",
                "Work offline",
                self.settings.work_offline,
                t,
                cx.listener(|this, _, _, cx| {
                    let offline = !this.settings.work_offline;
                    this.set_work_offline(offline, cx);
                }),
            )))
            .child(secondary(
                t,
                "No connections at all. Models and the runtime already on this computer keep \
                 working.",
            ))
            .into_any_element()
    }

    fn set_work_offline(&mut self, offline: bool, cx: &mut Context<Self>) {
        self.settings.work_offline = offline;
        self.net.set_offline(offline);
        if offline {
            self.cancel_install();
        }
        self.save_settings(cx);
        cx.notify();
    }
}
