//! The main window: navigation on the left, the current place on the right.

use std::sync::Arc;

use gpui::{
    AnyElement, App, Context, FocusHandle, Image, ImageFormat, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    div, img, prelude::FluentBuilder, px,
};
use net::{Hosts, Net};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use store::{
    Appearance, DataFolder, Db, FolderLock, Settings, SettingsError, SettingsWriter, Source,
};

use crate::chat_page::Chats;
use crate::chat_search::ChatSearch;
use crate::discover::Discover;
use crate::hf_account::HfAccount;
use crate::icons::icon;
use crate::local_api::LocalApi;
use crate::models_page::ModelList;
use crate::picks::Fetch;
use crate::report_page::Report;
use crate::runtime_page::RuntimeState;
use crate::theme::{Theme, UI_FONT};
use crate::updates::Updates;
use crate::widgets::{ButtonKind, button, heading, icon_button, nav_item, segment};
use crate::{Escape, FindChats, FocusNext, FocusPrevious, NewChat, OpenSettings};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Chats,
    Models,
    Discover,
    Settings(SettingsSection),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsSection {
    Appearance,
    Models,
    Network,
    LocalApi,
    Remote,
    Updates,
    Storage,
    About,
}

/// What the app found and opened before its window.
pub(crate) struct Started {
    pub(crate) folder: DataFolder,
    pub(crate) lock: FolderLock,
    pub(crate) settings: Settings,
    pub(crate) notice: Option<SharedString>,
    pub(crate) db: Db,
}

pub(crate) struct Shell {
    pub(crate) theme: Theme,
    place: Place,
    pub(crate) settings: Settings,
    /// Incremented on every settings change, so that saves land in order.
    generation: u64,
    writer: Arc<SettingsWriter>,
    pub(crate) folder: DataFolder,
    /// Something the user should know that did not stop the app, such as settings that could
    /// not be read or saved.
    pub(crate) notice: Option<SharedString>,
    pub(crate) db: Db,
    pub(crate) models: ModelList,
    pub(crate) net: Net,
    pub(crate) layout: runtime::Layout,
    pub(crate) runtime: RuntimeState,
    /// Why the last install failed, until the next attempt.
    pub(crate) runtime_error: Option<SharedString>,
    /// Windows lists a hardware graphics adapter, so the Vulkan runtime is the one to install.
    pub(crate) has_gpu: bool,
    /// The NVIDIA driver's version, such as 581, when Windows lists an NVIDIA card.
    pub(crate) nvidia: Option<Option<u32>>,
    /// The graphics cards the planner last found; empty until it has run.
    pub(crate) gpus: Vec<runtime::Gpu>,
    pub(crate) chats: Chats,
    pub(crate) projects: crate::projects_page::Projects,
    pub(crate) remotes: crate::remote_page::Remotes,
    pub(crate) discover: Discover,
    pub(crate) chat_search: ChatSearch,
    pub(crate) hf: HfAccount,
    pub(crate) attached: crate::attachments::Attached,
    pub(crate) fetch: Fetch,
    pub(crate) updates: Updates,
    pub(crate) api: LocalApi,
    pub(crate) report: Report,
    pub(crate) moving: crate::folder_move::Moving,
    /// The size of the saved readings, measured when Storage opens.
    pub(crate) readings_size: Option<u64>,
    logo: Arc<Image>,
    focus: FocusHandle,
    _appearance: Subscription,
    _lock: FolderLock,
}

