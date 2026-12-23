//! Settings > About, with Report a problem: a GitHub issue prefilled with what the app knows
//! about this computer, which the user reads before anything leaves it (plan D14).

use domain::fit::{Device, DeviceUsage};
use domain::report::{self, Card, Facts, Kind, ModelFacts};
use gpui::{
    AnyElement, ClipboardItem, Context, IntoElement, ParentElement, SharedString, Styled, div,
    prelude::FluentBuilder, px,
};
use store::RunOn;

use crate::format;
use crate::runtime_page::RuntimeState;
use crate::shell::{SettingsSection, Shell, secondary, title};
use crate::text::tr;
use crate::widgets::{ButtonKind, button, segment, segments};

const REPOSITORY: &str = "https://github.com/thirisnospoon/litebrisk-llm";
/// The credit the license's additional term asks every copy to show (NOTICE).
const CREDIT: &str = "This software is based on Litebrisk LLM developed by Andrii Yelshyn. \
    Original project: https://github.com/thirisnospoon/litebrisk-llm";

/// What Windows says about the machine, read once off the UI thread.
#[derive(Clone, Default)]
pub(crate) struct Machine {
    windows: Option<String>,
    processor: Option<String>,
    threads: usize,
    memory: u64,
    cards: Vec<Card>,
}

fn read_machine() -> Machine {
    let cards = platform::gpu::adapters()
        .unwrap_or_default()
        .into_iter()
        .map(|a| Card {
            name: a.name,
            dedicated: a.dedicated_memory,
            shared: a.shared_memory,
            driver: a.driver,
        })
        .collect();
    Machine {
        windows: platform::system::windows_version(),
        processor: platform::system::processor(),
        threads: platform::system::processor_threads(),
        memory: platform::memory::system().map_or(0, |m| m.total),
        cards,
    }
}

/// The report being written, if Report a problem is open.
#[derive(Default)]
pub(crate) struct Report {
    kind: Option<Kind>,
    machine: Option<Machine>,
    /// The runtime's exit and redacted log, when the report started from a stopped runtime.
    crash: Option<(String, Vec<String>)>,
}

/// The account name and the profile folder's name, which log lines must not carry.
fn user_names() -> Vec<String> {
    let mut names = Vec::new();
    if let Some(user) = std::env::var_os("USERNAME") {
        names.push(user.to_string_lossy().into_owned());
    }
    if let Some(profile) = std::env::var_os("USERPROFILE")
        && let Some(last) = std::path::Path::new(&profile).file_name()
    {
        names.push(last.to_string_lossy().into_owned());
    }
    names
}

fn redact_all(line: &str) -> String {
    let mut line = report::redact(line, None);
    for name in user_names() {
        line = report::redact(&line, Some(&name));
    }
    line
}

fn usage_lines(devices: &[DeviceUsage]) -> Vec<String> {
    devices
        .iter()
        .map(|d| {
            let device = match &d.device {
                Device::Host => "Memory".to_owned(),
                Device::Gpu(name) => name.clone(),
            };
            format!(
                "{device}: {} weights, {} context, {} compute",
                format::english_bytes(d.usage.weights),
                format::english_bytes(d.usage.context),
                format::english_bytes(d.usage.compute)
            )
        })
        .collect()
}

impl Shell {
    /// Opens Report a problem; `from_crash` adds the stopped runtime's exit and log.
    pub(crate) fn open_report(&mut self, kind: Kind, from_crash: bool, cx: &mut Context<Self>) {
        self.report.kind = Some(kind);
        self.report.crash = if from_crash {
            self.crash().map(|exited| {
                let code = match exited.code {
                    Some(code) => format!("exit code {code} (0x{:08X})", code as u32),
                    None => "no exit code".to_owned(),
                };
                (code, exited.log.iter().map(|l| redact_all(l)).collect())
            })
        } else {
            None
        };
        if self.report.machine.is_none() {
            let read = cx.background_executor().spawn(async { read_machine() });
            cx.spawn(async move |this, cx| {
                let machine = read.await;
                let _ = this.update(cx, |this, cx| {
                    this.report.machine = Some(machine);
                    cx.notify();
                });
            })
            .detach();
        }
        self.open_settings(SettingsSection::About, cx);
        cx.notify();
    }

