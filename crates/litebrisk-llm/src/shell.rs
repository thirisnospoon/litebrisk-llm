//! The main window: navigation on the left, the current place on the right.

use std::sync::Arc;

use gpui::{
    AnyElement, App, ClickEvent, Context, FocusHandle, Image, ImageFormat, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window, div, img, prelude::FluentBuilder, px,
};
use net::{Hosts, Net};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use store::{
    Appearance, DataFolder, Db, FolderLock, Language, Settings, SettingsError, SettingsWriter,
    Source,
};

use crate::chat_page::{Chats, FindInChat, FindNext, FindPrevious};
use crate::chat_search::ChatSearch;
use crate::discover::Discover;
use crate::hf_account::HfAccount;
use crate::icons::icon;
use crate::local_api::LocalApi;
use crate::models_page::ModelList;
use crate::picks::Queue;
use crate::report_page::Report;
use crate::runtime_page::RuntimeState;
use crate::scrollbar::scroll_area;
use crate::text::tr;
use crate::theme::{Theme, UI_FONT};
use crate::updates::Updates;
use crate::widgets::{
    ButtonKind, button, checkbox, focus_ring, heading, icon_button, keyboard_in_use, nav_item,
    segment, segments, tooltip,
};
use crate::{
    Escape, FindChats, FocusNext, FocusPrevious, NewChat, OpenSettings, Rename, ShowChats,
    ShowCommands, ShowDiscover, ShowModels,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Chats,
    Models,
    Discover,
    Settings(SettingsSection),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsSection {
    General,
    Models,
    Network,
    Storage,
    About,
    LocalApi,
    Remote,
}

impl SettingsSection {
    /// What most people need, in the order of the list.
    const COMMON: [Self; 5] = [
        Self::General,
        Self::Models,
        Self::Network,
        Self::Storage,
        Self::About,
    ];
    /// Only for those who connect other programs or servers.
    const ADVANCED: [Self; 2] = [Self::LocalApi, Self::Remote];

    pub(crate) fn all() -> impl Iterator<Item = Self> {
        Self::COMMON.into_iter().chain(Self::ADVANCED)
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::General => tr("General"),
            Self::Models => tr("Models"),
            Self::Network => tr("Network"),
            Self::Storage => tr("Storage"),
            Self::About => tr("About"),
            Self::LocalApi => tr("Local API"),
            Self::Remote => tr("Remote servers"),
        }
    }

    /// The section a message sends the user to, as in "Raise it in Settings > Models."
    fn named_in(message: &str) -> Option<Self> {
        let (_, rest) = message.split_once(&format!("{} > ", tr("Settings")))?;
        Self::all().find(|s| rest.starts_with(s.name()))
    }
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
    /// The list of commands, while it is open.
    pub(crate) commands: Option<crate::commands::Commands>,
    pub(crate) outside: crate::outside::Outside,
    pub(crate) hf: HfAccount,
    pub(crate) attached: crate::attachments::Attached,
    pub(crate) fetch: Queue,
    pub(crate) updates: Updates,
    pub(crate) api: LocalApi,
    pub(crate) report: Report,
    pub(crate) moving: crate::folder_move::Moving,
    /// The size of the saved readings, measured when Storage opens.
    pub(crate) readings_size: Option<u64>,
    /// What the parts of the data folder take, measured with it.
    pub(crate) storage_usage: Option<store::Usage>,
    /// Clear was pressed once.
    pub(crate) confirm_clear_readings: bool,
    logo: Arc<Image>,
    focus: FocusHandle,
    /// Has the keyboard while a menu is open; only one is at a time.
    pub(crate) menu_focus: FocusHandle,
    /// Where the press that last closed a popover was (see [`Shell::closed_by`]).
    pub(crate) dismissed_by: Option<(Popup, gpui::Point<gpui::Pixels>)>,
    /// Counts the changes of page, each of which fades in; the first page does not.
    visit: u64,
    /// The percentage the taskbar button shows.
    taskbar: Option<u8>,
    _appearance: Subscription,
    _focus_lost: Subscription,
    _lock: FolderLock,
}

