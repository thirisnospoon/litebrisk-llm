//! The setup window: the logo on a gradient in the product's colors on the left, the steps
//! on the right. Install: Welcome (one click with sensible defaults), Customize (folder and
//! shortcuts), Installing, Done. Uninstall: confirm, Removing, Done. Modify: Customize,
//! Done. Nothing moves while the window waits; only the progress bar does while it works.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt, Context, FontWeight, Hsla, Image, ImageFormat, SharedString, Window,
    WindowControlArea, div, img, linear_color_stop, linear_gradient, px, rgb, rgba,
};
use platform::install::{self, Options};
use update::PRODUCT;

use crate::ops;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Install,
    Uninstall,
    Modify,
}

#[derive(Debug, Clone, PartialEq)]
enum Page {
    Welcome,
    Customize,
    Busy,
    Done,
    Failed(String),
}

/// Written by the worker thread: the fraction done, the current step and at the end the
/// result.
#[derive(Debug, Clone, Default)]
struct Work {
    fraction: f32,
    step: String,
    result: Option<Result<(), String>>,
}

pub(crate) struct Setup {
    mode: Mode,
    page: Page,
    dir: PathBuf,
    options: Options,
    /// The installed version, for "Update" wording.
    existing: Option<String>,
    work: Arc<Mutex<Work>>,
    /// The bar as drawn, easing toward the reported fraction.
    shown: f32,
    launch: bool,
    /// Copies of the app running from the folder: the step waits for them.
    blocked: usize,
    /// Where the data folder is and its size, for the uninstall pages.
    data: Option<(PathBuf, u64)>,
    logo: Arc<Image>,
}

// The palette, from the logo: deep indigo through violet and magenta to coral.
fn indigo() -> Hsla {
    rgb(0x2a1564).into()
}
fn magenta() -> Hsla {
    rgb(0xb23f7c).into()
}
fn violet() -> Hsla {
    rgb(0x7b3fd6).into()
}
fn coral() -> Hsla {
    rgb(0xec7171).into()
}
fn surface() -> Hsla {
    rgb(0x131118).into()
}
fn card() -> Hsla {
    rgb(0x1c1923).into()
}
fn card_hover() -> Hsla {
    rgb(0x252030).into()
}
fn line() -> Hsla {
    rgb(0x2f2938).into()
}
fn text() -> Hsla {
    rgb(0xf1eef6).into()
}
fn muted() -> Hsla {
    rgb(0x9d96ab).into()
}
fn tint() -> Hsla {
    rgb(0xf3b0c4).into()
}
fn danger() -> Hsla {
    rgb(0xf0525f).into()
}

/// Segoe MDL2 Assets, on Windows 10 and 11, for the few glyphs.
const ICONS: &str = "Segoe MDL2 Assets";
const UI: &str = "Segoe UI";

fn glyph(code: &'static str, size: f32, color: Hsla) -> gpui::Div {
    div()
        .font_family(ICONS)
        .text_size(px(size))
        .text_color(color)
        .child(code)
}

fn lock(work: &Mutex<Work>) -> MutexGuard<'_, Work> {
    work.lock().unwrap_or_else(|e| e.into_inner())
}