impl Shell {
    pub(crate) fn new(started: Started, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Started {
            folder,
            lock,
            settings,
            notice,
            db,
        } = started;
        let appearance = cx.observe_window_appearance(window, |this, window, cx| {
            this.apply_theme(window, cx);
        });
        let focus = cx.focus_handle();
        window.focus(&focus);
        let net = Net::new(
            concat!("Litebrisk-LLM/", env!("CARGO_PKG_VERSION")),
            Hosts::APP,
        );
        net.set_offline(settings.work_offline);
        let layout = runtime::Layout {
            runtimes: folder.runtimes_dir(),
            downloads: folder.downloads_dir(),
            models: folder.models_dir(),
        };
        let theme = Theme::for_window(settings.appearance, window.appearance());
        let chats = Chats::new(theme, cx);
        let projects = crate::projects_page::Projects::new(theme, cx);
        let remotes = crate::remote_page::Remotes::new(theme, cx);
        let discover = Discover::new(theme, &settings.discover, cx);
        let chat_search = ChatSearch::new(theme, cx);
        let hf = HfAccount::new(theme, cx);
        let api = LocalApi::new(theme, settings.api_port.unwrap_or(api::DEFAULT_PORT), cx);
        let mut shell = Self {
            theme,
            place: Place::Chats,
            writer: Arc::new(SettingsWriter::new(folder.settings_file())),
            settings,
            generation: 0,
            folder,
            notice,
            db,
            models: ModelList::default(),
            net,
            layout,
            runtime: RuntimeState::Checking,
            runtime_error: None,
            has_gpu: false,
            nvidia: None,
            gpus: Vec::new(),
            chats,
            projects,
            remotes,
            discover,
            chat_search,
            hf,
            attached: Default::default(),
            fetch: Fetch::default(),
            updates: Updates::new(),
            api,
            report: Report::default(),
            moving: crate::folder_move::Moving::default(),
            readings_size: None,
            logo: Arc::new(Image::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../../assets/litebrisk-llm-64.png").to_vec(),
            )),
            focus,
            _appearance: appearance,
            _lock: lock,
        };
        shell.apply_theme(window, cx);
        // The app opens on Chats, ready to type.
        window.focus(shell.chats.composer.read(cx).focus_handle());
        shell.load_models(cx);
        shell.load_chats(cx);
        shell.load_projects(cx);
        shell.load_remotes(cx);
        shell.check_runtime(cx);
        shell.updates_at_start(cx);
        shell.api_at_start(cx);
        shell.hf_at_start(cx);
        shell.sweep_images(true, cx);
        shell.sweep_readings(cx);
        shell.finish_move(cx);
        shell
    }

    fn apply_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.theme = Theme::for_window(self.settings.appearance, window.appearance());
        set_title_bar(window, &self.theme);
        let theme = self.theme;
        self.chats
            .composer
            .update(cx, |composer, cx| composer.set_theme(theme, cx));
        self.chats
            .instructions
            .update(cx, |area, cx| area.set_theme(theme, cx));
        self.discover
            .search
            .update(cx, |area, cx| area.set_theme(theme, cx));
        self.chat_search
            .field
            .update(cx, |area, cx| area.set_theme(theme, cx));
        self.hf
            .field
            .update(cx, |area, cx| area.set_theme(theme, cx));
        self.api.set_theme(theme, cx);
        self.projects.set_theme(theme, cx);
        self.remotes.set_theme(theme, cx);
        // GPUI repaints the title bar from the system setting right after it tells us the
        // setting changed, so set it again once that message is handled.
        cx.spawn_in(window, async move |this, cx| {
            let _ = this.update_in(cx, |this, window, _| set_title_bar(window, &this.theme));
        })
        .detach();
        cx.notify();
    }

    fn go(&mut self, place: Place, cx: &mut Context<Self>) {
        if self.place != place {
            if self.place == Place::Discover {
                self.discover_closed();
            }
            self.place = place;
            if place == Place::Discover {
                self.discover_opened(cx);
            }
            cx.notify();
        }
        if place == Place::Settings(SettingsSection::Storage) {
            self.measure_readings(cx);
        }
        self.estimate_next(cx);
    }

    pub(crate) fn show_discover(&mut self, cx: &mut Context<Self>) {
        self.go(Place::Discover, cx);
    }

    pub(crate) fn showing_discover(&self) -> bool {
        self.place == Place::Discover
    }

    pub(crate) fn folder_downloads(&self) -> std::path::PathBuf {
        self.folder.downloads_dir()
    }

    pub(crate) fn folder_cache(&self) -> std::path::PathBuf {
        self.folder.cache_dir()
    }

    pub(crate) fn show_models(&mut self, cx: &mut Context<Self>) {
        self.go(Place::Models, cx);
    }

    pub(crate) fn show_chats(&mut self, cx: &mut Context<Self>) {
        self.go(Place::Chats, cx);
    }

    pub(crate) fn showing_chats(&self) -> bool {
        self.place == Place::Chats
    }

    fn start_new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Place::Chats, cx);
        self.new_chat(window, cx);
    }

    pub(crate) fn folder_root(&self) -> &std::path::Path {
        self.folder.root()
    }

    pub(crate) fn showing_models(&self) -> bool {
        self.place == Place::Models
    }

    fn set_appearance(
        &mut self,
        appearance: Appearance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.appearance == appearance {
            return;
        }
        self.settings.appearance = appearance;
        self.apply_theme(window, cx);
        self.save_settings(cx);
    }

    pub(crate) fn open_settings(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
        self.go(Place::Settings(section), cx);
    }

    pub(crate) fn save_settings(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let (generation, settings, writer) =
            (self.generation, self.settings.clone(), self.writer.clone());
        let save = cx
            .background_executor()
            .spawn(async move { writer.save(generation, &settings) });
        cx.spawn(async move |this, cx| {
            if let Err(error) = save.await {
                let reason = match &error {
                    SettingsError::Write { error, .. } | SettingsError::Read { error, .. } => {
                        error.to_string()
                    }
                };
                let _ = this.update(cx, |this, cx| {
                    this.notice = Some(
                        format!(
                            "Settings could not be saved ({reason}). The change applies until \
                             Litebrisk LLM is closed."
                        )
                        .into(),
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The side panel: the app, a new chat, the chats, and the two other places.
    fn nav(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let (hover, press, ring) = (t.hover, t.press, t.focus_ring);
        let new_chat = div()
            .id("new-chat")
            .tab_index(0)
            .h(px(32.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(t.divider)
            .bg(t.bg)
            .text_size(px(13.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(press))
            .focus(move |s| s.border_color(ring))
            .on_click(cx.listener(|this, _, window, cx| this.start_new_chat(window, cx)))
            .child(icon("plus", 16., t.text))
            .child(div().flex_1().child("New chat"))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(t.text_muted)
                    .child("Ctrl+N"),
            );
        let settings_open = matches!(self.place, Place::Settings(_));
        div()
            .w(px(248.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(8.))
            .pb(px(8.))
            .child(
                div()
                    .h(px(48.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(img(self.logo.clone()).size(px(22.)).flex_none())
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Litebrisk LLM"),
                    ),
            )
            .child(div().pb(px(6.)).child(new_chat))
            .child(nav_item(
                "nav-models",
                Some("box"),
                "My models",
                self.place == Place::Models,
                t,
                cx.listener(|this, _, _, cx| this.go(Place::Models, cx)),
            ))
            .child(nav_item(
                "nav-discover",
                Some("compass"),
                "Discover",
                self.place == Place::Discover,
                t,
                cx.listener(|this, _, _, cx| this.go(Place::Discover, cx)),
            ))
            .when(
                !self.chats_listed().is_empty() || !self.projects_listed().is_empty(),
                |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(heading(t, "Chats"))
                            .child(div().pt(px(8.)).child(icon_button(
                                "new-project",
                                "folder-plus",
                                "New project",
                                t,
                                cx.listener(|this, _, window, cx| this.new_project(window, cx)),
                            ))),
                    )
                    .child(self.chat_search_field())
                },
            )
            .map(|d| {
                if self.chat_search.active() {
                    d.child(self.chat_search_results(cx))
                } else {
                    d.child(self.chat_list(cx))
                }
            })
            .child(nav_item(
                "nav-settings",
                Some("settings-2"),
                "Settings",
                settings_open,
                t,
                cx.listener(|this, _, _, cx| {
                    if !matches!(this.place, Place::Settings(_)) {
                        this.go(Place::Settings(SettingsSection::Appearance), cx);
                    }
                }),
            ))
    }

    /// The bar along the bottom, shown only while there is something going on.
    fn status_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = &self.theme;
        let runtime = self.runtime_status();
        let download = self.download_status();
        let update = self.update_status(cx);
        if runtime.is_none() && download.is_none() && update.is_none() {
            return None;
        }
        Some(
            div()
                .h(px(26.))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(16.))
                .px(px(14.))
                .text_size(px(12.))
                .text_color(t.text_muted)
                .children(runtime.map(|r| div().min_w_0().overflow_hidden().child(r)))
                .child(div().flex_1())
                .children(download)
                .children(update)
                .into_any_element(),
        )
    }

    fn page(&self, cx: &mut Context<Self>) -> AnyElement {
        match self.place {
            Place::Chats => self.chats_page(cx),
            Place::Models => self.models_page(cx),
            Place::Discover => self.discover_page(cx),
            Place::Settings(section) => self.settings_page(section, cx),
        }
    }

    fn settings_page(&self, section: SettingsSection, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        let entry =
            |id: &'static str, label: &'static str, s: SettingsSection, cx: &mut Context<Self>| {
                nav_item(
                    id,
                    None,
                    label,
                    section == s,
                    t,
                    cx.listener(move |this, _, _, cx| this.go(Place::Settings(s), cx)),
                )
            };
        let body = match section {
            SettingsSection::Appearance => self.appearance(cx),
            SettingsSection::Models => self.models_section(cx),
            SettingsSection::Network => self.network_section(cx),
            SettingsSection::LocalApi => self.api_section(cx),
            SettingsSection::Remote => self.remote_section(cx),
            SettingsSection::Updates => self.updates_section(cx),
            SettingsSection::Storage => self.storage(cx),
            SettingsSection::About => self.about_section(cx),
        };
        div()
            .size_full()
            .flex()
            .bg(t.bg)
            .child(
                div()
                    .w(px(180.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .p(px(8.))
                    .border_r_1()
                    .border_color(t.divider)
                    .child(heading(t, "Settings"))
                    .child(entry(
                        "set-appearance",
                        "Appearance",
                        SettingsSection::Appearance,
                        cx,
                    ))
                    .child(entry("set-models", "Models", SettingsSection::Models, cx))
                    .child(entry(
                        "set-network",
                        "Network",
                        SettingsSection::Network,
                        cx,
                    ))
                    .child(entry("set-api", "Local API", SettingsSection::LocalApi, cx))
                    .child(entry(
                        "set-remote",
                        "Remote servers",
                        SettingsSection::Remote,
                        cx,
                    ))
                    .child(entry(
                        "set-updates",
                        "Updates",
                        SettingsSection::Updates,
                        cx,
                    ))
                    .child(entry(
                        "set-storage",
                        "Storage",
                        SettingsSection::Storage,
                        cx,
                    ))
                    .child(entry("set-about", "About", SettingsSection::About, cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(32.))
                    .py(px(24.))
                    // Lines of prose stay short enough to read.
                    .child(div().max_w(px(720.)).child(body)),
            )
            .into_any_element()
    }

    fn appearance(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        let choice = |id: &'static str, label: &str, value: Appearance, cx: &mut Context<Self>| {
            segment(
                id,
                label,
                self.settings.appearance == value,
                t,
                cx.listener(move |this, _, window, cx| this.set_appearance(value, window, cx)),
            )
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(title("Appearance"))
            .child(div().pt(px(8.)).child("Theme"))
            .child(
                // The outer row keeps the group as wide as its choices.
                div().flex().child(
                    div()
                        .flex()
                        .gap(px(2.))
                        .p(px(2.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(t.divider)
                        .child(choice("theme-system", "System", Appearance::System, cx))
                        .child(choice("theme-light", "Light", Appearance::Light, cx))
                        .child(choice("theme-dark", "Dark", Appearance::Dark, cx)),
                ),
            )
            .child(secondary(
                t,
                "System follows the Windows setting and changes with it.",
            ))
            .into_any_element()
    }

    fn storage(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        let root = self.folder.root().to_path_buf();
        let why = match self.folder.source() {
            Source::Default => "Everything Litebrisk LLM keeps is in this folder.",
            Source::Portable => "Portable: the folder sits next to the program.",
            Source::Moved => "You moved the folder here.",
            Source::Override => "Set by the LITEBRISK_LLM_DATA environment variable.",
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(title("Storage"))
            .child(div().pt(px(8.)).child("Data folder"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .child(SharedString::from(root.display().to_string())),
                    )
                    .child(button(
                        "open-folder",
                        "Open in File Explorer",
                        ButtonKind::Secondary,
                        t,
                        move |_, _, cx: &mut App| cx.open_with_system(&root),
                    )),
            )
            .child(secondary(t, why))
            .child(self.readings_section(cx))
            .child(self.move_section(cx))
            .into_any_element()
    }

    fn notice_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let t = &self.theme;
        let text = self.notice.clone()?;
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(16.))
                .py(px(8.))
                .rounded(px(8.))
                .bg(t.warning_bg)
                .child(div().flex_1().min_w_0().text_color(t.warning).child(text))
                .child(button(
                    "notice-dismiss",
                    "Dismiss",
                    ButtonKind::Secondary,
                    t,
                    cx.listener(|this, _, _, cx| {
                        this.notice = None;
                        cx.notify();
                    }),
                )),
        )
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.focus_composer_if_asked(window, cx) {
            window.focus(&self.focus);
        }
        let t = self.theme;
        let status = self.status_bar(cx);
        div()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                if !matches!(this.place, Place::Settings(_)) {
                    this.go(Place::Settings(SettingsSection::Appearance), cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NewChat, window, cx| this.start_new_chat(window, cx)))
            .on_action(
                cx.listener(|this, _: &FindChats, window, cx| this.focus_chat_search(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                let in_search = this
                    .chat_search
                    .field
                    .read(cx)
                    .focus_handle()
                    .is_focused(window);
                if in_search && this.clear_chat_search(cx) {
                    return;
                }
                if !this.cancel_rename(cx) && !this.discover_escape(cx) {
                    this.chat_escape(cx);
                }
            }))
            .on_action(|_: &FocusNext, window, _| window.focus_next())
            .on_action(|_: &FocusPrevious, window, _| window.focus_prev())
            .size_full()
            .flex()
            .flex_col()
            .font_family(UI_FONT)
            .text_size(px(14.))
            .bg(t.frame)
            .text_color(t.text)
            .child(
                div().flex_1().min_h_0().flex().child(self.nav(cx)).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .pt(px(6.))
                        .pr(px(6.))
                        .when(status.is_none(), |d| d.pb(px(6.)))
                        .when_some(self.notice_bar(cx), |d, bar| d.child(bar))
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .rounded(px(8.))
                                .overflow_hidden()
                                .bg(t.bg)
                                .border_1()
                                .border_color(t.divider.opacity(if t.is_dark { 0.4 } else { 1. }))
                                .child(if self.moving.running() {
                                    self.move_screen(cx)
                                } else {
                                    self.page(cx)
                                }),
                        ),
                ),
            )
            .children(status)
    }
}

/// The window that opens instead of the shell when the data folder cannot be used.
pub(crate) struct StartupError {
    theme: Theme,
    failure: Failure,
    _appearance: Subscription,
}

/// Why the app could not start, and what the user can do about it.
pub(crate) struct Failure {
    pub(crate) title: &'static str,
    pub(crate) message: SharedString,
    pub(crate) hint: &'static str,
}

impl StartupError {
    pub(crate) fn new(failure: Failure, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let appearance = cx.observe_window_appearance(window, |this, window, cx| {
            this.theme = Theme::for_window(Appearance::System, window.appearance());
            cx.notify();
        });
        Self {
            theme: Theme::for_window(Appearance::System, window.appearance()),
            failure,
            _appearance: appearance,
        }
    }
}

impl Render for StartupError {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(32.))
            .font_family(UI_FONT)
            .text_size(px(14.))
            .bg(t.bg)
            .text_color(t.text)
            .child(title(self.failure.title))
            .child(
                div()
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .bg(t.error_bg)
                    .text_color(t.error)
                    .child(self.failure.message.clone()),
            )
            .child(secondary(t, self.failure.hint))
            .child(div().pt(px(16.)).flex().child(button(
                "quit",
                "Close",
                ButtonKind::Primary,
                t,
                cx.listener(|_, _, _, cx| cx.quit()),
            )))
    }
}

pub(crate) fn title(text: &'static str) -> impl IntoElement {
    div()
        .text_size(px(20.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(text)
}

pub(crate) fn secondary(t: &Theme, text: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(12.))
        .text_color(t.text_muted)
        .child(text.into())
}

/// The title bar is drawn by Windows; failing to color it leaves it in the system's color,
/// which is cosmetic, so the error is dropped.
fn set_title_bar(window: &Window, theme: &Theme) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    if let RawWindowHandle::Win32(win32) = handle.as_raw() {
        let _ = platform::window::set_dark_title_bar(win32.hwnd, theme.is_dark);
    }
}