/// The popovers that open from a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Popup {
    Model,
    Answer,
    Chat,
    /// The order of the search results.
    Sort,
    /// The download queue.
    Downloads,
}

impl Shell {
    /// Whether `click`, on the control that opens `popup`, is the press that just closed it.
    pub(crate) fn closed_by(&self, popup: Popup, click: &ClickEvent) -> bool {
        match click {
            ClickEvent::Mouse(m) => self.dismissed_by == Some((popup, m.down.position)),
            ClickEvent::Keyboard(_) => false,
        }
    }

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
            commands: None,
            outside: crate::outside::Outside::new(window, cx),
            hf,
            attached: Default::default(),
            fetch: Queue::default(),
            updates: Updates::new(),
            api,
            report: Report::default(),
            moving: crate::folder_move::Moving::default(),
            readings_size: None,
            storage_usage: None,
            confirm_clear_readings: false,
            logo: Arc::new(Image::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../../assets/litebrisk-llm-64.png").to_vec(),
            )),
            focus,
            menu_focus: cx.focus_handle(),
            dismissed_by: None,
            visit: 0,
            taskbar: None,
            _appearance: appearance,
            _focus_lost: cx.on_focus_lost(window, Self::focus_lost),
            _lock: lock,
        };
        cx.on_release(|this, cx| this.delete_at_close(cx)).detach();
        shell.apply_theme(window, cx);
        // The app opens on Chats, ready to type.
        window.focus(shell.chats.composer.read(cx).focus_handle());
        shell.load_models(cx);
        shell.load_chats(cx);
        shell.stars_changed(cx);
        shell.load_projects(cx);
        shell.load_prompts(cx);
        shell.load_remotes(cx);
        shell.check_runtime(cx);
        shell.updates_at_start(cx);
        shell.api_at_start(cx);
        shell.hf_at_start(cx);
        shell.sweep_images(true, cx);
        shell.sweep_readings(cx);
        shell.finish_move(cx);
        shell.shortcut_at_start(cx);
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
        self.chats.set_theme(theme, cx);
        self.set_commands_theme(theme, cx);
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
            let settings = |p| matches!(p, Place::Settings(_));
            if !(settings(self.place) && settings(place)) {
                self.visit += 1;
            }
            self.place = place;
            if place == Place::Discover {
                self.discover_opened(cx);
            }
            cx.notify();
        }
        if place == Place::Settings(SettingsSection::Storage) {
            self.confirm_clear_readings = false;
            self.measure_storage(cx);
        }
        self.estimate_next(cx);
    }

    pub(crate) fn window_focus(&self) -> &FocusHandle {
        &self.focus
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

    pub(crate) fn start_new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    /// A button to the settings `message` names, if it names any.
    pub(crate) fn settings_link(
        &self,
        id: impl Into<gpui::ElementId>,
        message: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let section = SettingsSection::named_in(message)?;
        Some(
            button(
                id,
                tr!("Open {section} settings", section = section.name()),
                ButtonKind::Secondary,
                &self.theme,
                cx.listener(move |this, _, _, cx| this.open_settings(section, cx)),
            )
            .into_any_element(),
        )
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
                        tr!(
                            "Settings could not be saved ({reason}). The change applies until \
                             Litebrisk LLM is closed.",
                            reason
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
            .focus(move |s| focus_ring(s, ring))
            .on_click(cx.listener(|this, _, window, cx| this.start_new_chat(window, cx)))
            .child(icon("plus", 16., t.text))
            .child(div().flex_1().child(tr("New chat")))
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
                tr("My models"),
                self.place == Place::Models,
                t,
                cx.listener(|this, _, _, cx| this.go(Place::Models, cx)),
            ))
            .child(nav_item(
                "nav-discover",
                Some("compass"),
                tr("Discover"),
                self.place == Place::Discover,
                t,
                cx.listener(|this, _, _, cx| this.go(Place::Discover, cx)),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(heading(t, tr("Chats")).px(px(8.)))
                    .child(div().pt(px(8.)).child(icon_button(
                        "new-project",
                        "folder-plus",
                        tr("New project"),
                        t,
                        cx.listener(|this, _, window, cx| this.new_project(window, cx)),
                    ))),
            )
            .when(
                !self.chats_listed().is_empty()
                    || !self.projects_listed().is_empty()
                    || self.chat_search.active(),
                |d| d.child(self.chat_search_field(cx)),
            )
            .map(|d| {
                if self.chat_search.active() {
                    d.child(self.chat_search_results(cx))
                } else {
                    d.child(self.chat_list(cx))
                }
            })
            .children(self.side_actions(cx))
            .children(self.undo_bar(cx))
            .children(self.row_menu(cx))
            .child(nav_item(
                "nav-settings",
                Some("settings-2"),
                tr("Settings"),
                settings_open,
                t,
                cx.listener(|this, _, _, cx| {
                    if !matches!(this.place, Place::Settings(_)) {
                        this.go(Place::Settings(SettingsSection::General), cx);
                    }
                }),
            ))
    }

    /// The bar along the bottom, shown only while there is something going on.
    fn status_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = &self.theme;
        let runtime = self.runtime_status();
        let download = self.download_status(cx);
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
                .children(runtime.map(|(line, details)| {
                    div()
                        .id("runtime-status")
                        .min_w_0()
                        .overflow_hidden()
                        .child(line)
                        .when_some(details, |d, details| d.tooltip(tooltip(details, *t)))
                }))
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
        let entry = |s: SettingsSection, cx: &mut Context<Self>| {
            nav_item(
                ("settings", s as u64),
                None,
                s.name(),
                section == s,
                t,
                cx.listener(move |this, _, _, cx| this.go(Place::Settings(s), cx)),
            )
        };
        let common = SettingsSection::COMMON.map(|s| entry(s, cx));
        let advanced = SettingsSection::ADVANCED.map(|s| entry(s, cx));
        let body = match section {
            SettingsSection::General => div()
                .flex()
                .flex_col()
                .gap(px(24.))
                .child(self.appearance(cx))
                .child(self.outside_section(cx))
                .child(self.updates_section(cx))
                .into_any_element(),
            SettingsSection::Models => self.models_section(cx),
            SettingsSection::Network => self.network_section(cx),
            SettingsSection::LocalApi => self.api_section(cx),
            SettingsSection::Remote => self.remote_section(cx),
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
                    .child(heading(t, tr("Settings")).px(px(8.)))
                    .children(common)
                    .child(heading(t, tr("Advanced")).px(px(8.)))
                    .children(advanced),
            )
            .child(scroll_area(("settings-body", section as u64), t, |d| {
                d.px(px(32.))
                    .py(px(24.))
                    // Lines of prose stay short enough to read.
                    .child(div().max_w(px(720.)).child(body))
            }))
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
        let language = |id: &'static str, label: &str, value: Language, cx: &mut Context<Self>| {
            segment(
                id,
                label,
                self.settings.language == value,
                t,
                cx.listener(move |this, _, _, cx| {
                    this.settings.language = value;
                    crate::text::use_language(value);
                    this.save_settings(cx);
                    // The text fields draw their own hints.
                    cx.refresh_windows();
                }),
            )
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(title(tr("Appearance")))
            .child(div().pt(px(8.)).child(tr("Theme")))
            .child(
                // The outer row keeps the group as wide as its choices.
                div().flex().child(
                    segments(t)
                        .child(choice("theme-system", tr("System"), Appearance::System, cx))
                        .child(choice("theme-light", tr("Light"), Appearance::Light, cx))
                        .child(choice("theme-dark", tr("Dark"), Appearance::Dark, cx)),
                ),
            )
            .child(secondary(
                t,
                tr("System follows the Windows setting and changes with it."),
            ))
            .child(div().pt(px(8.)).child(tr("Language")))
            .child(
                div().flex().child(
                    segments(t)
                        .child(language("lang-system", tr("System"), Language::System, cx))
                        .child(language("lang-en", "English", Language::English, cx))
                        .child(language("lang-ru", "Русский", Language::Russian, cx))
                        .child(language("lang-uk", "Українська", Language::Ukrainian, cx)),
                ),
            )
            .child(div().pt(px(8.)).flex().child(checkbox(
                "animations",
                tr("Animations"),
                !self.settings.reduce_motion,
                t,
                cx.listener(|this, _, _, cx| {
                    this.settings.reduce_motion = !this.settings.reduce_motion;
                    crate::motion::reduce(this.settings.reduce_motion);
                    this.save_settings(cx);
                    cx.notify();
                }),
            )))
            .child(secondary(
                t,
                tr(
                    "Menus and pages fade in and the text cursor moves smoothly. Off when \
                    animation effects are off in Windows.",
                ),
            ))
            .into_any_element()
    }

    fn storage(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        let root = self.folder.root().to_path_buf();
        let why = match self.folder.source() {
            Source::Default => tr("Everything Litebrisk LLM keeps is in this folder."),
            Source::Portable => tr("Portable: the folder sits next to the program."),
            Source::Moved => tr("You moved the folder here."),
            Source::Override => tr("Set by the LITEBRISK_LLM_DATA environment variable."),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(title(tr("Storage")))
            .child(div().pt(px(8.)).child(tr("Data folder")))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .max_w_full()
                            .overflow_hidden()
                            .child(SharedString::from(root.display().to_string())),
                    )
                    .child(button(
                        "open-folder",
                        tr("Open in File Explorer"),
                        ButtonKind::Secondary,
                        t,
                        move |_, _, cx: &mut App| cx.open_with_system(&root),
                    )),
            )
            .child(secondary(t, why))
            .children(self.storage_usage.as_ref().map(|u| usage_table(t, u)))
            .child(self.readings_section(cx))
            .child(self.move_section(cx))
            .into_any_element()
    }

    /// The download in progress, on the taskbar button; the button flashes when it ends while
    /// another window is in front. The status bar says the same, so a failure is dropped.
    fn show_on_taskbar(&mut self, window: &Window) {
        let percent = self.download_percent();
        if percent == self.taskbar {
            return;
        }
        self.taskbar = percent;
        let Some(hwnd) = hwnd(window) else {
            return;
        };
        let _ = platform::taskbar::set_progress(hwnd, percent);
        if percent.is_none() && !window.is_window_active() {
            platform::taskbar::flash(hwnd);
        }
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
                    tr("Dismiss"),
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
        self.show_on_taskbar(window);
        let page = div().size_full().child(if self.moving.running() {
            self.move_screen(cx)
        } else {
            self.page(cx)
        });
        let page = if self.visit == 0 {
            page.into_any_element()
        } else {
            crate::motion::page_in(self.visit, page)
        };
        div()
            .track_focus(&self.focus)
            .capture_key_down(|_, _, _| keyboard_in_use(true))
            .capture_any_mouse_down(|_, _, _| keyboard_in_use(false))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                if !matches!(this.place, Place::Settings(_)) {
                    this.go(Place::Settings(SettingsSection::General), cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowCommands, window, cx| {
                this.toggle_commands(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewChat, window, cx| this.start_new_chat(window, cx)))
            .on_action(
                cx.listener(|this, _: &FindChats, window, cx| this.focus_chat_search(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &FindInChat, window, cx| this.find_in_chat(window, cx)),
            )
            .on_action(cx.listener(|this, _: &FindNext, _, cx| this.find_step(true, cx)))
            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| this.find_step(false, cx)))
            .on_action(cx.listener(|this, _: &ShowChats, _, cx| this.go(Place::Chats, cx)))
            .on_action(cx.listener(|this, _: &ShowModels, _, cx| this.go(Place::Models, cx)))
            .on_action(cx.listener(|this, _: &Rename, window, cx| {
                if !this.showing_chats() {
                    return;
                }
                if this.open_project_id().is_some() {
                    this.start_project_rename(window, cx);
                } else {
                    this.rename_chat(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowDiscover, _, cx| this.go(Place::Discover, cx)))
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.close_commands(cx) {
                    return;
                }
                let in_search = this
                    .chat_search
                    .field
                    .read(cx)
                    .focus_handle()
                    .is_focused(window);
                if in_search && this.clear_chat_search(cx) {
                    return;
                }
                if !this.close_queue(cx)
                    && !this.side_escape(cx)
                    && !this.cancel_rename(cx)
                    && !this.close_project_menu(window, cx)
                    && !this.discover_escape(cx)
                {
                    this.chat_escape(cx);
                }
            }))
            // Keys bound to an action never reach `capture_key_down`.
            .on_action(|_: &FocusNext, window, _| {
                keyboard_in_use(true);
                window.focus_next();
            })
            .on_action(|_: &FocusPrevious, window, _| {
                keyboard_in_use(true);
                window.focus_prev();
            })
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
                                .child(page),
                        ),
                ),
            )
            .children(status)
            .children(self.commands_view(cx))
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
                tr("Close"),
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

