//! Settings > Runtime: installing llama.cpp, and Settings > Network: working offline.

use std::path::PathBuf;

use futures::StreamExt;
use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement, SharedString, Styled, div, px, relative,
};
use net::{Cancel, DownloadError, Progress};
use runtime::{CPU, InstallError, Package, Stage, VULKAN, for_machine};

use crate::format;
use crate::shell::{SettingsSection, Shell, secondary, title};
use crate::widgets::{ButtonKind, button, checkbox};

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

    fn cancel_install(&mut self) {
        if let RuntimeState::Installing { cancel, .. } = &self.runtime {
            cancel.cancel();
        }
    }

    pub(crate) fn runtime_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        let package = match &self.runtime {
            RuntimeState::Installed(dir) if dir.ends_with(CPU.dir_name()) => &CPU,
            _ => self.runtime_package(),
        };
        let mut page = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(title("Runtime"))
            .child(div().pt(px(8.)).child(
                "Models run in llama.cpp, a separate program that is downloaded once from \
                 GitHub.",
            ))
            .child(secondary(
                t,
                SharedString::from(format!(
                    "llama.cpp build {}, {}. MIT license.",
                    package.build.trim_start_matches('b'),
                    if package.backend == runtime::Backend::Vulkan {
                        "for graphics cards (Vulkan) and the processor"
                    } else {
                        "for the processor (CPU)"
                    }
                )),
            ));
        if let Some(error) = &self.runtime_error {
            page = page.child(
                div()
                    .mt(px(8.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .bg(t.error_bg)
                    .text_color(t.error)
                    .child(error.clone()),
            );
        }
        let status = div().pt(px(16.)).flex().flex_col().gap(px(8.));
        let status = match &self.runtime {
            RuntimeState::Checking => status,
            RuntimeState::Missing { downloaded } if self.settings.work_offline => status
                .child(secondary(
                    t,
                    if *downloaded > 0 {
                        "Part of the runtime is downloaded. Work offline is on, so the rest \
                         cannot be fetched."
                    } else {
                        "Not installed. Work offline is on, so it cannot be downloaded."
                    },
                ))
                .child(div().flex().child(button(
                    "runtime-network",
                    "Network settings",
                    ButtonKind::Secondary,
                    t,
                    cx.listener(|this, _, _, cx| this.open_settings(SettingsSection::Network, cx)),
                ))),
            RuntimeState::Missing { downloaded } => {
                let left = package.size.saturating_sub(*downloaded);
                let label = if *downloaded > 0 {
                    format!("Resume download ({} left)", format::bytes(left))
                } else {
                    format!("Download ({})", format::bytes(package.size))
                };
                status
                    .child(div().flex().child(button(
                        "runtime-download",
                        label,
                        ButtonKind::Primary,
                        t,
                        cx.listener(|this, _, _, cx| this.install_runtime(cx)),
                    )))
                    .child(secondary(
                        t,
                        SharedString::from(format!(
                            "From github.com. Takes {} on disk once unpacked.",
                            format::bytes(package.unpacked)
                        )),
                    ))
            }
            RuntimeState::Installing {
                stage: Stage::Downloading(Progress { done, total }),
                ..
            } => {
                let fraction = if *total == 0 {
                    0.
                } else {
                    *done as f32 / *total as f32
                };
                status
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div()
                                    .w(px(320.))
                                    .h(px(6.))
                                    .rounded(px(3.))
                                    .bg(t.press)
                                    .child(
                                        div()
                                            .h_full()
                                            .rounded(px(3.))
                                            .bg(t.fill)
                                            .w(relative(fraction.clamp(0., 1.))),
                                    ),
                            )
                            .child(button(
                                "runtime-cancel",
                                "Cancel",
                                ButtonKind::Secondary,
                                t,
                                cx.listener(|this, _, _, _| this.cancel_install()),
                            )),
                    )
                    .child(secondary(
                        t,
                        SharedString::from(format!(
                            "Downloading: {} of {}",
                            format::bytes(*done),
                            format::bytes(*total)
                        )),
                    ))
            }
            RuntimeState::Installing {
                stage: Stage::Unpacking,
                ..
            } => status.child(div().child("Unpacking...")),
            RuntimeState::Installed(dir) => {
                let dir = dir.clone();
                let mut status =
                    status
                        .child(div().child("\u{2713} Installed"))
                        .child(div().flex().child(button(
                            "runtime-show",
                            "Show in folder",
                            ButtonKind::Secondary,
                            t,
                            move |_, _, cx: &mut App| cx.open_with_system(&dir),
                        )));
                if self.gpu_support_missing() && !self.settings.work_offline {
                    status = status
                        .child(div().pt(px(8.)).child(
                            "This computer has a graphics card. With graphics card support, \
                             models read long messages several times faster and write \
                             replies faster.",
                        ))
                        .child(div().flex().child(button(
                            "runtime-upgrade",
                            format!(
                                "Install graphics card support ({})",
                                format::bytes(VULKAN.size)
                            ),
                            ButtonKind::Primary,
                            t,
                            cx.listener(|this, _, _, cx| this.install_runtime(cx)),
                        )));
                }
                status
            }
        };
        page.child(status).into_any_element()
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