impl Setup {
    pub(crate) fn new(mode: Mode, _cx: &mut Context<Self>) -> Self {
        let existing = install::installed(&PRODUCT);
        let dir = existing
            .as_ref()
            .map(|i| i.dir.clone())
            .or_else(|| install::default_dir(&PRODUCT))
            .unwrap_or_else(|| PathBuf::from(r"C:\Litebrisk LLM"));
        let options = existing.as_ref().map(|i| i.options).unwrap_or_default();
        let data = (mode == Mode::Uninstall)
            .then(ops::data_folder)
            .flatten()
            .map(|d| {
                let kb = install::size_kb(&d);
                (d, kb)
            });
        Self {
            mode,
            page: if mode == Mode::Modify {
                Page::Customize
            } else {
                Page::Welcome
            },
            dir,
            options,
            existing: existing.map(|i| i.version),
            work: Arc::default(),
            shown: 0.,
            launch: true,
            blocked: 0,
            data,
            logo: Arc::new(Image::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../../assets/litebrisk-llm.png").to_vec(),
            )),
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.blocked = platform::process::running_from(&self.dir, PRODUCT.exe).len();
        if self.blocked > 0 {
            cx.notify();
            return;
        }
        self.page = Page::Busy;
        self.shown = 0.;
        *lock(&self.work) = Work {
            step: "Starting".into(),
            ..Work::default()
        };
        let (mode, dir, options) = (self.mode, self.dir.clone(), self.options);
        let version = self
            .existing
            .clone()
            .unwrap_or_else(|| ops::VERSION.to_owned());
        let work = self.work.clone();
        std::thread::spawn(move || {
            let report = |fraction: f32, step: &str| {
                let mut w = lock(&work);
                w.fraction = fraction;
                w.step = step.to_owned();
            };
            let result = match mode {
                Mode::Install => ops::install(&dir, options, &report),
                Mode::Modify => ops::modify(&dir, &version, options, &report),
                Mode::Uninstall => ops::uninstall(&dir, &report),
            };
            lock(&work).result = Some(result);
        });
        // Redraw while the work runs: the bar eases toward the reported fraction.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let going = this
                    .update(cx, |this, cx| {
                        let w = lock(&this.work).clone();
                        this.shown += (w.fraction - this.shown) * 0.15;
                        if let Some(result) = w.result.filter(|_| this.shown > 0.985) {
                            this.page = match result {
                                Ok(()) => Page::Done,
                                Err(e) => Page::Failed(e),
                            };
                            this.shown = 1.;
                        }
                        cx.notify();
                        this.page == Page::Busy
                    })
                    .unwrap_or(false);
                if !going {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Install here".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = answer.await
                && let Some(picked) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| {
                    // A parent folder gets a folder of the app's own, as installers do.
                    this.dir = if picked
                        .file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case(PRODUCT.name))
                    {
                        picked
                    } else {
                        picked.join(PRODUCT.name)
                    };
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Install && self.launch && self.page == Page::Done {
            ops::launch(&self.dir);
        }
        window.remove_window();
        cx.quit();
    }

    fn hero(&self, compact: bool) -> impl IntoElement {
        let orb = |size: f32, x: f32, y: f32, color: u32| {
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .size(px(size))
                .rounded_full()
                .bg(rgba(color))
        };
        let (title, line) = match self.mode {
            Mode::Install if self.existing.is_some() => (
                "Update Litebrisk LLM",
                "Your models, chats and settings stay as they are.",
            ),
            Mode::Install => (
                "Litebrisk LLM",
                "Run language models on your own computer, offline.",
            ),
            Mode::Uninstall => ("Litebrisk LLM", "Your models and chats are not deleted."),
            Mode::Modify => ("Litebrisk LLM", "Change where Litebrisk LLM shows up."),
        };
        let version = if self.mode == Mode::Install {
            ops::VERSION.to_owned()
        } else {
            self.existing.clone().unwrap_or_default()
        };
        div()
            .relative()
            .w(px(if compact { 240. } else { 300. }))
            .h_full()
            .flex_none()
            .overflow_hidden()
            .bg(linear_gradient(
                155.,
                linear_color_stop(indigo(), 0.),
                linear_color_stop(magenta(), 1.),
            ))
            .child(orb(260., -100., -80., 0x7b3fd655))
            .child(orb(240., 140., 300., 0xf1827155))
            .child(orb(110., 200., 50., 0xffffff14))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(160.))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(rgba(0x00000000), 0.),
                        linear_color_stop(rgba(0x00000055), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top_0()
                    .h(px(40.))
                    .occlude()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                div()
                    .absolute()
                    .left(px(if compact { 28. } else { 34. }))
                    .right(px(24.))
                    .top(px(if compact { 64. } else { 104. }))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .child(img(self.logo.clone()).size(px(88.)))
                    .child(
                        div()
                            .text_size(px(32.))
                            .line_height(px(38.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(gpui::white())
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(21.))
                            .text_color(rgba(0xffffffcc))
                            .child(line),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .left(px(34.))
                    .bottom(px(26.))
                    .flex()
                    .gap(px(8.))
                    .items_center()
                    .when(!version.is_empty(), |d| {
                        d.child(
                            div()
                                .px(px(10.))
                                .py(px(3.))
                                .rounded_full()
                                .bg(rgba(0xffffff22))
                                .text_size(px(12.))
                                .text_color(gpui::white())
                                .child(format!("v{version}")),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgba(0xffffffaa))
                            .child("Open source, MIT or Apache-2.0"),
                    ),
            )
    }

    fn caption(&self) -> impl IntoElement {
        let button =
            |id: &'static str, area: WindowControlArea, code: &'static str, hover: Hsla| {
                div()
                    .id(id)
                    .occlude()
                    .w(px(46.))
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .window_control_area(area)
                    .hover(move |s| s.bg(hover))
                    .child(glyph(code, 10., muted()))
            };
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(32.))
            .flex()
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .occlude()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(button(
                "min",
                WindowControlArea::Min,
                "\u{E921}",
                card_hover(),
            ))
            .child(button(
                "close",
                WindowControlArea::Close,
                "\u{E8BB}",
                rgb(0xc42b1c).into(),
            ))
    }

    fn primary(
        &self,
        id: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        div()
            .id(id)
            .h(px(40.))
            .px(px(24.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .bg(linear_gradient(
                100.,
                linear_color_stop(violet(), 0.),
                linear_color_stop(coral(), 1.),
            ))
            .shadow_lg()
            .hover(|s| s.opacity(0.92))
            .active(|s| s.opacity(0.8))
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(gpui::white())
            .child(label)
            .on_click(cx.listener(move |this, _, window, cx| on(this, window, cx)))
    }

    fn secondary(
        &self,
        id: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        div()
            .id(id)
            .h(px(40.))
            .px(px(18.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .cursor_pointer()
            .text_size(px(14.))
            .text_color(muted())
            .hover(|s| s.text_color(text()).bg(card()))
            .child(label)
            .on_click(cx.listener(move |this, _, window, cx| on(this, window, cx)))
    }

    fn switch(on: bool) -> impl IntoElement {
        div()
            .w(px(38.))
            .h(px(22.))
            .rounded_full()
            .flex_none()
            .p(px(3.))
            .flex()
            .when(on, |d| {
                d.justify_end().bg(linear_gradient(
                    90.,
                    linear_color_stop(violet(), 0.),
                    linear_color_stop(coral(), 1.),
                ))
            })
            .when(!on, |d| d.bg(line()))
            .child(div().size(px(16.)).rounded_full().bg(gpui::white()))
    }

    fn toggle_card(
        id: &'static str,
        code: &'static str,
        title: &'static str,
        note: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        flip: fn(&mut Options),
    ) -> impl IntoElement {
        div()
            .id(id)
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(14.))
            .px(px(14.))
            .py(px(12.))
            .rounded(px(8.))
            .bg(card())
            .border_1()
            .border_color(if on {
                rgba(0xec717166)
            } else {
                rgba(0x00000000)
            })
            .cursor_pointer()
            .hover(|s| s.bg(card_hover()))
            .child(
                div()
                    .size(px(34.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_none()
                    .bg(if on {
                        rgba(0xb23f7c33)
                    } else {
                        rgba(0xffffff0d)
                    })
                    .child(glyph(code, 16., if on { tint() } else { muted() })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(text())
                            .child(title),
                    )
                    .child(div().text_size(px(12.)).text_color(muted()).child(note)),
            )
            .child(Self::switch(on))
            .on_click(cx.listener(move |this, _, _, cx| {
                flip(&mut this.options);
                cx.notify();
            }))
    }

    fn checkbox(
        id: &'static str,
        on: bool,
        label: &'static str,
        cx: &mut Context<Self>,
        flip: fn(&mut Self),
    ) -> impl IntoElement {
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(10.))
            .cursor_pointer()
            .child(
                div()
                    .size(px(18.))
                    .rounded(px(5.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(on, |d| {
                        d.bg(magenta()).child(glyph("\u{E73E}", 11., gpui::white()))
                    })
                    .when(!on, |d| d.border_1().border_color(line())),
            )
            .child(div().text_size(px(14.)).text_color(text()).child(label))
            .on_click(cx.listener(move |this, _, _, cx| {
                flip(this);
                cx.notify();
            }))
    }

    fn heading(title: impl Into<SharedString>, sub: impl Into<SharedString>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(text())
                    .child(title.into()),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(muted())
                    .child(sub.into()),
            )
    }

    fn blocked_note(&self) -> Option<impl IntoElement> {
        (self.blocked > 0).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(8.))
                .bg(rgba(0xf0525f1f))
                .child(glyph("\u{E7BA}", 14., danger()))
                .child(
                    div()
                        .text_size(px(14.))
                        .text_color(text())
                        .child("Litebrisk LLM is running. Close it, then try again."),
                )
        })
    }

    /// Where the models and chats are, and that they stay.
    fn data_note(&self) -> Option<impl IntoElement> {
        let (dir, kb) = self.data.as_ref()?;
        Some(
            div()
                .flex()
                .items_start()
                .gap(px(10.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(8.))
                .bg(card())
                .child(glyph("\u{E8B7}", 15., muted()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.))
                        .line_height(px(19.))
                        .text_color(text())
                        .child(format!(
                            "Your models, chats and settings ({}) stay in {}. Delete that \
                             folder yourself if you no longer need them.",
                            ops::size(*kb),
                            dir.display()
                        )),
                ),
        )
    }

    fn welcome(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let uninstall = self.mode == Mode::Uninstall;
        let (title, sub, go) = match (&self.existing, uninstall) {
            (_, true) => (
                "Uninstall Litebrisk LLM".to_owned(),
                format!(
                    "Removes Litebrisk LLM from {} and from Start.",
                    self.dir.display()
                ),
                "Uninstall",
            ),
            (Some(version), false) => (
                format!("Update to {}", ops::VERSION),
                format!(
                    "Litebrisk LLM {version} is installed in {}. The update replaces its \
                     program files.",
                    self.dir.display()
                ),
                "Update",
            ),
            (None, false) => (
                "Ready to install".to_owned(),
                format!(
                    "Litebrisk LLM goes to {} for your account only. No administrator \
                     rights, no restart.",
                    self.dir.display()
                ),
                "Install",
            ),
        };
        let summary: Vec<(&'static str, &'static str)> = if uninstall {
            Vec::new()
        } else {
            [
                (self.options.start_menu, "\u{E71D}", "Shortcut in Start"),
                (self.options.desktop, "\u{E7F4}", "Shortcut on the desktop"),
                (
                    true,
                    "\u{E8B7}",
                    "Models and chats in your Litebrisk LLM folder",
                ),
            ]
            .into_iter()
            .filter(|(on, _, _)| *on)
            .map(|(_, code, label)| (code, label))
            .collect()
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap(px(22.))
            .child(Self::heading(title, sub))
            .when(!summary.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .children(summary.into_iter().map(|(code, label)| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .child(
                                    div()
                                        .size(px(28.))
                                        .rounded(px(6.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .bg(rgba(0xb23f7c26))
                                        .child(glyph(code, 13., tint())),
                                )
                                .child(div().text_size(px(14.)).text_color(text()).child(label))
                        })),
                )
            })
            .when(uninstall, |d| d.children(self.data_note()))
            .children(self.blocked_note())
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(!uninstall, |d| {
                        d.child(self.secondary("customize", "Customize", cx, |this, _, cx| {
                            this.page = Page::Customize;
                            cx.notify();
                        }))
                    })
                    .child(div().flex_1())
                    .child(self.secondary("cancel", "Cancel", cx, |_, window, cx| {
                        window.remove_window();
                        cx.quit();
                    }))
                    .child(self.primary("go", go, cx, |this, _, cx| this.start(cx))),
            )
            .into_any_element()
    }

    fn customize(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let modify = self.mode == Mode::Modify;
        let options = self.options;
        let folder = (!modify && self.existing.is_none()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(8.))
                .bg(card())
                .child(glyph("\u{E8B7}", 15., muted()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_size(px(13.))
                        .text_color(text())
                        .child(self.dir.display().to_string()),
                )
                .child(
                    div()
                        .id("change-dir")
                        .px(px(12.))
                        .py(px(5.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_size(px(13.))
                        .text_color(tint())
                        .bg(rgba(0xb23f7c26))
                        .hover(|s| s.bg(rgba(0xb23f7c44)))
                        .child("Change")
                        .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx))),
                )
        });
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap(px(16.))
            .child(Self::heading(
                if modify {
                    "Change the shortcuts"
                } else {
                    "Customize"
                },
                "You can change this later in Settings > Apps > Installed apps > Litebrisk LLM > \
                 Modify.",
            ))
            .children(folder)
            .child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(10.))
                    .child(Self::toggle_card(
                        "opt-start",
                        "\u{E71D}",
                        "Start",
                        "A shortcut in the Start menu",
                        options.start_menu,
                        cx,
                        |o| o.start_menu = !o.start_menu,
                    ))
                    .child(Self::toggle_card(
                        "opt-desktop",
                        "\u{E7F4}",
                        "Desktop",
                        "A shortcut on the desktop",
                        options.desktop,
                        cx,
                        |o| o.desktop = !o.desktop,
                    )),
            )
            .children(self.blocked_note())
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(!modify, |d| {
                        d.child(self.secondary("back", "Back", cx, |this, _, cx| {
                            this.page = Page::Welcome;
                            cx.notify();
                        }))
                    })
                    .child(div().flex_1())
                    .child(self.primary(
                        "go-customized",
                        if modify {
                            "Apply"
                        } else if self.existing.is_some() {
                            "Update"
                        } else {
                            "Install"
                        },
                        cx,
                        |this, _, cx| this.start(cx),
                    )),
            )
            .into_any_element()
    }

    fn busy(&self) -> gpui::AnyElement {
        let step = lock(&self.work).step.clone();
        let title = match self.mode {
            Mode::Install if self.existing.is_some() => "Updating Litebrisk LLM",
            Mode::Install => "Installing Litebrisk LLM",
            Mode::Uninstall => "Removing Litebrisk LLM",
            Mode::Modify => "Applying",
        };
        let percent = (self.shown * 100.).round().clamp(0., 100.);
        div()
            .flex()
            .flex_col()
            .size_full()
            .justify_center()
            .gap(px(18.))
            .child(
                div()
                    .flex()
                    .items_end()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(22.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(text())
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(32.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(text())
                            .child(format!("{percent}%")),
                    ),
            )
            .child(
                div()
                    .relative()
                    .h(px(8.))
                    .w_full()
                    .rounded_full()
                    .bg(card())
                    .overflow_hidden()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .w(gpui::relative(self.shown.max(0.02)))
                            .rounded_full()
                            .bg(linear_gradient(
                                90.,
                                linear_color_stop(violet(), 0.),
                                linear_color_stop(coral(), 1.),
                            )),
                    )
                    // A light sweep over the bar while the work runs.
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .w(px(90.))
                            .bg(linear_gradient(
                                90.,
                                linear_color_stop(rgba(0xffffff00), 0.),
                                linear_color_stop(rgba(0xffffff40), 1.),
                            ))
                            .with_animation(
                                "sweep",
                                Animation::new(Duration::from_millis(1400)).repeat(),
                                |d, t| d.left(px(-90. + t * 560.)),
                            ),
                    ),
            )
            .child(div().text_size(px(14.)).text_color(muted()).child(step))
            .into_any_element()
    }

    fn done(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let (title, sub) = match self.mode {
            Mode::Install if self.existing.is_some() => (
                "Updated",
                format!("Litebrisk LLM {} is ready.", ops::VERSION),
            ),
            Mode::Install => (
                "Installed",
                "Find Litebrisk LLM in Start. The first model you pick downloads with it."
                    .to_owned(),
            ),
            Mode::Uninstall => ("Litebrisk LLM is removed", String::new()),
            Mode::Modify => ("Saved", "The shortcuts are updated.".to_owned()),
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap(px(20.))
            .child(div().flex_1())
            .child(
                div()
                    .size(px(60.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(linear_gradient(
                        135.,
                        linear_color_stop(violet(), 0.),
                        linear_color_stop(coral(), 1.),
                    ))
                    .child(glyph("\u{E73E}", 24., gpui::white()))
                    .with_animation(
                        "done",
                        Animation::new(Duration::from_millis(150)),
                        |d, t| d.opacity(t),
                    ),
            )
            .child(Self::heading(title, sub))
            .when(self.mode == Mode::Uninstall, |d| {
                d.children(self.data_note())
            })
            .when(self.mode == Mode::Install, |d| {
                d.child(Self::checkbox(
                    "launch",
                    self.launch,
                    "Open Litebrisk LLM now",
                    cx,
                    |s| s.launch = !s.launch,
                ))
            })
            .child(div().flex_1())
            .child(div().flex().child(div().flex_1()).child(self.primary(
                "finish",
                "Finish",
                cx,
                |this, window, cx| this.finish(window, cx),
            )))
            .into_any_element()
    }

    fn failed(&self, error: &str, cx: &mut Context<Self>) -> gpui::AnyElement {
        let title = match self.mode {
            Mode::Install => "Litebrisk LLM could not be installed",
            Mode::Uninstall => "Litebrisk LLM could not be removed completely",
            Mode::Modify => "The shortcuts could not be changed",
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap(px(16.))
            .child(div().flex_1())
            .child(
                div()
                    .size(px(56.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(0xf0525f26))
                    .child(glyph("\u{E783}", 24., danger())),
            )
            .child(Self::heading(
                title,
                format!("{error} Nothing else was changed; try again."),
            ))
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(div().flex_1())
                    .child(
                        self.secondary("close-failed", "Close", cx, |_, window, cx| {
                            window.remove_window();
                            cx.quit();
                        }),
                    )
                    .child(self.primary("retry", "Try again", cx, |this, _, cx| this.start(cx))),
            )
            .into_any_element()
    }
}

impl Render for Setup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A small screen: a narrower hero and tighter margins keep room for the steps.
        let view = window.viewport_size();
        let compact = view.width < px(800.) || view.height < px(520.);
        let page = match self.page.clone() {
            Page::Welcome => self.welcome(cx),
            Page::Customize => self.customize(cx),
            Page::Busy => self.busy(),
            Page::Done => self.done(cx),
            Page::Failed(e) => self.failed(&e, cx),
        };
        div()
            .size_full()
            .flex()
            .bg(surface())
            .font_family(UI)
            .text_color(text())
            .child(self.hero(compact))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.caption())
                    .child(
                        div()
                            .size_full()
                            .pt(px(if compact { 44. } else { 56. }))
                            .pb(px(if compact { 20. } else { 28. }))
                            .px(px(if compact { 26. } else { 40. }))
                            .child(page),
                    ),
            )
    }
}