/// The parts of the data folder that take any room, and how each is made smaller.
fn usage_table(t: &Theme, usage: &store::Usage) -> gpui::Div {
    // Next to each other when there is room, with the explanation below when there is not.
    let amount = |name: &'static str, size: u64| {
        div()
            .w(px(282.))
            .max_w_full()
            .flex()
            .gap(px(12.))
            .child(div().flex_1().min_w_0().child(name))
            .child(
                div()
                    .w(px(80.))
                    .flex_none()
                    .text_right()
                    .child(crate::format::bytes(size)),
            )
    };
    let row = |name: &'static str, size: u64, how: &'static str| {
        (size > 0).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(12.))
                .py(px(4.))
                .border_b_1()
                .border_color(t.divider)
                .child(amount(name, size))
                .when(!how.is_empty(), |d| {
                    d.child(secondary(t, how).flex_1().min_w(px(160.)))
                })
        })
    };
    let rows = [
        row(
            tr("Models"),
            usage.models,
            tr("Delete the ones you do not use in My models."),
        ),
        row(
            tr("Unfinished downloads"),
            usage.downloads,
            tr("Go when the download finishes or you delete it."),
        ),
        row("llama.cpp", usage.runtimes, tr("Runs the models.")),
        row(
            tr("Images in chats"),
            usage.images,
            tr("Go with their messages."),
        ),
        row(
            tr("Saved readings"),
            usage.readings,
            tr("Clear them below."),
        ),
        row(tr("Catalog cache"), usage.cache, tr("Keeps itself small.")),
        row(tr("Chats and settings"), usage.rest, ""),
    ];
    div()
        .flex()
        .flex_col()
        .pt(px(8.))
        .text_size(px(13.))
        .children(rows.into_iter().flatten())
        .child(
            div()
                .py(px(4.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(amount(tr("Total"), usage.total())),
        )
}

pub(crate) fn secondary(t: &Theme, text: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(12.))
        .text_color(t.text_muted)
        .child(text.into())
}

pub(crate) fn hwnd(window: &Window) -> Option<std::num::NonZeroIsize> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd),
        _ => None,
    }
}

/// The title bar is drawn by Windows; failing to color it leaves it in the system's color,
/// which is cosmetic, so the error is dropped.
fn set_title_bar(window: &Window, theme: &Theme) {
    if let Some(hwnd) = hwnd(window) {
        let _ = platform::window::set_dark_title_bar(hwnd, theme.is_dark);
    }
}