    fn report_facts(&self, machine: &Machine) -> Facts {
        let runtime = match &self.runtime {
            RuntimeState::Installed(_) => {
                let package = self.runtime_package();
                let backend = match package.backend {
                    runtime::Backend::Cpu => "processor",
                    runtime::Backend::Vulkan => "Vulkan",
                    runtime::Backend::Cuda => "CUDA",
                };
                Some(format!("llama.cpp {}, {backend}", package.build))
            }
            _ => None,
        };
        let runtime_devices = self
            .gpus
            .iter()
            .map(|g| {
                format!(
                    "{}: {}, {}, {} free",
                    g.device,
                    g.name,
                    if g.shared {
                        "shared memory"
                    } else {
                        "own memory"
                    },
                    format::english_bytes(g.free)
                )
            })
            .collect();
        let settings = vec![
            format!(
                "Run on: {}",
                match self.settings.run_on {
                    RunOn::Auto => "automatic",
                    RunOn::Processor => "processor only",
                }
            ),
            format!(
                "Memory limit: {}",
                self.settings
                    .memory_limit_gb
                    .map_or_else(|| "default".to_owned(), |gb| format!("{gb} GB"))
            ),
            format!(
                "Context: {}",
                self.settings
                    .context_tokens
                    .map_or_else(|| "automatic".to_owned(), |t| format!("{t} tokens"))
            ),
        ];
        let model = self
            .loaded_model_id()
            .and_then(|id| self.listed_model(id))
            .or_else(|| self.chat_model())
            .map(|m| ModelFacts {
                name: m.new.name.clone(),
                architecture: m.new.architecture.clone(),
                size_label: m.new.size_label.clone(),
                file_type: m.new.file_type.clone(),
                file_size: m.new.size_bytes,
                context_length: m.new.context_length,
                estimate: self
                    .estimate_for(m.id)
                    .map(|e| {
                        let mut lines = vec![format!("{} tokens of context", e.context)];
                        lines.extend(usage_lines(&e.devices));
                        lines
                    })
                    .unwrap_or_default(),
                measured: usage_lines(&self.measured_for(m.id)),
            });
        let (exit, log) = match &self.report.crash {
            Some((exit, log)) => (Some(exit.clone()), log.clone()),
            None => (None, Vec::new()),
        };
        Facts {
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            windows: machine.windows.clone(),
            processor: machine.processor.clone(),
            threads: machine.threads,
            memory: machine.memory,
            cards: machine.cards.clone(),
            runtime,
            runtime_devices,
            settings,
            model,
            exit,
            log,
        }
    }

    pub(crate) fn about_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(title(tr("About")))
            .child(div().pt(px(8.)).child(SharedString::from(format!(
                "Litebrisk LLM {}",
                env!("CARGO_PKG_VERSION")
            ))))
            .child(secondary(t, "Copyright (C) 2026 Andrii Yelshyn"))
            .child(secondary(
                t,
                tr(
                    "Free software under the GNU General Public License v3.0, with the \
                     additional term in NOTICE. Inference by llama.cpp.",
                ),
            ))
            .child(secondary(t, CREDIT))
            .child(div().flex().gap(px(8.)).child(button(
                "open-project",
                tr("Open the project page"),
                ButtonKind::Secondary,
                t,
                |_, _, cx| cx.open_url(REPOSITORY),
            )))
            .child(
                div()
                    .pt(px(16.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(tr("Report a problem")),
            );
        let Some(kind) = self.report.kind else {
            return section
                .child(secondary(
                    t,
                    tr(
                        "Opens an issue on GitHub with a description of this computer that you \
                         see first. It holds no file paths, no user name and nothing from your \
                         chats.",
                    ),
                ))
                .child(div().flex().child(button(
                    "report-start",
                    tr("Report a problem"),
                    ButtonKind::Secondary,
                    t,
                    cx.listener(|this, _, _, cx| this.open_report(Kind::Other, false, cx)),
                )))
                .into_any_element();
        };
        let choice =
            |id: &'static str, label: &'static str, value: Kind, cx: &mut Context<Self>| {
                segment(
                    id,
                    label,
                    kind == value,
                    t,
                    cx.listener(move |this, _, _, cx| {
                        this.report.kind = Some(value);
                        cx.notify();
                    }),
                )
            };
        section = section.child(
            div().flex().child(
                segments(t)
                    .child(choice(
                        "kind-run",
                        tr("A model does not run"),
                        Kind::ModelDoesNotRun,
                        cx,
                    ))
                    .child(choice(
                        "kind-estimate",
                        tr("Wrong memory estimate"),
                        Kind::WrongEstimate,
                        cx,
                    ))
                    .child(choice("kind-other", tr("Something else"), Kind::Other, cx)),
            ),
        );
        let Some(machine) = &self.report.machine else {
            return section
                .child(secondary(
                    t,
                    tr("Reading what Windows says about this computer\u{2026}"),
                ))
                .into_any_element();
        };
        let text = report::text(&self.report_facts(machine));
        let title_text = match kind {
            Kind::ModelDoesNotRun => "A model does not run",
            Kind::WrongEstimate => "Wrong memory estimate",
            Kind::Other => "",
        };
        let url = report::issue_url(REPOSITORY, kind, title_text, &text);
        let copied = text.clone();
        section
            .child(secondary(
                t,
                tr(
                    "This is everything the report includes. Open on GitHub shows it in an issue \
                     you can edit; nothing is sent until you submit it there, which needs a \
                     GitHub account.",
                ),
            ))
            .child(
                div()
                    .p(px(12.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(t.divider)
                    .font_family(crate::markdown_view::MONO_FONT)
                    .text_size(px(12.))
                    .children(
                        text.lines()
                            .map(|l| div().child(SharedString::from(l.to_owned())))
                            .collect::<Vec<_>>(),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(button(
                        "report-open",
                        tr("Open on GitHub"),
                        ButtonKind::Primary,
                        t,
                        move |_, _, cx| cx.open_url(&url),
                    ))
                    .child(button(
                        "report-copy",
                        tr("Copy"),
                        ButtonKind::Secondary,
                        t,
                        move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                        },
                    ))
                    .child(button(
                        "report-close",
                        tr("Cancel"),
                        ButtonKind::Secondary,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.report.kind = None;
                            this.report.crash = None;
                            cx.notify();
                        }),
                    )),
            )
            .when(self.report.crash.is_some(), |d| {
                d.child(secondary(
                    t,
                    tr(
                        "llama.cpp's last log lines are included, with file paths and your user \
                         name taken out.",
                    ),
                ))
            })
            .into_any_element()
    }
}
