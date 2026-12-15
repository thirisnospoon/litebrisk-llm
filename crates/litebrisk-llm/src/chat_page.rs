//! Chats: the list of chats, the conversation, and the runtime that answers it
//! (docs/adr/0002-inference-runtime.md).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use domain::fit::{Device, DeviceUsage};
use futures::StreamExt;
use futures::channel::oneshot;
use futures::future::{Either, FutureExt, Shared};
use gpui::{
    AnyElement, AppContext, ClickEvent, Context, Entity, ExternalPaths, FontWeight,
    InteractiveElement, IntoElement, ListAlignment, ListState, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, div, list, prelude::FluentBuilder,
    px, relative, uniform_list,
};
use net::{Cancel, LocalError, Progress};
use runtime::{
    ChatError, Delta, Diagnosis, Exited, Gpu, HelperTarget, Launch, Sampling, Server, Stage,
    StartError, ThinkingArg,
};
use store::{
    Chat, Effort, Fork, ImageFile, Message, MessageUpdate, Model, Role, Status, Style, Thinking,
};

use crate::format;
use crate::icons::icon;
use crate::markdown_view;
use crate::models_page::FALLBACK_CONTEXT;
use crate::projects_page::{SideRow, combined_instructions};
use crate::runtime_page::RuntimeState;
use crate::shell::{SettingsSection, Shell, secondary};
use crate::text_area::{PastedImage, Submitted, TextArea};
use crate::theme::Theme;
use crate::widgets::{
    ButtonKind, Opens, button, floating, icon_button, menu, menu_item, nav_item, popover, segment,
    segments, text_button, tooltip,
};

/// The runtime holds the model in memory; after this long without a message it stops and
/// gives the memory back.
const IDLE_STOP: Duration = Duration::from_secs(30 * 60);
/// The context offered when a model ran out of memory with a longer one.
const SHORT_CONTEXT: u32 = 4096;
/// While a reply streams, it is saved this often, so a crash loses at most this much.
const SAVE_EVERY: Duration = Duration::from_secs(2);
const CHAT_ROW: f32 = 30.;
const TITLE_CHARS: usize = 60;
const PARSED_CAP: usize = 512;

pub(crate) struct Chats {
    pub(crate) list: Vec<Chat>,
    loaded: bool,
    current: Option<i64>,
    messages: Vec<Message>,
    /// Where the shown chat's conversation went more than one way, and the chat they are of.
    forks: Option<(i64, Vec<Fork>)>,
    view: ListState,
    /// The person scrolled away from the end; until they scroll back, new text does not
    /// pull the conversation down.
    scrolled_up: Rc<Cell<bool>>,
    /// Bumped when another chat is shown, so a late load of the previous one is dropped.
    shown: u64,
    /// The model a new chat runs on.
    model_for_new: Option<i64>,
    /// The remote model a new chat runs on (ADR 0016); wins over `model_for_new`.
    remote_for_new: Option<i64>,
    /// The project a new chat is created in.
    project_for_new: Option<i64>,
    pub(crate) composer: Entity<TextArea>,
    reply: Option<Reply>,
    server: ServerState,
    /// Bumped whenever the server is replaced or stopped on purpose: the exit report of the
    /// old one then no longer applies.
    server_generation: u64,
    /// Bumped by every reply, so only the last one's idle timer stops the server.
    idle_generation: u64,
    /// When the idle time last started.
    idle_since: Instant,
    picking_model: bool,
    answer_menu_open: bool,
    /// Where the press that last closed a popover was (see [`Shell::closed_by`]).
    dismissed_by: Option<(Popup, gpui::Point<gpui::Pixels>)>,
    thinking_open: HashSet<i64>,
    problem: Option<SharedString>,
    confirm_delete: bool,
    chat_menu_open: bool,
    /// Move focus to the message box at the next render, which has the window.
    focus_composer: bool,
    /// The sent message being rewritten in the message box; sending replaces it and the
    /// messages after it.
    editing: Option<i64>,
    /// What the model is told before the conversation, edited for the shown chat.
    pub(crate) instructions: Entity<TextArea>,
    instructions_open: bool,
    /// Instructions for the chat not created yet, saved with its first message.
    instructions_new: Option<String>,
    show_log: bool,
    /// Parsed Markdown of finished replies, by message id; cleared when it grows past
    /// [`PARSED_CAP`].
    parsed: RefCell<HashMap<i64, Parsed>>,
    /// The reply being written, parsed as it grows.
    live: RefCell<Option<(i64, markdown::Stream)>>,
    /// How much of the context the chat took when it was last sent: the chat, the tokens it
    /// took and the context's size.
    context_used: Option<(i64, u32, u32)>,
    /// The chat and model the runtime's slot holds, as far as the app knows: set before a
    /// chat's reply, forgotten when anything else uses the slot (ADR 0019).
    pub(crate) slot: Option<(i64, i64)>,
    /// How many tokens each chat's reading held when it was last saved in this session.
    pub(crate) saved_readings: HashMap<(i64, i64), u32>,
    /// The model whose helper the runtime could not load the last time it started
    /// (ADR 0020); cleared when it loads with one.
    pub(crate) helper_dropped: Option<i64>,
    /// Resolves when the reading being saved is written.
    pub(crate) saving: Option<Shared<oneshot::Receiver<()>>>,
    /// A message to scroll to once its chat is read, from Search chats.
    reveal: Option<i64>,
    /// The message Search chats led to, marked until another chat is shown.
    found: Option<i64>,
    _composer: [Subscription; 4],
}

/// What the request says about thinking, in the terms the model's template reads.
/// Thinking budgets for models that can only turn thinking on or off, in tokens.
const LOW_THINKING: u32 = 1024;
const MEDIUM_THINKING: u32 = 4096;

fn thinking_arg(thinking: Option<Thinking>, effort: Effort) -> ThinkingArg {
    match thinking {
        Some(Thinking::Switch) => ThinkingArg::Enabled {
            on: effort != Effort::Off,
            budget: match effort {
                Effort::Low => Some(LOW_THINKING),
                Effort::Normal => Some(MEDIUM_THINKING),
                Effort::Off | Effort::Deep => None,
            },
        },
        Some(Thinking::Levels) => ThinkingArg::Effort(match effort {
            Effort::Off | Effort::Low => "low",
            Effort::Normal => "medium",
            Effort::Deep => "high",
        }),
        Some(Thinking::None) | None => ThinkingArg::Default,
    }
}

/// The answer button's text: the style, and thinking where the model offers a choice.
fn answer_label(thinking: Option<Thinking>, settings: &store::Settings) -> SharedString {
    let style = match settings.style {
        Style::Precise => "Precise",
        Style::Balanced => "Balanced",
        Style::Creative => "Creative",
    };
    let think = match (thinking, settings.effort) {
        (Some(Thinking::Switch), Effort::Off) => Some("no thinking"),
        (Some(_), Effort::Off | Effort::Low) => Some("low thinking"),
        (Some(_), Effort::Normal) => Some("medium thinking"),
        (Some(_), Effort::Deep) => Some("high thinking"),
        _ => None,
    };
    match think {
        Some(think) => format!("{style}, {think}").into(),
        None => style.into(),
    }
}

/// What a model is, for its tooltip: the file's own name, and its size and quantization.
fn model_hint(m: &Model) -> String {
    let mut hint = m.new.name.clone();
    for part in [m.new.size_label.as_deref(), m.new.file_type.as_deref()]
        .into_iter()
        .flatten()
    {
        hint.push_str(", ");
        hint.push_str(part);
    }
    if let Some(file) = std::path::Path::new(&m.new.path).file_name() {
        hint.push('\n');
        hint.push_str(&file.to_string_lossy());
    }
    hint
}

/// See [`Shell::keep_at_end`]; apart so it can run while the reply is borrowed.
fn keep_at_end(view: &ListState, scrolled_up: &Cell<bool>) {
    if !scrolled_up.get() {
        view.scroll_to(gpui::ListOffset {
            item_ix: view.item_count(),
            offset_in_item: px(0.),
        });
    }
}

/// A finished reply's Markdown, with a hash of the text it was parsed from.
struct Parsed {
    hash: u64,
    doc: Rc<markdown::Document>,
}

fn text_hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// The popovers of the chat page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Popup {
    Model,
    Answer,
    Chat,
}

/// What a reply answers.
enum Ask {
    /// A new message.
    Send {
        text: String,
        images: Vec<ImageFile>,
    },
    /// The conversation again, without the reply at `from_seq`.
    Again { from_seq: i64 },
    /// The message at `from_seq` rewritten: it and the messages after it are replaced.
    Edit {
        from_seq: i64,
        text: String,
        images: Vec<ImageFile>,
    },
}

struct Reply {
    chat_id: Option<i64>,
    /// The local model; `None` for a remote one.
    model_id: Option<i64>,
    /// The server of the remote model it runs on.
    server_id: Option<i64>,
    message_id: Option<i64>,
    cancel: Cancel,
    phase: Phase,
    last_save: Instant,
    /// How much text the loop check had seen.
    checked: usize,
    /// It was stopped because the model kept writing the same text.
    looped: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Saving,
    Loading,
    /// A remote server has the conversation and has not answered yet.
    Waiting,
    /// The runtime reads the conversation before it answers; the percent done.
    Reading(u8),
    Thinking,
    Writing,
}

/// A read shorter than this is over before a percentage could be read.
const READING_SHOWN: u32 = 1024;
/// The loop check looks at the reply again after this many more bytes.
const LOOP_CHECK_EVERY: usize = 256;

enum ServerState {
    Stopped,
    Starting {
        model_id: i64,
        /// Stops the load.
        cancel: Cancel,
        /// Resolves when the load ends, however it ends. A reply and the warm-up started
        /// by typing wait on the same load.
        done: Shared<oneshot::Receiver<StartEnd>>,
    },
    Ready {
        model_id: i64,
        server: Server,
        /// The context it was started with, in tokens.
        context: u32,
        /// It was meant for the graphics card, which could not load the model.
        fell_back: bool,
    },
    /// It stopped on its own. The next message starts it again; nothing restarts it
    /// unasked.
    Crashed {
        exited: Exited,
        /// It stopped before the model finished loading.
        loading: bool,
        /// The model it ran or was loading, and the context it was given.
        model_id: i64,
        context: u32,
    },
}

/// What the crash banner offers to do about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fix {
    ShorterContext,
    OpenModels,
    TurnCudaOff,
    ReinstallRuntime,
}

impl Chats {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Shell>) -> Self {
        let composer = cx.new(|cx| TextArea::new("Ask anything".into(), theme, cx));
        let submitted = cx.subscribe(&composer, |this, _, _: &Submitted, cx| this.send(cx));
        let pasted = cx.subscribe(&composer, |this, _, image: &PastedImage, cx| {
            this.paste_image(image.0.clone(), cx);
        });
        // The Send button follows whether there is text.
        let edited = cx.observe(&composer, |this, _, cx| {
            this.warm_up(cx);
            cx.notify();
        });
        let instructions = cx.new(|cx| {
            TextArea::new(
                "For example: Answer briefly, in Ukrainian. You are a patient tutor.".into(),
                theme,
                cx,
            )
        });
        let saved = cx.subscribe(&instructions, |this, _, _: &Submitted, cx| {
            this.save_instructions(cx)
        });
        let view = ListState::new(0, ListAlignment::Bottom, px(400.));
        let scrolled_up = Rc::new(Cell::new(false));
        let seen = scrolled_up.clone();
        // The list itself is borrowed while this runs, so it only records what it is told.
        view.set_scroll_handler(move |event, _, _| seen.set(event.is_scrolled));
        Self {
            list: Vec::new(),
            loaded: false,
            current: None,
            messages: Vec::new(),
            forks: None,
            view,
            scrolled_up,
            shown: 0,
            model_for_new: None,
            remote_for_new: None,
            project_for_new: None,
            composer,
            reply: None,
            server: ServerState::Stopped,
            server_generation: 0,
            idle_generation: 0,
            idle_since: Instant::now(),
            picking_model: false,
            answer_menu_open: false,
            dismissed_by: None,
            thinking_open: HashSet::new(),
            problem: None,
            confirm_delete: false,
            chat_menu_open: false,
            focus_composer: false,
            editing: None,
            instructions,
            instructions_open: false,
            instructions_new: None,
            show_log: false,
            parsed: RefCell::new(HashMap::new()),
            live: RefCell::new(None),
            context_used: None,
            slot: None,
            saved_readings: HashMap::new(),
            helper_dropped: None,
            saving: None,
            reveal: None,
            found: None,
            _composer: [submitted, pasted, edited, saved],
        }
    }
}

fn title_for(text: &str) -> String {
    let line = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("New chat");
    let line = line.trim();
    let mut title: String = line.chars().take(TITLE_CHARS).collect();
    if title.len() < line.len() {
        title.push('\u{2026}');
    }
    title
}

/// What the model is sent: the chat's instructions, then the conversation so far, without
/// replies that produced nothing and without the model's thinking. A message's images go
/// with it when they are in `images`.
fn history(
    instructions: Option<&str>,
    messages: &[Message],
    images: &HashMap<String, Arc<[u8]>>,
) -> Vec<runtime::Message> {
    let instructions =
        instructions.map(|text| runtime::Message::text(runtime::Role::System, text.to_owned()));
    instructions
        .into_iter()
        .chain(messages.iter().filter(|m| sendable(m)).map(|m| {
            runtime::Message {
                role: runtime_role(m.role),
                content: m.content.clone(),
                images: m
                    .images
                    .iter()
                    .filter_map(|i| images.get(&i.file).cloned())
                    .collect(),
            }
        }))
        .collect()
}

/// A message with text, or a question that is only images.
fn sendable(m: &Message) -> bool {
    !m.content.trim().is_empty() || (m.role == Role::User && !m.images.is_empty())
}

impl Shell {
    pub(crate) fn load_chats(&mut self, cx: &mut Context<Self>) {
        let chats = self.db.chats();
        cx.spawn(async move |this, cx| {
            let result = chats.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(list) => this.chats.list = list,
                    Err(error) => {
                        this.chats.problem =
                            Some(format!("The chat list could not be read: {error}.").into());
                    }
                }
                this.chats.loaded = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// Shows a chat from Search chats, scrolled to the message that matched.
    pub(crate) fn open_chat_at(
        &mut self,
        id: i64,
        message: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_chats(cx);
        self.chats.reveal = message;
        let loaded = self.chats.current == Some(id) && !self.chats.messages.is_empty();
        self.open_chat(id, window, cx);
        if loaded {
            self.reveal_found();
            cx.notify();
        }
    }

    /// Scrolls to the message asked for, if it is in the chat shown.
    fn reveal_found(&mut self) {
        let Some(id) = self.chats.reveal.take() else {
            return;
        };
        if let Some(ix) = self.chats.messages.iter().position(|m| m.id == id) {
            self.chats.view.scroll_to(gpui::ListOffset {
                item_ix: ix,
                offset_in_item: px(0.),
            });
            // New text must not pull the conversation away from it.
            self.chats.scrolled_up.set(true);
            self.chats.found = Some(id);
        }
    }

    fn open_chat(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.close_project_page();
        let chats = &mut self.chats;
        chats.picking_model = false;
        chats.answer_menu_open = false;
        chats.confirm_delete = false;
        chats.chat_menu_open = false;
        window.focus(chats.composer.read(cx).focus_handle());
        if chats.current == Some(id) {
            return;
        }
        self.leave_chat(cx);
        let chats = &mut self.chats;
        chats.current = Some(id);
        chats.shown += 1;
        chats.messages.clear();
        chats.view.reset(0);
        chats.scrolled_up.set(false);
        self.load_chat(id, cx);
        cx.notify();
    }

    /// Reads chat `id`'s messages and where it branched, and shows them, scrolled to the
    /// end or to the message Search chats found.
    fn load_chat(&mut self, id: i64, cx: &mut Context<Self>) {
        let shown = self.chats.shown;
        let messages = self.db.messages(id);
        let forks = self.db.forks(id);
        cx.spawn(async move |this, cx| {
            let result = messages.await;
            let forks = forks.await;
            let _ = this.update(cx, |this, cx| {
                if this.chats.shown != shown {
                    return;
                }
                match result {
                    Ok(messages) => {
                        for gone in &this.chats.messages {
                            this.chats.parsed.borrow_mut().remove(&gone.id);
                        }
                        this.chats.view.reset(messages.len());
                        this.chats.scrolled_up.set(false);
                        this.chats.messages = messages;
                        this.reveal_found();
                    }
                    Err(error) => {
                        this.chats.problem =
                            Some(format!("The chat could not be read: {error}.").into());
                    }
                }
                // Without them the chat still shows; only the way back to other branches
                // is missing.
                this.chats.forks = forks.ok().map(|forks| (id, forks));
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads again where chat `id` branched, after a reply set messages aside.
    fn load_forks(&mut self, id: i64, cx: &mut Context<Self>) {
        let forks = self.db.forks(id);
        cx.spawn(async move |this, cx| {
            let forks = forks.await;
            let _ = this.update(cx, |this, cx| {
                if this.chats.current == Some(id) {
                    this.chats.forks = forks.ok().map(|forks| (id, forks));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Shows branch `branch_id` of the shown chat in place of the messages it replaced.
    fn switch_branch(&mut self, branch_id: i64, cx: &mut Context<Self>) {
        let Some(chat_id) = self.chats.current else {
            return;
        };
        if self.chats.reply.is_some() || self.chats.editing.is_some() {
            return;
        }
        let switched = self.db.switch_branch(chat_id, branch_id);
        // A load of the chat from before the switch must not land after it.
        self.chats.shown += 1;
        cx.spawn(async move |this, cx| {
            let switched = switched.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = switched {
                    this.chats.problem =
                        Some(format!("The other answer could not be shown: {error}.").into());
                }
                if this.chats.current == Some(chat_id) {
                    // What the last reply took no longer describes the conversation shown.
                    if this.chats.context_used.is_some_and(|(c, ..)| c == chat_id) {
                        this.chats.context_used = None;
                    }
                    // Where the model is sent from may have moved with the messages.
                    this.load_chats(cx);
                    this.load_chat(chat_id, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_project_page();
        self.clear_chat(cx);
        window.focus(self.chats.composer.read(cx).focus_handle());
        cx.notify();
    }

    /// A new chat in project `id`, on the project's model.
    pub(crate) fn new_chat_in_project(
        &mut self,
        id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_chat(window, cx);
        self.chats.project_for_new = Some(id);
        if let Some(model) = self.project(id).and_then(|p| p.model_id) {
            self.chats.model_for_new = Some(model);
            self.chats.remote_for_new = None;
        }
        self.show_chats(cx);
    }

    pub(crate) fn open_chat_from_project(
        &mut self,
        id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_chats(cx);
        self.open_chat(id, window, cx);
    }

    /// Leaves the shown chat for the project page.
    pub(crate) fn leave_for_project(&mut self, cx: &mut Context<Self>) {
        self.clear_chat(cx);
    }

    pub(crate) fn close_chat_menu(&mut self, cx: &mut Context<Self>) {
        self.chats.chat_menu_open = false;
        cx.notify();
    }

    pub(crate) fn set_listed_chat_project(&mut self, chat_id: i64, project: Option<i64>) {
        if let Some(chat) = self.chats.list.iter_mut().find(|c| c.id == chat_id) {
            chat.project_id = project;
        }
    }

    /// The chats of a deleted project stay, in no project.
    pub(crate) fn chats_left_project(&mut self, project: i64) {
        for chat in &mut self.chats.list {
            if chat.project_id == Some(project) {
                chat.project_id = None;
            }
        }
        if self.chats.project_for_new == Some(project) {
            self.chats.project_for_new = None;
        }
    }

    /// Nothing shown: ready for a new chat.
    fn clear_chat(&mut self, cx: &mut Context<Self>) {
        let chats = &mut self.chats;
        chats.project_for_new = None;
        if let Some(id) = chats.current.take()
            && let Some(last) = chats.list.iter().find(|c| c.id == id)
        {
            // A new chat starts on the model the last one used.
            if last.remote_model_id.is_some() {
                chats.remote_for_new = last.remote_model_id;
            } else if last.model_id.is_some() {
                chats.model_for_new = last.model_id;
                chats.remote_for_new = None;
            }
        }
        chats.shown += 1;
        chats.messages.clear();
        chats.view.reset(0);
        chats.scrolled_up.set(false);
        chats.confirm_delete = false;
        chats.chat_menu_open = false;
        chats.picking_model = false;
        chats.instructions_new = None;
        self.leave_chat(cx);
    }

    /// Drops what belonged to the chat on screen: an edit in progress and the open
    /// instructions.
    fn leave_chat(&mut self, cx: &mut Context<Self>) {
        if self.chats.editing.take().is_some() {
            self.chats
                .composer
                .update(cx, |composer, cx| composer.set_text("", cx));
        }
        self.chats.instructions_open = false;
        self.chats.found = None;
    }

    /// The instructions of the chat on screen, or of the new chat about to be created.
    fn shown_instructions(&self) -> Option<&str> {
        match self.chats.current {
            Some(id) => self
                .chats
                .list
                .iter()
                .find(|c| c.id == id)?
                .instructions
                .as_deref(),
            None => self.chats.instructions_new.as_deref(),
        }
    }

    fn open_instructions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.shown_instructions().unwrap_or_default().to_owned();
        let chats = &mut self.chats;
        chats.chat_menu_open = false;
        chats.instructions_open = true;
        chats
            .instructions
            .update(cx, |area, cx| area.set_text(&text, cx));
        window.focus(chats.instructions.read(cx).focus_handle());
        cx.notify();
    }

    fn close_instructions(&mut self, cx: &mut Context<Self>) {
        self.chats.instructions_open = false;
        self.chats.focus_composer = true;
        cx.notify();
    }

    fn save_instructions(&mut self, cx: &mut Context<Self>) {
        if !self.chats.instructions_open {
            return;
        }
        let text = self.chats.instructions.read(cx).text().to_owned();
        self.close_instructions(cx);
        let Some(id) = self.chats.current else {
            self.chats.instructions_new = Some(text).filter(|t| !t.trim().is_empty());
            return;
        };
        let saved = self.db.set_instructions(id, &text);
        cx.spawn(async move |this, cx| {
            let result = saved.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(kept) => {
                        if let Some(chat) = this.chats.list.iter_mut().find(|c| c.id == id) {
                            chat.instructions = kept;
                        }
                    }
                    Err(error) => {
                        this.chats.problem =
                            Some(format!("The instructions could not be saved: {error}.").into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Puts a sent message back in the message box; sending it replaces it and the
    /// messages after it.
    fn edit_message(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if self.chats.reply.is_some() {
            return;
        }
        let Some(message) = self.chats.messages.iter().find(|m| m.id == id) else {
            return;
        };
        let text = message.content.clone();
        self.attached.replace(message.images.clone());
        self.chats.editing = Some(id);
        self.chats
            .composer
            .update(cx, |composer, cx| composer.set_text(&text, cx));
        window.focus(self.chats.composer.read(cx).focus_handle());
        cx.notify();
    }

    fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        if self.chats.editing.take().is_some() {
            self.chats
                .composer
                .update(cx, |composer, cx| composer.set_text("", cx));
            self.attached.take();
            cx.notify();
        }
    }

    /// Writes the last reply again.
    fn regenerate(&mut self, cx: &mut Context<Self>) {
        if self.chats.reply.is_some() {
            return;
        }
        let Some(last) = self
            .chats
            .messages
            .last()
            .filter(|m| m.role == Role::Assistant)
        else {
            return;
        };
        let from_seq = last.seq;
        self.start_reply(Ask::Again { from_seq }, cx);
    }

    /// Takes the messages of chat `chat_id` from `seq` on off the screen, after they were
    /// set aside.
    fn drop_messages_from(&mut self, chat_id: i64, seq: i64, cx: &mut Context<Self>) {
        if self.chats.current != Some(chat_id) {
            return;
        }
        let len = self.chats.messages.len();
        let Some(at) = self.chats.messages.iter().position(|m| m.seq >= seq) else {
            return;
        };
        // SQLite may give the next message the id of one deleted, so nothing kept by id may
        // outlive the message.
        for gone in self.chats.messages.drain(at..) {
            self.chats.parsed.borrow_mut().remove(&gone.id);
            self.chats.thinking_open.remove(&gone.id);
        }
        self.chats.view.splice(at..len, 0);
        self.keep_at_end();
        cx.notify();
    }

    /// The model the shown chat runs on, if it is still listed and its file is there.
    pub(crate) fn chat_model(&self) -> Option<&Model> {
        let id = match self.chats.current {
            Some(current) => self.chats.list.iter().find(|c| c.id == current)?.model_id?,
            None if self.chat_remote().is_some() => return None,
            None => match self.chats.model_for_new {
                Some(id) => id,
                // Until one is picked: the model of the most recent chat, else the first.
                None => {
                    let recent = self.chats.list.iter().find_map(|c| c.model_id);
                    return recent
                        .and_then(|id| self.usable_models().find(|m| m.id == id))
                        .or_else(|| self.preferred_model());
                }
            },
        };
        self.usable_models().find(|m| m.id == id)
    }

    /// The remote model the shown chat runs on, if its server still lists it.
    pub(crate) fn chat_remote(&self) -> Option<i64> {
        let id = match self.chats.current {
            Some(current) => {
                self.chats
                    .list
                    .iter()
                    .find(|c| c.id == current)?
                    .remote_model_id?
            }
            None => self.chats.remote_for_new?,
        };
        self.remotes.model(id).map(|_| id)
    }

    /// The remote model of the shown chat, its server's name and the host its messages go
    /// to.
    pub(crate) fn chat_remote_label(&self) -> Option<(String, String, String)> {
        let (model, server) = self.remotes.model(self.chat_remote()?)?;
        Some((
            model.model.clone(),
            server.name.clone(),
            crate::remote_page::host_of(server),
        ))
    }

    fn pick_remote(&mut self, remote_id: i64, cx: &mut Context<Self>) {
        self.chats.picking_model = false;
        if self.chats.reply.is_some() {
            return;
        }
        match self.chats.current {
            None => self.chats.remote_for_new = Some(remote_id),
            Some(chat_id) => {
                if let Some(chat) = self.chats.list.iter_mut().find(|c| c.id == chat_id) {
                    chat.remote_model_id = Some(remote_id);
                    chat.model_id = None;
                }
                let saved = self.db.set_chat_remote_model(chat_id, remote_id);
                cx.spawn(async move |this, cx| {
                    if let Err(error) = saved.await {
                        let _ = this.update(cx, |this, cx| {
                            this.chats.problem =
                                Some(format!("The model choice was not saved: {error}.").into());
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
        }
        cx.notify();
    }

    fn pick_model(&mut self, model_id: i64, cx: &mut Context<Self>) {
        self.chats.picking_model = false;
        if self.chats.reply.is_some() {
            return;
        }
        match self.chats.current {
            None => {
                self.chats.model_for_new = Some(model_id);
                self.chats.remote_for_new = None;
            }
            Some(chat_id) => {
                if let Some(chat) = self.chats.list.iter_mut().find(|c| c.id == chat_id) {
                    chat.model_id = Some(model_id);
                    chat.remote_model_id = None;
                }
                let saved = self.db.set_chat_model(chat_id, model_id);
                cx.spawn(async move |this, cx| {
                    if let Err(error) = saved.await {
                        let _ = this.update(cx, |this, cx| {
                            this.chats.problem =
                                Some(format!("The model choice was not saved: {error}.").into());
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
        }
        cx.notify();
    }

    pub(crate) fn model_removed(&mut self, id: i64, cx: &mut Context<Self>) {
        self.forget_readings(move |_, model| model == id, cx);
        if self.measuring() == Some(id) {
            self.stop_measuring();
        }
        if let Some(reply) = &self.chats.reply
            && reply.model_id == Some(id)
        {
            reply.cancel.cancel();
        }
        let runs_it = match &self.chats.server {
            ServerState::Starting { model_id, .. } | ServerState::Ready { model_id, .. } => {
                *model_id == id
            }
            _ => false,
        };
        if runs_it && self.chats.reply.is_none() {
            self.stop_server(cx);
        }
        if self.chats.model_for_new == Some(id) {
            self.chats.model_for_new = None;
        }
        self.project_model_removed(id);
        for chat in &mut self.chats.list {
            if chat.model_id == Some(id) {
                chat.model_id = None;
            }
        }
    }

    /// Stops any reply on model `id` and takes it out of memory, so its file can be deleted.
    pub(crate) fn unload_model(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.measuring() == Some(id) {
            self.stop_measuring();
        }
        if let Some(reply) = &self.chats.reply
            && reply.model_id == Some(id)
        {
            reply.cancel.cancel();
        }
        let running = match &self.chats.server {
            ServerState::Starting { model_id, .. } | ServerState::Ready { model_id, .. } => {
                Some(*model_id)
            }
            _ => None,
        };
        // The runtime keeps its helper's file open too (ADR 0020): the one it was started
        // with when it runs, the one planned while it loads.
        let path = self.listed_model(id).map(|m| PathBuf::from(&m.new.path));
        let helps_it = match &self.chats.server {
            ServerState::Ready { server, .. } => {
                server.helper().is_some_and(|h| Some(h) == path.as_deref())
            }
            ServerState::Starting { model_id, .. } => {
                self.listed_model(*model_id).is_some_and(|m| {
                    self.helper_for(m).is_some_and(|h| h.id == id)
                        || self.planned_helper(*model_id).is_some_and(|h| h.id == id)
                })
            }
            _ => false,
        };
        if helps_it
            && let Some(reply) = &self.chats.reply
            && reply.model_id == running
        {
            reply.cancel.cancel();
        }
        if running == Some(id) || helps_it {
            self.stop_server(cx);
        }
    }

    /// The runtime, when it is loaded and ready.
    pub(crate) fn running_server(&self) -> Option<&Server> {
        match &self.chats.server {
            ServerState::Ready { server, .. } => Some(server),
            _ => None,
        }
    }

    /// Whether a reply is being written, in a chat or for the local API.
    pub(crate) fn replying(&self) -> bool {
        self.chats.reply.is_some() || self.api.leases > 0
    }

    pub(crate) fn stop_server(&mut self, cx: &mut Context<Self>) {
        self.chats.server_generation += 1;
        self.chats.slot = None;
        match std::mem::replace(&mut self.chats.server, ServerState::Stopped) {
            ServerState::Ready { server, .. } => server.stop(),
            ServerState::Starting { cancel, .. } => cancel.cancel(),
            ServerState::Stopped | ServerState::Crashed { .. } => {}
        }
        cx.notify();
    }

    /// Starts loading `model_id`, stopping whatever runs now. Returns the wait for it.
    fn start_server(
        &mut self,
        model_id: i64,
        launch: (Launch, Option<HelperTarget>),
        cx: &mut Context<Self>,
    ) -> Shared<oneshot::Receiver<StartEnd>> {
        self.stop_server(cx);
        let cancel = Cancel::new();
        let (sender, done) = oneshot::channel();
        let done = done.shared();
        self.chats.server = ServerState::Starting {
            model_id,
            cancel: cancel.clone(),
            done: done.clone(),
        };
        let generation = self.chats.server_generation;
        cx.spawn(async move |this, cx| {
            let end = load(&this, cx, model_id, launch, &cancel, generation).await;
            let _ = sender.send(end);
        })
        .detach();
        cx.notify();
        done
    }

    /// Loads the chat's model while a message is being typed, so that it is ready, or
    /// nearly, when it is sent. Unsent, it unloads after the same idle time as after a
    /// reply. Nothing loads after the runtime stopped on its own: that waits for a message.
    fn warm_up(&mut self, cx: &mut Context<Self>) {
        if self.chats.reply.is_some()
            || self.measuring().is_some()
            || self.chats.composer.read(cx).text().trim().is_empty()
        {
            return;
        }
        let Some(model) = self.chat_model().cloned() else {
            return;
        };
        match &self.chats.server {
            ServerState::Ready { model_id, .. } if *model_id == model.id => {
                // Typing counts as use: the idle time starts again, at most once a minute.
                if self.chats.idle_since.elapsed() >= Duration::from_secs(60) {
                    self.stop_when_idle(cx);
                }
                return;
            }
            ServerState::Starting { model_id, .. } if *model_id == model.id => return,
            ServerState::Crashed { .. } => return,
            // The local API is using another model; sending will say so.
            ServerState::Ready { .. } if self.api.leases > 0 => return,
            _ => {}
        }
        if let Some(launch) = self.launch_for(&model) {
            // The load runs on its own; whoever sends next joins it.
            drop(self.start_server(model.id, launch, cx));
        }
    }

    /// What starting `model` takes, or `None` without a runtime.
    pub(crate) fn launch_for(&self, model: &Model) -> Option<(Launch, Option<HelperTarget>)> {
        let RuntimeState::Installed(runtime_dir) = &self.runtime else {
            return None;
        };
        let planned = self.planned_context(model.id);
        // My models has not planned this model yet: plan it before it loads.
        let target = match planned {
            Some(_) => None,
            None => self.helper_target(model),
        };
        let launch = Launch {
            runtime: runtime_dir.clone(),
            model: PathBuf::from(&model.new.path),
            model_size: model.new.size_bytes,
            context: planned.unwrap_or(FALLBACK_CONTEXT),
            cpu_only: self.cpu_only_for(model),
            projector: self.projector(model.id).map(|p| p.path.clone()),
            key_dir: self.folder_root().to_path_buf(),
            readings_dir: Some(self.folder.readings_dir()),
            // A helper that failed to load once is not tried again this session: each try
            // loads the model a second time.
            helper: self
                .planned_helper(model.id)
                .filter(|_| self.chats.helper_dropped != Some(model.id))
                .map(|helper| PathBuf::from(&helper.new.path)),
        };
        let target = target.map(|mut target| {
            if self.chats.helper_dropped == Some(model.id) {
                target.helper = None;
            }
            target
        });
        Some((launch, target))
    }

    /// Stops the reply being written, or closes the model list. Bound to Esc.
    pub(crate) fn chat_escape(&mut self, cx: &mut Context<Self>) {
        if self.chats.picking_model
            || self.chats.answer_menu_open
            || self.chats.chat_menu_open
            || self.chats.confirm_delete
        {
            self.chats.picking_model = false;
            self.chats.answer_menu_open = false;
            self.chats.chat_menu_open = false;
            self.chats.confirm_delete = false;
            cx.notify();
        } else if self.chats.instructions_open {
            self.close_instructions(cx);
        } else if let Some(reply) = &self.chats.reply {
            reply.cancel.cancel();
        } else {
            self.cancel_edit(cx);
        }
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        if self.chats.reply.is_some() {
            return;
        }
        let text = self.chats.composer.read(cx).text().trim().to_owned();
        let images = self.attached.images.clone();
        if text.is_empty() && images.is_empty() {
            return;
        }
        if self.attached.busy() {
            self.chats.problem = Some("The images are still being read.".into());
            cx.notify();
            return;
        }
        if !images.is_empty() && !self.chat_reads_images() {
            self.chats.problem = Some(self.no_images_reason());
            cx.notify();
            return;
        }
        let edited = self
            .chats
            .editing
            .and_then(|id| self.chats.messages.iter().find(|m| m.id == id));
        let ask = match edited {
            Some(message) => Ask::Edit {
                from_seq: message.seq,
                text,
                images,
            },
            None => Ask::Send { text, images },
        };
        self.start_reply(ask, cx);
    }

    fn start_reply(&mut self, ask: Ask, cx: &mut Context<Self>) {
        let (engine, model_id, server_id) = if let Some(remote_id) = self.chat_remote() {
            let Some((model, server)) = self.remotes.model(remote_id) else {
                return;
            };
            let Ok(base) = net::remote_base(&server.base_url) else {
                return;
            };
            let key = self.remote_key(&server.clone(), cx);
            let server_id = server.id;
            let engine = Engine::Remote {
                remote_model_id: remote_id,
                base,
                model: model.model.clone(),
                key,
                temperature: self.settings.style.temperature(),
            };
            (engine, None, Some(server_id))
        } else {
            let Some(model) = self.chat_model().cloned() else {
                self.chats.problem = Some("Choose a model for this chat first.".into());
                cx.notify();
                return;
            };
            let Some(launch) = self.launch_for(&model) else {
                return;
            };
            let engine = Engine::Local {
                model_id: model.id,
                sampling: self.sampling(&model),
                launch,
            };
            (engine, Some(model.id), None)
        };
        if !matches!(ask, Ask::Again { .. }) {
            self.chats
                .composer
                .update(cx, |composer, cx| composer.set_text("", cx));
            self.attached.take();
        }
        self.chats.editing = None;
        self.chats.problem = None;
        self.chats.confirm_delete = false;
        let cancel = Cancel::new();
        self.chats.reply = Some(Reply {
            chat_id: self.chats.current,
            model_id,
            server_id,
            message_id: None,
            cancel: cancel.clone(),
            phase: Phase::Saving,
            last_save: Instant::now(),
            checked: 0,
            looped: false,
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = run_reply(&this, cx, ask, engine, cancel).await;
            let _ = this.update(cx, |this, cx| this.finish_reply(outcome, cx));
        })
        .detach();
    }

    fn finish_reply(&mut self, outcome: Outcome, cx: &mut Context<Self>) {
        let Some(reply) = self.chats.reply.take() else {
            return;
        };
        *self.chats.live.borrow_mut() = None;
        let context = match &self.chats.server {
            ServerState::Ready { context, .. } => format::tokens(*context),
            _ => "its".to_owned(),
        };
        if let (Outcome::Done(finished), Some(chat_id), ServerState::Ready { context, .. }) =
            (&outcome, reply.chat_id, &self.chats.server)
            && let Some(model_id) = reply.model_id
            && let Some(used) = finished.context_used
        {
            self.chats.context_used = Some((chat_id, used, *context));
            self.save_reading(chat_id, model_id, used, cx);
        }
        let (status, tokens_per_second, problem) = match outcome {
            Outcome::Cancelled if reply.looped => (
                Status::Cancelled,
                None,
                Some(SharedString::from(
                    "The model kept writing the same text, so the reply was stopped. \
                     Regenerate it, or try a larger model.",
                )),
            ),
            Outcome::Done(finished) => (
                Status::Done,
                finished.tokens_per_second,
                finished.cut_short.then(|| {
                    if reply.model_id.is_none() {
                        return SharedString::from(
                            "The server stopped the reply at its length limit. Start a new \
                             chat, or ask for a shorter answer.",
                        );
                    }
                    SharedString::from(format!(
                        "The reply stopped because the chat reached the model's context limit \
                         of {context} tokens. Start a new chat, or choose a longer context in \
                         Settings > Models.",
                    ))
                }),
            ),
            Outcome::Cancelled => (Status::Cancelled, None, None),
            Outcome::Failed(message) => (Status::Failed, None, message),
        };
        self.chats.problem = problem.or(self.chats.problem.take());
        if let Some(id) = reply.message_id {
            let (content, reasoning) = match self.chats.messages.iter_mut().find(|m| m.id == id) {
                Some(message) => {
                    message.status = status;
                    message.tokens_per_second = tokens_per_second;
                    (message.content.clone(), message.reasoning.clone())
                }
                None => (String::new(), None),
            };
            if let Some(ix) = self.chats.messages.iter().position(|m| m.id == id) {
                self.chats.view.splice(ix..ix + 1, 1);
                self.keep_at_end();
            }
            let saved = self.db.update_message(
                id,
                MessageUpdate {
                    content,
                    reasoning,
                    status,
                    tokens_per_second,
                    model_id: reply.model_id,
                },
            );
            cx.spawn(async move |this, cx| {
                let result = saved.await;
                let _ = this.update(cx, |this, cx| match result {
                    Ok(_) => this.load_speeds(cx),
                    Err(error) => {
                        this.chats.problem =
                            Some(format!("The reply could not be saved: {error}.").into());
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        self.stop_when_idle(cx);
        cx.notify();
    }

    fn stop_when_idle(&mut self, cx: &mut Context<Self>) {
        self.chats.idle_since = Instant::now();
        self.chats.idle_generation += 1;
        let generation = self.chats.idle_generation;
        let timer = cx.background_executor().timer(IDLE_STOP);
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |this, cx| {
                if this.chats.idle_generation == generation
                    && this.chats.reply.is_none()
                    && this.api.leases == 0
                    && this.measuring().is_none()
                {
                    this.stop_server(cx);
                }
            });
        })
        .detach();
    }

    /// Appends a piece of the reply to the message on screen, and saves it now and then.
    fn apply_deltas(&mut self, deltas: Vec<Delta>, cx: &mut Context<Self>) {
        let Some(reply) = &mut self.chats.reply else {
            return;
        };
        let Some(id) = reply.message_id else {
            return;
        };
        let Some(ix) = self.chats.messages.iter().rposition(|m| m.id == id) else {
            return;
        };
        let message = &mut self.chats.messages[ix];
        for delta in deltas {
            match delta {
                Delta::Reading {
                    done,
                    total,
                    cached,
                } => {
                    let new = total - cached;
                    if new >= READING_SHOWN
                        && matches!(reply.phase, Phase::Loading | Phase::Reading(_))
                    {
                        let percent = u64::from(done.saturating_sub(cached)) * 100 / u64::from(new);
                        reply.phase = Phase::Reading(u8::try_from(percent).unwrap_or(100));
                    }
                }
                Delta::Reasoning(text) => {
                    message.reasoning.get_or_insert_default().push_str(&text);
                    reply.phase = Phase::Thinking;
                }
                Delta::Content(text) => {
                    message.content.push_str(&text);
                    reply.phase = Phase::Writing;
                }
            }
        }
        let written = message.content.len() + message.reasoning.as_ref().map_or(0, String::len);
        if written >= reply.checked + LOOP_CHECK_EVERY {
            reply.checked = written;
            let tail = match reply.phase {
                Phase::Thinking => message.reasoning.as_deref().unwrap_or_default(),
                _ => &message.content,
            };
            if !reply.looped && runtime::repeating(tail) {
                reply.looped = true;
                reply.cancel.cancel();
            }
        }
        self.chats.view.splice(ix..ix + 1, 1);
        keep_at_end(&self.chats.view, &self.chats.scrolled_up);
        if reply.last_save.elapsed() >= SAVE_EVERY {
            reply.last_save = Instant::now();
            let saved = self.db.update_message(
                id,
                MessageUpdate {
                    content: message.content.clone(),
                    reasoning: message.reasoning.clone(),
                    status: Status::Streaming,
                    tokens_per_second: None,
                    model_id: None,
                },
            );
            // A failed save shows when the final one fails too.
            cx.background_executor()
                .spawn(async move {
                    let _ = saved.await;
                })
                .detach();
        }
        cx.notify();
    }

    /// Adds a saved message to the chat on screen, if that chat is still shown.
    fn show_message(&mut self, message: Message, cx: &mut Context<Self>) {
        if self.chats.current != Some(message.chat_id) {
            return;
        }
        let at = self.chats.messages.len();
        self.chats.messages.push(message);
        self.chats.view.splice(at..at, 1);
        self.keep_at_end();
        cx.notify();
    }

    fn delete_chat(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(reply) = &self.chats.reply
            && reply.chat_id == Some(id)
        {
            reply.cancel.cancel();
        }
        let deleted = self.db.delete_chat(id);
        cx.spawn(async move |this, cx| {
            let result = deleted.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        this.chats.list.retain(|c| c.id != id);
                        this.sweep_images(false, cx);
                        this.forget_readings(move |chat, _| chat == id, cx);
                    }
                    Err(error) => {
                        this.chats.problem =
                            Some(format!("The chat could not be deleted: {error}.").into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        self.new_chat(window, cx);
    }

    /// Stops a reply a remote server is writing, if there is one.
    pub(crate) fn stop_remote_reply(&self) {
        if let Some(reply) = self.chats.reply.as_ref().filter(|r| r.server_id.is_some()) {
            reply.cancel.cancel();
        }
    }

    /// How to stop the reply being written by a model on `server_id`, if there is one.
    pub(crate) fn remote_reply_on(&self, server_id: i64) -> Option<Cancel> {
        self.chats
            .reply
            .as_ref()
            .filter(|r| r.server_id == Some(server_id))
            .map(|r| r.cancel.clone())
    }

    pub(crate) fn chats_current(&self) -> Option<i64> {
        self.chats.current
    }

    pub(crate) fn chats_listed(&self) -> &[Chat] {
        &self.chats.list
    }

    /// Starts a new chat on `id` and shows it, ready to type.
    pub(crate) fn use_model_for_new_chat(&mut self, id: i64, cx: &mut Context<Self>) {
        self.close_project_page();
        let chats = &mut self.chats;
        chats.project_for_new = None;
        chats.current = None;
        chats.shown += 1;
        chats.messages.clear();
        chats.view.reset(0);
        chats.scrolled_up.set(false);
        chats.confirm_delete = false;
        chats.picking_model = false;
        chats.model_for_new = Some(id);
        chats.remote_for_new = None;
        chats.focus_composer = true;
        self.show_chats(cx);
    }

    /// Focuses the message box if something asked for it since the last render.
    /// Focuses the message box if something asked for it since the last render. Returns
    /// whether the message box is focused but not shown, which leaves the keyboard nowhere.
    pub(crate) fn focus_composer_if_asked(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let shown = self.showing_chats() && !self.showing_picks();
        if std::mem::take(&mut self.chats.focus_composer) && shown {
            window.focus(self.chats.composer.read(cx).focus_handle());
        }
        !shown
            && self
                .chats
                .composer
                .read(cx)
                .focus_handle()
                .is_focused(window)
    }

    /// The three models to download take the place of the conversation.
    fn showing_picks(&self) -> bool {
        !self.has_models() && (self.models_loaded() || self.downloading())
    }

    pub(crate) fn chats_page(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(project) = self.open_project_id() {
            return self.project_page(project, cx);
        }
        let t = self.theme;
        let no_models = self.showing_picks();
        let body: AnyElement = if no_models {
            div()
                .id("picks")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .items_center()
                .px(px(24.))
                .py(px(32.))
                .child(self.picks_view(cx))
                .into_any_element()
        } else {
            let over = t.hover;
            div()
                .id("chat-body")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(over))
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                    this.drop_images(paths, cx);
                }))
                .children(self.instructions_panel(cx))
                .child(self.conversation(cx))
                .child(self.composer_box(cx))
                .into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .when(!no_models, |d| d.child(self.chat_header(cx)))
            .children(self.chat_banners(cx))
            .child(body)
            .into_any_element()
    }

    /// The chats in the side panel, newest first.
    pub(crate) fn chat_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.side_rows();
        uniform_list(
            "chats",
            rows.len(),
            cx.processor(
                move |this: &mut Shell, range: std::ops::Range<usize>, _, cx| {
                    let t = this.theme;
                    let here = this.showing_chats() && this.open_project_id().is_none();
                    range
                        .filter_map(|i| {
                            let (id, nested) = match *rows.get(i)? {
                                SideRow::Project(id) => {
                                    return Some(this.project_row(id, cx)?.into_any_element());
                                }
                                SideRow::Chat(id, nested) => (id, nested),
                            };
                            let chat = this.chats.list.iter().find(|c| c.id == id)?;
                            Some(
                                nav_item(
                                    ("chat", id as u64),
                                    None,
                                    div()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .overflow_hidden()
                                        .child(SharedString::from(chat.title.clone())),
                                    here && this.chats.current == Some(id),
                                    &t,
                                    cx.listener(move |this, _, window, cx| {
                                        this.show_chats(cx);
                                        this.open_chat(id, window, cx)
                                    }),
                                )
                                .h(px(CHAT_ROW))
                                .when(nested, |d| d.pl(px(30.)))
                                .into_any_element(),
                            )
                        })
                        .collect::<Vec<_>>()
                },
            ),
        )
        .flex_1()
    }

    fn chat_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let chats = &self.chats;
        let title: SharedString = chats
            .current
            .and_then(|id| chats.list.iter().find(|c| c.id == id))
            .map_or("New chat".into(), |c| c.title.clone().into());
        let has_instructions = self.shown_instructions().is_some();
        let instructions_item = menu_item(
            "chat-instructions",
            Some("scroll-text"),
            if has_instructions {
                "Edit instructions"
            } else {
                "Add instructions"
            },
            &t,
            cx.listener(|this, _, window, cx| this.open_instructions(window, cx)),
        )
        .into_any_element();
        let delete_item = chats.current.map(|_| {
            menu_item(
                "chat-delete",
                Some("trash-2"),
                "Delete chat",
                &t,
                cx.listener(|this, _, _, cx| {
                    this.chats.chat_menu_open = false;
                    this.chats.confirm_delete = true;
                    cx.notify();
                }),
            )
            .into_any_element()
        });
        let move_items = chats
            .current
            .and_then(|id| chats.list.iter().find(|c| c.id == id))
            .map(|chat| self.move_items(chat, cx))
            .unwrap_or_default();
        let items: Vec<AnyElement> = std::iter::once(instructions_item)
            .chain(move_items)
            .chain(delete_item)
            .collect();
        let badge = has_instructions.then(|| {
            text_button(
                "instructions-badge",
                Some("scroll-text"),
                "Instructions",
                &t,
                cx.listener(|this, _, window, cx| this.open_instructions(window, cx)),
            )
        });
        let right: AnyElement = match (chats.current, chats.confirm_delete) {
            (_, false) => div()
                .relative()
                .flex()
                .items_center()
                .gap(px(4.))
                .children(badge)
                .child(icon_button(
                    "chat-menu",
                    "ellipsis",
                    "Chat options",
                    &t,
                    cx.listener(|this, e, _, cx| {
                        if !this.closed_by(Popup::Chat, e) {
                            this.chats.chat_menu_open = !this.chats.chat_menu_open;
                            cx.notify();
                        }
                    }),
                ))
                .when(chats.chat_menu_open, |d| {
                    d.child(popover(
                        Opens::DownLeftward,
                        menu(&t, 200., items),
                        cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                            this.close_popups(e, cx)
                        }),
                    ))
                })
                .into_any_element(),
            (None, true) => div().into_any_element(),
            (Some(id), true) => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(secondary(&t, "Delete this chat and its messages?"))
                .child(button(
                    "delete-confirm",
                    "Delete",
                    ButtonKind::Danger,
                    &t,
                    cx.listener(move |this, _, window, cx| this.delete_chat(id, window, cx)),
                ))
                .child(button(
                    "delete-cancel",
                    "Keep",
                    ButtonKind::Secondary,
                    &t,
                    cx.listener(|this, _, _, cx| {
                        this.chats.confirm_delete = false;
                        cx.notify();
                    }),
                ))
                .into_any_element(),
        };
        div()
            .h(px(44.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .pl(px(20.))
            .pr(px(8.))
            .border_b_1()
            .border_color(t.divider)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(right)
    }

    fn model_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let current = self
            .chat_remote()
            .is_none()
            .then(|| self.chat_model().map(|m| m.id))
            .flatten();
        let mut items: Vec<AnyElement> = self
            .usable_models()
            .map(|m| {
                let id = m.id;
                let fit = self.fit_label(id);
                // The user's name for it first; the file's own name beside it and on hover.
                let own = m.label.is_some().then(|| m.new.name.clone());
                let images = self.projector(id).is_some();
                menu_item(
                    ("model", id as u64),
                    Some(if current == Some(id) { "check" } else { "box" }),
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(m.display_name().to_owned()),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(6.))
                                .text_size(px(12.))
                                .whitespace_nowrap()
                                .when_some(fit, |d, (label, color)| {
                                    d.child(div().text_color(color).child(label))
                                })
                                .when(images, |d| {
                                    d.child(div().text_color(t.text_muted).child("Reads images"))
                                })
                                .when_some(own, |d, own| {
                                    d.child(
                                        div()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .text_color(t.text_muted)
                                            .child(own),
                                    )
                                }),
                        ),
                    &t,
                    cx.listener(move |this, _, _, cx| this.pick_model(id, cx)),
                )
                .py(px(4.))
                .tooltip(tooltip(model_hint(m), t))
                .into_any_element()
            })
            .collect();
        let remote = self.chat_remote();
        for server in &self.remotes.servers {
            let models: Vec<_> = self
                .remotes
                .models
                .iter()
                .filter(|m| m.server_id == server.id)
                .collect();
            if models.is_empty() {
                continue;
            }
            items.push(
                div()
                    .px(px(10.))
                    .pt(px(8.))
                    .pb(px(2.))
                    .text_size(px(12.))
                    .text_color(t.text_muted)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(format!(
                        "{} \u{b7} sent to {}",
                        server.name,
                        crate::remote_page::host_of(server)
                    ))
                    .into_any_element(),
            );
            for model in models {
                let id = model.id;
                items.push(
                    menu_item(
                        ("remote-model", id as u64),
                        Some(if remote == Some(id) {
                            "check"
                        } else {
                            "external-link"
                        }),
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(model.model.clone()),
                        &t,
                        cx.listener(move |this, _, _, cx| this.pick_remote(id, cx)),
                    )
                    .into_any_element(),
                );
            }
        }
        items.push(
            menu_item(
                "model-more",
                Some("plus"),
                "Get more models",
                &t,
                cx.listener(|this, _, _, cx| {
                    this.chats.picking_model = false;
                    this.show_models(cx);
                }),
            )
            .into_any_element(),
        );
        popover(
            Opens::Up,
            menu(&t, 300., items),
            cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| this.close_popups(e, cx)),
        )
    }

    /// How the next reply is asked for: the style, and thinking in the terms the model's
    /// template reads.
    fn sampling(&self, model: &Model) -> Sampling {
        Sampling {
            temperature: self.settings.style.temperature(),
            thinking: thinking_arg(model.new.thinking, self.settings.effort),
        }
    }

    fn set_answer(&mut self, effort: Option<Effort>, style: Option<Style>, cx: &mut Context<Self>) {
        if let Some(effort) = effort {
            self.settings.effort = effort;
        }
        if let Some(style) = style {
            self.settings.style = style;
        }
        self.chats.answer_menu_open = false;
        self.save_settings(cx);
        cx.notify();
    }

    fn answer_menu(&self, thinking: Option<Thinking>, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let (effort, style) = (self.settings.effort, self.settings.style);
        let pick = |id: &'static str,
                    label: &'static str,
                    on: bool,
                    to: (Option<Effort>, Option<Style>),
                    cx: &mut Context<Self>| {
            segment(
                id,
                label,
                on,
                &t,
                cx.listener(move |this, _, _, cx| this.set_answer(to.0, to.1, cx)),
            )
            .flex_1()
            .justify_center()
        };
        let section = |title: &'static str, choices: gpui::Div, note: &'static str| {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_muted)
                        .child(title),
                )
                .child(choices)
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.text_muted)
                        .child(note),
                )
        };
        let mut panel = div().flex().flex_col().gap(px(16.)).p(px(12.));
        match thinking {
            Some(kind @ (Thinking::Switch | Thinking::Levels)) => {
                // Only a switch can turn it off; a model with levels always thinks a little.
                let can_stop = kind == Thinking::Switch;
                let low = effort == Effort::Low || (effort == Effort::Off && !can_stop);
                let mut choices = segments(&t);
                if can_stop {
                    choices = choices.child(pick(
                        "think-off",
                        "Off",
                        effort == Effort::Off,
                        (Some(Effort::Off), None),
                        cx,
                    ));
                }
                panel = panel.child(section(
                    "Thinking",
                    choices
                        .child(pick("think-low", "Low", low, (Some(Effort::Low), None), cx))
                        .child(pick(
                            "think-medium",
                            "Medium",
                            effort == Effort::Normal,
                            (Some(Effort::Normal), None),
                            cx,
                        ))
                        .child(pick(
                            "think-high",
                            "High",
                            effort == Effort::Deep,
                            (Some(Effort::Deep), None),
                            cx,
                        )),
                    match effort {
                        Effort::Off if can_stop => "Answers at once.",
                        Effort::Off | Effort::Low => "A short look first: fast.",
                        Effort::Normal => "For most questions.",
                        Effort::Deep => "For hard problems: can think for minutes.",
                    },
                ));
            }
            Some(Thinking::None) | None => {}
        }
        panel = panel.child(section(
            "Style",
            segments(&t)
                .child(pick(
                    "style-precise",
                    "Precise",
                    style == Style::Precise,
                    (None, Some(Style::Precise)),
                    cx,
                ))
                .child(pick(
                    "style-balanced",
                    "Balanced",
                    style == Style::Balanced,
                    (None, Some(Style::Balanced)),
                    cx,
                ))
                .child(pick(
                    "style-creative",
                    "Creative",
                    style == Style::Creative,
                    (None, Some(Style::Creative)),
                    cx,
                )),
            match style {
                Style::Precise => "Facts and code: keeps to the likeliest answer.",
                Style::Balanced => "For most chats.",
                Style::Creative => "Ideas and stories: more varied.",
            },
        ));
        popover(
            Opens::Up,
            floating(
                div()
                    .w(px(340.))
                    .bg(t.panel)
                    .border_1()
                    .border_color(t.divider)
                    .child(panel),
                &t,
            ),
            cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| this.close_popups(e, cx)),
        )
        .into_any_element()
    }

    /// After the conversation changed at its end: show the end, unless the person scrolled
    /// up to read. A changed item's height is known only at the next layout, so the list
    /// is told to start from the end then rather than from where it is now.
    fn keep_at_end(&self) {
        keep_at_end(&self.chats.view, &self.chats.scrolled_up);
    }

    /// A press outside an open popover closes it. The press is kept so that the control
    /// that opened the popover does not open it again with the same press.
    fn close_popups(&mut self, press: &gpui::MouseDownEvent, cx: &mut Context<Self>) {
        let chats = &mut self.chats;
        let open = if chats.picking_model {
            Popup::Model
        } else if chats.answer_menu_open {
            Popup::Answer
        } else if chats.chat_menu_open {
            Popup::Chat
        } else {
            return;
        };
        chats.picking_model = false;
        chats.answer_menu_open = false;
        chats.chat_menu_open = false;
        chats.dismissed_by = Some((open, press.position));
        cx.notify();
    }

    /// Whether `click`, on the control that opens `popup`, is the press that just closed it.
    fn closed_by(&self, popup: Popup, click: &ClickEvent) -> bool {
        match click {
            ClickEvent::Mouse(m) => self.chats.dismissed_by == Some((popup, m.down.position)),
            ClickEvent::Keyboard(_) => false,
        }
    }

    fn chat_banners(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = self.theme;
        let mut banners = Vec::new();
        if let Some(problem) = &self.chats.problem {
            banners.push(
                banner(&t, t.warning, t.warning_bg, problem.clone())
                    .child(text_button(
                        "problem-dismiss",
                        Some("x"),
                        "Dismiss",
                        &t,
                        cx.listener(|this, _, _, cx| {
                            this.chats.problem = None;
                            cx.notify();
                        }),
                    ))
                    .into_any_element(),
            );
        }
        if let ServerState::Crashed {
            exited,
            loading,
            model_id,
            context,
        } = &self.chats.server
        {
            let (message, fix) = self.crash_message(exited, *loading, *model_id, *context);
            let details = self.chats.show_log.then(|| {
                div()
                    .pl(px(24.))
                    .font_family("Cascadia Mono")
                    .text_size(px(12.))
                    .children(
                        exited
                            .log
                            .iter()
                            .map(|l| div().child(SharedString::from(l.clone()))),
                    )
            });
            banners.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        banner(&t, t.error, t.error_bg, message.into())
                            .when_some(fix, |b, (label, fix)| {
                                b.child(button(
                                    "crash-fix",
                                    label,
                                    ButtonKind::Secondary,
                                    &t,
                                    cx.listener(move |this, _, _, cx| this.apply_fix(fix, cx)),
                                ))
                            })
                            .child(text_button(
                                "crash-details",
                                Some(if self.chats.show_log {
                                    "chevron-down"
                                } else {
                                    "chevron-right"
                                }),
                                "Details",
                                &t,
                                cx.listener(|this, _, _, cx| {
                                    this.chats.show_log = !this.chats.show_log;
                                    cx.notify();
                                }),
                            ))
                            .child(text_button(
                                "crash-report",
                                None,
                                "Report",
                                &t,
                                cx.listener(|this, _, _, cx| {
                                    this.open_report(
                                        domain::report::Kind::ModelDoesNotRun,
                                        true,
                                        cx,
                                    );
                                }),
                            )),
                    )
                    .children(details)
                    .into_any_element(),
            );
        }
        if banners.is_empty() {
            return banners;
        }
        vec![
            div()
                .px(px(20.))
                .pt(px(12.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(banners)
                .into_any_element(),
        ]
    }

    /// The chat's instructions, open for editing.
    fn instructions_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.chats.instructions_open {
            return None;
        }
        let t = self.theme;
        Some(
            div()
                .w_full()
                .flex()
                .justify_center()
                .px(px(24.))
                .pt(px(16.))
                .child(
                    div()
                        .w_full()
                        .max_w(px(COLUMN))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .p(px(12.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(t.divider)
                        .bg(t.panel)
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Instructions for this chat"),
                        )
                        .child(secondary(
                            &t,
                            "The model reads these before every message: a role, a language, \
                             how long to answer. They take part of the context. Leave empty \
                             for none.",
                        ))
                        .child(
                            div()
                                .px(px(8.))
                                .py(px(6.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(t.divider)
                                .bg(t.bg)
                                .line_height(px(22.))
                                .max_h(px(200.))
                                .child(self.chats.instructions.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(button(
                                    "instructions-save",
                                    "Save",
                                    ButtonKind::Primary,
                                    &t,
                                    cx.listener(|this, _, _, cx| this.save_instructions(cx)),
                                ))
                                .child(button(
                                    "instructions-cancel",
                                    "Cancel",
                                    ButtonKind::Secondary,
                                    &t,
                                    cx.listener(|this, _, _, cx| this.close_instructions(cx)),
                                ))
                                .child(secondary(
                                    &t,
                                    "Enter saves, Shift+Enter adds a line. Applies from the next \
                                     message.",
                                )),
                        ),
                )
                .into_any_element(),
        )
    }

    fn conversation(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        if self.chats.messages.is_empty() {
            let remote = self.chat_remote_label();
            let (head, line): (SharedString, SharedString) = match self.chat_model() {
                _ if remote.is_some() => {
                    let (model, server, host) = remote.unwrap_or_default();
                    (
                        "What can I help with?".into(),
                        format!("{model} runs on {server}. What you type here is sent to {host}.")
                            .into(),
                    )
                }
                Some(m) => (
                    "What can I help with?".into(),
                    format!(
                        "{} runs on this computer. Nothing you type here leaves it.",
                        m.display_name()
                    )
                    .into(),
                ),
                None => (
                    "Choose a model".into(),
                    "Pick one below the message box to start.".into(),
                ),
            };
            return div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .p(px(24.))
                .child(icon("message-square", 32., t.text_muted.opacity(0.6)))
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(head),
                )
                .child(div().text_color(t.text_muted).child(line))
                .into_any_element();
        }
        list(
            self.chats.view.clone(),
            cx.processor(|this: &mut Shell, ix: usize, _, cx| this.message_view(ix, cx)),
        )
        .flex_1()
        .into_any_element()
    }

    fn message_view(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let Some(message) = self.chats.messages.get(ix) else {
            return div().into_any_element();
        };
        let id = message.id;
        let live = self
            .chats
            .reply
            .as_ref()
            .filter(|r| r.message_id == Some(id))
            .map(|r| r.phase);
        let user = message.role == Role::User;
        let mut body = div().flex().flex_col().gap(px(8.)).line_height(px(22.));
        if let Some(reasoning) = message
            .reasoning
            .as_deref()
            .filter(|r| !r.trim().is_empty())
        {
            let open = self.chats.thinking_open.contains(&id);
            let words = reasoning.split_whitespace().count();
            let label = match live {
                Some(Phase::Thinking) => format!("Thinking\u{2026} {words} words"),
                _ => format!("Thought for {words} words"),
            };
            body = body.child(
                div().flex().child(
                    text_button(
                        ("thinking", id as u64),
                        Some(if open {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        }),
                        label,
                        &t,
                        cx.listener(move |this, _, _, cx| {
                            if !this.chats.thinking_open.remove(&id) {
                                this.chats.thinking_open.insert(id);
                            }
                            if let Some(ix) = this.chats.messages.iter().position(|m| m.id == id) {
                                this.chats.view.splice(ix..ix + 1, 1);
                            }
                            cx.notify();
                        }),
                    )
                    .ml(px(-6.)),
                ),
            );
            if open {
                body = body.child(
                    div()
                        .pl(px(12.))
                        .border_l_2()
                        .border_color(t.divider)
                        .text_size(px(13.))
                        .text_color(t.text_muted)
                        .child(SharedString::from(reasoning.to_owned())),
                );
            }
        }
        if !message.content.is_empty() {
            body = body.child(if user {
                div().child(SharedString::from(message.content.clone()))
            } else {
                self.reply_markdown(id, &message.content, live.is_some(), &t)
            });
        } else if matches!(live, Some(Phase::Loading)) {
            body = body.child(secondary(&t, "Loading the model\u{2026}"));
        } else if let Some(Phase::Reading(percent)) = live {
            body = body.child(secondary(
                &t,
                format!("Reading the conversation\u{2026} {percent}%"),
            ));
        } else if matches!(live, Some(Phase::Waiting)) {
            body = body.child(secondary(&t, "Waiting for the server\u{2026}"));
        } else if matches!(live, Some(Phase::Saving)) {
            body = body.child(secondary(&t, "Reading your message\u{2026}"));
        }
        let note: Option<(SharedString, gpui::Hsla)> = match (message.role, message.status, live) {
            (Role::Assistant, _, Some(_)) => None,
            (Role::Assistant, Status::Done, None) => message
                .tokens_per_second
                .map(|tps| (format!("{tps:.0} tok/s").into(), t.text_muted)),
            (_, Status::Cancelled, _) => Some(("Stopped".into(), t.warning)),
            (_, Status::Failed, _) => Some(("Failed".into(), t.error)),
            (_, Status::Interrupted, _) => Some((
                "Cut off: the app closed before the reply finished".into(),
                t.warning,
            )),
            _ => None,
        };
        let copy = (!user && live.is_none() && !message.content.is_empty()).then(|| {
            let text = message.content.clone();
            text_button(
                ("copy", id as u64),
                Some("copy"),
                "Copy",
                &t,
                move |_, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()))
                },
            )
            .ml(px(-6.))
        });
        let idle = self.chats.reply.is_none();
        let last = ix + 1 == self.chats.messages.len();
        let again = (!user && last && idle).then(|| {
            text_button(
                ("again", id as u64),
                Some("rotate-ccw"),
                "Regenerate",
                &t,
                cx.listener(|this, _, _, cx| this.regenerate(cx)),
            )
        });
        let editing = self.chats.editing == Some(id);
        let edit = (user && idle && !editing).then(|| {
            text_button(
                ("edit", id as u64),
                Some("pencil"),
                "Edit",
                &t,
                cx.listener(move |this, _, window, cx| this.edit_message(id, window, cx)),
            )
            .mr(px(-6.))
        });
        let ways = self.fork_control(message.seq, idle && !editing, cx);
        let footer =
            (note.is_some()
                || copy.is_some()
                || again.is_some()
                || edit.is_some()
                || ways.is_some())
            .then(|| {
                let ways = ways.map(|w| if user { w.mr(px(-2.)) } else { w.ml(px(-6.)) });
                let (before, after) = if user { (None, ways) } else { (ways, None) };
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .children(before)
                    .children(copy)
                    .children(again)
                    .children(note.map(|(text, color)| {
                        div().text_size(px(12.)).text_color(color).child(text)
                    }))
                    .children(after)
                    .children(edit)
            });
        // A width the layout knows before it measures the text: "full, at most 720" is
        // resolved after a first pass that measures the text at the wider width.
        let column = div().w(px(COLUMN)).max_w_full().flex().flex_col();
        let column = if user {
            let images = self.message_images(id, &message.images);
            let bubble = (!message.content.is_empty() || images.is_none()).then(|| {
                div()
                    .max_w(relative(0.8))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .bg(t.panel)
                    .border_1()
                    .border_color(if editing { t.focus_ring } else { t.divider })
                    .child(body)
            });
            column
                .items_end()
                .gap(px(6.))
                .children(images)
                .children(bubble)
        } else {
            column.gap(px(6.)).child(body)
        };
        // A column, not a row: in a row the text's height is measured at its one-line width
        // before the column's width limit applies, so long replies came out too short for
        // the list and their end hid under the message box.
        let found = self.chats.found == Some(id);
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .px(px(24.))
            .py(px(10.))
            .when(found, |d| d.bg(t.hover))
            .children(self.context_start(ix))
            .when(found, |d| {
                d.child(
                    div()
                        .w(px(COLUMN))
                        .max_w_full()
                        .pb(px(4.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(12.))
                        .text_color(t.text_muted)
                        .when(user, |d| d.justify_end())
                        .child(icon("search", 12., t.text_muted))
                        .child("Found by search"),
                )
            })
            .child(column.children(footer))
            .into_any_element()
    }

    /// "< 2 / 3 >" under a message that was answered again or rewritten: the other ways the
    /// conversation went from there.
    fn fork_control(&self, seq: i64, active: bool, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let t = self.theme;
        let (chat, forks) = self.chats.forks.as_ref()?;
        if self.chats.current != Some(*chat) {
            return None;
        }
        let fork = forks.iter().find(|f| f.seq == seq)?;
        let shown = fork.shown();
        let step = |key: &'static str, name: &'static str, tip: &'static str, to: Option<i64>| {
            let target = to.filter(|_| active);
            div()
                .id((key, seq as u64))
                .size(px(22.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .when(target.is_none(), |d| d.opacity(0.4))
                .when_some(target, |d, branch| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(t.hover))
                        .tooltip(tooltip(tip, t))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.switch_branch(branch, cx);
                        }))
                })
                .child(icon(name, 14., t.text_muted))
        };
        let before = shown
            .checked_sub(1)
            .and_then(|ix| fork.ways.get(ix).copied().flatten());
        let after = fork.ways.get(shown + 1).copied().flatten();
        Some(
            div()
                .flex()
                .items_center()
                .text_size(px(12.))
                .text_color(t.text_muted)
                .child(step(
                    "fork-back",
                    "chevron-left",
                    "Previous version",
                    before,
                ))
                .child(format!("{} / {}", shown + 1, fork.ways.len()))
                .child(step("fork-next", "chevron-right", "Next version", after)),
        )
    }

    /// Above the first message the model is still sent, once older ones no longer fit.
    fn context_start(&self, ix: usize) -> Option<AnyElement> {
        let t = self.theme;
        let from = self
            .chats
            .list
            .iter()
            .find(|c| Some(c.id) == self.chats.current)?
            .context_from?;
        let message = self.chats.messages.get(ix)?;
        let first = self.chats.messages.first()?;
        if message.seq != from || first.seq >= from {
            return None;
        }
        let rule = || div().flex_1().h(px(1.)).bg(t.divider);
        Some(
            div()
                .w(px(COLUMN))
                .max_w_full()
                .flex()
                .items_center()
                .gap(px(12.))
                .pb(px(16.))
                .child(rule())
                .child(secondary(
                    &t,
                    "The model no longer sees the messages above: they do not fit its context.",
                ))
                .child(rule())
                .into_any_element(),
        )
    }

    /// A reply drawn as Markdown: a finished one parsed once, the one being written parsed
    /// as it grows, only its unfinished tail each time.
    fn reply_markdown(&self, id: i64, text: &str, live: bool, t: &Theme) -> gpui::Div {
        let key = id as u64;
        if live {
            let mut slot = self.chats.live.borrow_mut();
            if slot.as_ref().is_none_or(|(live_id, _)| *live_id != id) {
                *slot = Some((id, markdown::Stream::default()));
            }
            if let Some((_, stream)) = slot.as_mut() {
                stream.update(text);
                return markdown_view::blocks(key, stream.blocks(), t);
            }
        }
        let mut parsed = self.chats.parsed.borrow_mut();
        if parsed.len() >= PARSED_CAP && !parsed.contains_key(&id) {
            parsed.clear();
        }
        // Ids come back after deletes (SQLite reuses the highest one), so the text decides
        // whether the parse still applies.
        let hash = text_hash(text);
        let entry = parsed.entry(id).or_insert_with(|| Parsed {
            hash,
            doc: Rc::new(markdown::parse(text)),
        });
        if entry.hash != hash {
            *entry = Parsed {
                hash,
                doc: Rc::new(markdown::parse(text)),
            };
        }
        let doc = entry.doc.clone();
        markdown_view::blocks(key, doc.blocks.iter(), t)
    }

    fn composer_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        if let Some(note) = self.runtime_note(cx) {
            return note;
        }
        let busy = self.chats.reply.is_some();
        let empty = self.chats.composer.read(cx).text().trim().is_empty()
            && self.attached.images.is_empty();
        let remote = self.chat_remote_label();
        let ready = !busy
            && !empty
            && !self.attached.busy()
            && (self.chat_model().is_some() || remote.is_some());
        let action = if busy {
            round_button("stop", "stop-solid", "Stop (Esc)", t.text, t.bg, &t)
                .on_click(cx.listener(|this, _, _, cx| this.chat_escape(cx)))
        } else {
            let (fg, bg) = if ready {
                (t.on_fill, t.fill)
            } else {
                (t.text_muted, t.press)
            };
            round_button("send", "arrow-up", "Send (Enter)", fg, bg, &t)
                .on_click(cx.listener(|this, _, _, cx| this.send(cx)))
        };
        let model_name: SharedString = match (&remote, self.chat_model()) {
            (Some((model, _, host)), _) => format!("{model} on {host}").into(),
            (None, Some(m)) => m.display_name().to_owned().into(),
            (None, None) => "Choose a model".into(),
        };
        let hint = match &remote {
            Some((_, server, host)) => Some(format!(
                "Runs on {server}. Messages in this chat are sent to {host}."
            )),
            None => self.chat_model().map(model_hint),
        };
        let picker = div()
            .relative()
            .child(
                text_button(
                    "pick-model",
                    Some(if remote.is_some() {
                        "external-link"
                    } else {
                        "box"
                    }),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(model_name)
                        .child(icon("chevron-down", 12., t.text_muted)),
                    &t,
                    cx.listener(|this, e, _, cx| {
                        if this.chats.reply.is_none() && !this.closed_by(Popup::Model, e) {
                            this.chats.picking_model = !this.chats.picking_model;
                            this.chats.answer_menu_open = false;
                            cx.notify();
                        }
                    }),
                )
                .text_color(t.text)
                .when(busy, |b| b.opacity(0.6))
                .when_some(hint.filter(|_| !self.chats.picking_model), |b, hint| {
                    b.tooltip(tooltip(hint, t))
                }),
            )
            .when(self.chats.picking_model, |d| d.child(self.model_menu(cx)));
        let thinking = self.chat_model().and_then(|m| m.new.thinking);
        let answer = div()
            .relative()
            .child(
                text_button(
                    "answer-options",
                    Some("settings-2"),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(answer_label(thinking, &self.settings))
                        .child(icon("chevron-down", 12., t.text_muted)),
                    &t,
                    cx.listener(|this, e, _, cx| {
                        if !this.closed_by(Popup::Answer, e) {
                            this.chats.answer_menu_open = !this.chats.answer_menu_open;
                            this.chats.picking_model = false;
                            cx.notify();
                        }
                    }),
                )
                .text_color(t.text),
            )
            .when(self.chats.answer_menu_open, |d| {
                d.child(self.answer_menu(thinking, cx))
            });
        div()
            .w_full()
            .flex()
            .justify_center()
            .px(px(24.))
            .pb(px(16.))
            .pt(px(4.))
            .child(
                div()
                    .w_full()
                    .max_w(px(COLUMN))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .px(px(12.))
                    .pt(px(10.))
                    .pb(px(8.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(t.divider)
                    .bg(t.bg)
                    .when(self.chats.editing.is_some(), |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .px(px(4.))
                                .text_size(px(12.))
                                .text_color(t.text_muted)
                                .child(icon("pencil", 14., t.text_muted))
                                .child(div().flex_1().min_w_0().child(
                                    "Editing your message. Sending replaces it and everything \
                                     after it.",
                                ))
                                .child(text_button(
                                    "edit-cancel",
                                    None,
                                    "Cancel",
                                    &t,
                                    cx.listener(|this, _, _, cx| this.cancel_edit(cx)),
                                )),
                        )
                    })
                    .children(self.attached_strip(cx))
                    .child(
                        div()
                            .px(px(4.))
                            .line_height(px(22.))
                            .child(self.chats.composer.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(self.attach_button(cx))
                            .child(picker)
                            .child(answer)
                            .child(div().flex_1())
                            .children(self.context_meter())
                            .child(action),
                    ),
            )
            .into_any_element()
    }

    /// "3.2K of 32K tokens": how much of the model's context the chat on screen took when
    /// it was last sent.
    fn context_meter(&self) -> Option<AnyElement> {
        let t = self.theme;
        let (chat_id, used, context) = self.chats.context_used?;
        if self.chats.current != Some(chat_id) {
            return None;
        }
        let share = f64::from(used) / f64::from(context.max(1));
        let color = if share >= 0.9 {
            t.warning
        } else {
            t.text_muted
        };
        Some(
            div()
                .id("context-meter")
                .text_size(px(12.))
                .text_color(color)
                .child(format!(
                    "{} of {} tokens",
                    format::thousands(used),
                    format::tokens(context)
                ))
                .tooltip(tooltip(
                    "How much of the model's context this chat takes. When it is full, the \
                     oldest messages are no longer sent to the model.",
                    t,
                ))
                .into_any_element(),
        )
    }

    /// In place of the message box while llama.cpp, which runs models, is not installed:
    /// what it is, its size, and the download with its progress. `None` once it is there.
    fn runtime_note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let package = self.runtime_package();
        let note = match &self.runtime {
            RuntimeState::Installed(_) => return None,
            RuntimeState::Checking => div().into_any_element(),
            RuntimeState::Installing {
                stage: Stage::Downloading(Progress { done, total }),
                ..
            } => centered_note(
                &t,
                format!(
                    "Downloading llama.cpp, which runs models: {} of {}",
                    format::bytes(*done),
                    format::bytes(*total)
                ),
                Some(
                    button(
                        "runtime-cancel",
                        "Cancel",
                        ButtonKind::Secondary,
                        &t,
                        cx.listener(|this, _, _, cx| {
                            this.cancel_install();
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
                ),
            ),
            RuntimeState::Installing { .. } => {
                centered_note(&t, "Unpacking llama.cpp\u{2026}", None)
            }
            RuntimeState::Missing { .. } if self.settings.work_offline => centered_note(
                &t,
                "Chats need llama.cpp, the program that runs models. Work offline is on, so it                  cannot be downloaded.",
                Some(
                    button(
                        "runtime-network",
                        "Network settings",
                        ButtonKind::Secondary,
                        &t,
                        cx.listener(|this, _, _, cx| {
                            this.open_settings(SettingsSection::Network, cx)
                        }),
                    )
                    .into_any_element(),
                ),
            ),
            RuntimeState::Missing { downloaded } => {
                let text = match &self.runtime_error {
                    Some(error) => format!("{error} Try again, or check the network."),
                    None => format!(
                        "Chats need llama.cpp, the program that runs models: {} from GitHub, \
                         downloaded once.",
                        format::bytes(package.size())
                    ),
                };
                let label = if *downloaded > 0 {
                    "Resume download"
                } else {
                    "Download"
                };
                centered_note(
                    &t,
                    text,
                    Some(
                        button(
                            "runtime-download",
                            label,
                            ButtonKind::Primary,
                            &t,
                            cx.listener(|this, _, _, cx| this.install_runtime(cx)),
                        )
                        .into_any_element(),
                    ),
                )
            }
        };
        Some(note)
    }

    fn server_exited(&mut self, generation: u64, exited: Exited, cx: &mut Context<Self>) {
        if self.chats.server_generation != generation {
            return;
        }
        let (model_id, context) = match &self.chats.server {
            ServerState::Ready {
                model_id, context, ..
            } => (*model_id, *context),
            _ => return,
        };
        self.chats.server = ServerState::Crashed {
            exited,
            loading: false,
            model_id,
            context,
        };
        self.chats.show_log = false;
        cx.notify();
    }

    /// What the runtime is doing, for the status bar; `None` while it is not running.
    /// What llama.cpp allocated for `model_id`, if it is the loaded model.
    pub(crate) fn measured_for(&self, model_id: i64) -> Vec<DeviceUsage> {
        match &self.chats.server {
            ServerState::Ready {
                model_id: running,
                server,
                ..
            } if *running == model_id => server.measured(),
            _ => Vec::new(),
        }
    }

    /// What the banner says about a stopped runtime, and the fix it offers.
    fn crash_message(
        &self,
        exited: &Exited,
        loading: bool,
        model_id: i64,
        context: u32,
    ) -> (String, Option<(&'static str, Fix)>) {
        let name = self
            .listed_model(model_id)
            .map_or_else(|| "The model".to_owned(), |m| m.display_name().to_owned());
        let cuda = self.runtime_package().backend == runtime::Backend::Cuda;
        match runtime::diagnose(exited) {
            Diagnosis::OutOfMemory if context > SHORT_CONTEXT => (
                format!(
                    "{name} ran out of memory with a {} context. A shorter context needs less; \
                     closing other programs frees more.",
                    format::tokens(context)
                ),
                Some(("Use a 4K context", Fix::ShorterContext)),
            ),
            Diagnosis::OutOfMemory => (
                format!(
                    "{name} does not fit in the memory that is free now. Close other programs, \
                     or pick a smaller file of this model in Discover."
                ),
                None,
            ),
            Diagnosis::DamagedFile => (
                format!(
                    "{name}'s file is damaged or incomplete, so llama.cpp cannot read it. \
                     Delete it and download it again, or import a whole copy."
                ),
                Some(("Open My models", Fix::OpenModels)),
            ),
            Diagnosis::UnknownArchitecture(arch) => (
                format!(
                    "This version of llama.cpp cannot run {} models yet. A later version of \
                     Litebrisk LLM may.",
                    arch.as_deref().unwrap_or("this kind of")
                ),
                None,
            ),
            Diagnosis::MissingLibrary if cuda => (
                format!(
                    "CUDA could not start. It needs NVIDIA driver {} or newer and a GeForce 16, \
                     RTX 20 or newer card. Update the driver from nvidia.com, or turn CUDA off.",
                    runtime::CUDA_MIN_DRIVER
                ),
                Some(("Turn CUDA off", Fix::TurnCudaOff)),
            ),
            Diagnosis::MissingLibrary => (
                "A file llama.cpp needs could not be loaded. Installing llama.cpp again usually \
                 fixes this."
                    .to_owned(),
                Some(("Install llama.cpp again", Fix::ReinstallRuntime)),
            ),
            Diagnosis::PortTaken => (
                "Another program took the port llama.cpp was given. Send your message again."
                    .to_owned(),
                None,
            ),
            Diagnosis::Unknown => {
                let code = exited
                    .code
                    .map_or_else(|| "unknown".to_owned(), |c| c.to_string());
                let text = if loading {
                    format!(
                        "{name} could not be loaded (exit code {code}). The file may be damaged, \
                         or the model may need more memory than is free."
                    )
                } else {
                    format!(
                        "The runtime stopped unexpectedly (exit code {code}). Your next message \
                         starts it again."
                    )
                };
                (text, None)
            }
        }
    }

    fn apply_fix(&mut self, fix: Fix, cx: &mut Context<Self>) {
        let ServerState::Crashed { model_id, .. } = &self.chats.server else {
            return;
        };
        let model_id = *model_id;
        self.chats.server = ServerState::Stopped;
        match fix {
            Fix::ShorterContext => {
                let mut own = self
                    .listed_model(model_id)
                    .map(|m| m.overrides)
                    .unwrap_or_default();
                own.context_tokens = Some(Some(SHORT_CONTEXT));
                self.set_model_overrides(model_id, own, cx);
            }
            Fix::OpenModels => self.show_models(cx),
            Fix::TurnCudaOff => self.set_cuda(false, cx),
            Fix::ReinstallRuntime => self.reinstall_runtime(cx),
        }
        cx.notify();
    }

    /// The runtime's exit, and its last log lines, if it stopped on its own.
    pub(crate) fn crash(&self) -> Option<&Exited> {
        match &self.chats.server {
            ServerState::Crashed { exited, .. } => Some(exited),
            _ => None,
        }
    }

    /// The model the runtime runs or is loading.
    pub(crate) fn loaded_model_id(&self) -> Option<i64> {
        match &self.chats.server {
            ServerState::Starting { model_id, .. } | ServerState::Ready { model_id, .. } => {
                Some(*model_id)
            }
            ServerState::Stopped | ServerState::Crashed { .. } => None,
        }
    }

    /// Lends the runtime to a local API request (ADR 0012), loading `model` first if it is
    /// not loaded. A reply being written on another model is never cut off for it.
    pub(crate) fn lend_runtime(
        &mut self,
        model: &Model,
        api_id: String,
        reply: oneshot::Sender<Result<api::Lease, api::Refusal>>,
        cx: &mut Context<Self>,
    ) {
        if self.measuring().is_some() {
            let _ = reply.send(Err(api::Refusal::Unavailable(
                "the app is measuring a model's speed; try again in a minute".into(),
            )));
            return;
        }
        // A chat's reading being saved goes first, or the request's would be saved instead.
        if let Some(saving) = self.chats.saving.clone() {
            let model = model.clone();
            cx.spawn(async move |this, cx| {
                let _ = saving.await;
                let _ = this.update(cx, |this, cx| this.lend_runtime(&model, api_id, reply, cx));
            })
            .detach();
            return;
        }
        let busy = self.chats.reply.is_some() || self.api.leases > 0;
        let (running, ready) = match &self.chats.server {
            ServerState::Ready {
                model_id, server, ..
            } if *model_id == model.id => (None, Some((server.port(), server.key().to_owned()))),
            ServerState::Ready { model_id, .. } | ServerState::Starting { model_id, .. } => {
                (Some(*model_id), None)
            }
            ServerState::Stopped | ServerState::Crashed { .. } => (None, None),
        };
        if let Some((port, key)) = ready {
            let lease = self.grant(port, key, api_id, cx);
            let _ = reply.send(Ok(lease));
            return;
        }
        if let Some(running) = running.filter(|r| busy && *r != model.id) {
            let name = self.usable_models().find(|m| m.id == running).map_or_else(
                || "Another model".to_owned(),
                |m| m.display_name().to_owned(),
            );
            let _ = reply.send(Err(api::Refusal::Busy { running: name }));
            return;
        }
        let Some(launch) = self.launch_for(model) else {
            let _ = reply.send(Err(api::Refusal::Unavailable(
                "the runtime is not installed yet; open My models in the app to install it".into(),
            )));
            return;
        };
        let model_id = model.id;
        cx.spawn(async move |this, cx| {
            // A caller that hangs up during the load does not stop it: the model is then
            // loaded for whoever asks next, and unloads when idle.
            let loaded = ensure_server(&this, cx, model_id, launch, &Cancel::new()).await;
            let _ = this.update(cx, |this, cx| {
                let answer = match loaded {
                    Ok(()) => match &this.chats.server {
                        ServerState::Ready {
                            model_id: running,
                            server,
                            ..
                        } if *running == model_id => {
                            let (port, key) = (server.port(), server.key().to_owned());
                            Ok(this.grant(port, key, api_id, cx))
                        }
                        _ => Err(api::Refusal::Failed(
                            "the model was unloaded before it could answer".into(),
                        )),
                    },
                    Err(Outcome::Failed(Some(reason))) => {
                        Err(api::Refusal::Failed(reason.to_string()))
                    }
                    Err(Outcome::Failed(None)) => Err(api::Refusal::Failed(
                        "the runtime stopped while loading the model; the app shows its last \
                         log lines in a chat"
                            .into(),
                    )),
                    Err(Outcome::Cancelled | Outcome::Done(_)) => Err(api::Refusal::Failed(
                        "loading the model was cancelled".into(),
                    )),
                };
                // If the caller is gone, the lease comes straight back.
                let _ = reply.send(answer);
            });
        })
        .detach();
    }

    /// A lease on the running runtime; the model counts as in use until it comes back.
    fn grant(
        &mut self,
        port: u16,
        key: String,
        api_id: String,
        cx: &mut Context<Self>,
    ) -> api::Lease {
        let (lease, released) = api::Lease::new(port, key, api_id);
        self.api.leases += 1;
        self.chats.slot = None;
        cx.spawn(async move |this, cx| {
            let _ = released.await;
            let _ = this.update(cx, |this, cx| {
                this.api.leases = this.api.leases.saturating_sub(1);
                this.stop_when_idle(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        lease
    }

    pub(crate) fn runtime_status(&self) -> Option<SharedString> {
        let name = |id: i64| {
            self.usable_models()
                .find(|m| m.id == id)
                .map_or_else(|| "The model".to_owned(), |m| m.display_name().to_owned())
        };
        match &self.chats.server {
            ServerState::Starting { model_id, .. } => {
                Some(format!("Loading {}\u{2026}", name(*model_id)).into())
            }
            ServerState::Ready {
                model_id,
                server,
                context,
                fell_back,
            } => {
                let mut line = format!(
                    "{} loaded, {}-token context",
                    name(*model_id),
                    format::tokens(*context)
                );
                if let Some(memory) = memory_text(&server.measured(), &self.gpus) {
                    line.push_str(", ");
                    line.push_str(&memory);
                }
                if *fell_back {
                    line.push_str(". Runs on the processor: the graphics card could not load it");
                }
                if self.measuring().is_some() {
                    line.push_str(". Measuring its speed");
                } else if self.api.leases > 0 {
                    line.push_str(". Answering the local API");
                } else if self.chats.reply.is_none() {
                    line.push_str(". Unloads after 30 min without a message");
                }
                Some(line.into())
            }
            ServerState::Stopped | ServerState::Crashed { .. } => None,
        }
    }
}

/// The width of the conversation column: lines short enough to read.
const COLUMN: f32 = 720.;

fn banner(t: &Theme, color: gpui::Hsla, bg: gpui::Hsla, text: SharedString) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .px(px(12.))
        .py(px(8.))
        .rounded(px(8.))
        .bg(bg)
        .text_color(color)
        .child(icon("triangle-alert", 16., color))
        .child(div().flex_1().min_w_0().child(text))
        .text_color(t.text)
}

fn centered_note(
    t: &Theme,
    text: impl Into<SharedString>,
    action: Option<AnyElement>,
) -> AnyElement {
    div()
        .w_full()
        .flex()
        .justify_center()
        .px(px(24.))
        .pb(px(16.))
        .child(
            div()
                .w_full()
                .max_w(px(COLUMN))
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(16.))
                .py(px(12.))
                .rounded(px(12.))
                .border_1()
                .border_color(t.divider)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(t.text_muted)
                        .child(text.into()),
                )
                .children(action),
        )
        .into_any_element()
}

/// The round Send and Stop button at the end of the message box.
fn round_button(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    fg: gpui::Hsla,
    bg: gpui::Hsla,
    t: &Theme,
) -> gpui::Stateful<gpui::Div> {
    let ring = t.focus_ring;
    div()
        .id(id)
        .tab_index(0)
        .size(px(32.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(if bg == t.bg { t.divider } else { bg })
        .cursor_pointer()
        .hover(|s| s.opacity(0.88))
        .focus(move |s| s.border_color(ring))
        .tooltip(tooltip(label, *t))
        .child(icon(icon_name, 16., fg))
}

/// How a load ended, for whoever waits on it.
#[derive(Clone)]
enum StartEnd {
    Ready,
    Cancelled,
    /// The reason, unless a banner already shows it.
    Failed(Option<SharedString>),
}

enum Outcome {
    Done(runtime::Finished),
    Cancelled,
    /// The reason, unless a banner already shows it.
    Failed(Option<SharedString>),
}

type Weak = gpui::WeakEntity<Shell>;

/// What answers a reply: the runtime on this computer, or a remote server (ADR 0016).
enum Engine {
    Local {
        model_id: i64,
        sampling: Sampling,
        launch: (Launch, Option<HelperTarget>),
    },
    Remote {
        remote_model_id: i64,
        base: net::Url,
        model: String,
        /// The server's key, being read from Credential Manager.
        key: gpui::Task<Result<Option<String>, SharedString>>,
        temperature: f64,
    },
}

/// Saves the message, starts the runtime if needed and streams the reply into the chat.
async fn run_reply(
    this: &Weak,
    cx: &mut gpui::AsyncApp,
    ask: Ask,
    engine: Engine,
    cancel: Cancel,
) -> Outcome {
    let (model_id, remote_model_id) = match &engine {
        Engine::Local { model_id, .. } => (Some(*model_id), None),
        Engine::Remote {
            remote_model_id, ..
        } => (None, Some(*remote_model_id)),
    };
    let failed = |what: &str, error: &dyn std::fmt::Display| {
        Outcome::Failed(Some(format!("{what}: {error}.").into()))
    };
    let Ok((db, chat_id, instructions, project)) = this.update(cx, |this, _| {
        (
            this.db.clone(),
            this.chats.current,
            this.chats.instructions_new.clone(),
            this.chats.project_for_new,
        )
    }) else {
        return Outcome::Cancelled;
    };

    let (from_seq, text, images) = match ask {
        Ask::Send { text, images } => (None, Some(text), images),
        Ask::Again { from_seq } => (Some(from_seq), None, Vec::new()),
        Ask::Edit {
            from_seq,
            text,
            images,
        } => (Some(from_seq), Some(text), images),
    };
    let chat_id = match chat_id {
        Some(id) => id,
        None => match db
            .create_chat_in(
                title_for(text.as_deref().unwrap_or_default()),
                model_id,
                remote_model_id,
                instructions.as_deref(),
                project,
            )
            .await
        {
            Ok(chat) => {
                let id = chat.id;
                let _ = this.update(cx, |this, cx| {
                    this.chats.instructions_new = None;
                    this.chats.project_for_new = None;
                    this.chats.list.insert(0, chat);
                    if let Some(reply) = &mut this.chats.reply {
                        reply.chat_id = Some(id);
                    }
                    // The new chat is the one on screen unless the user moved on meanwhile.
                    if this.chats.current.is_none() && this.chats.messages.is_empty() {
                        this.chats.current = Some(id);
                    }
                    cx.notify();
                });
                id
            }
            Err(error) => return failed("The chat could not be saved", &error),
        },
    };
    if let Some(seq) = from_seq {
        if let Err(error) = db.branch_from(chat_id, seq).await {
            return failed("The chat could not be saved", &error);
        }
        let _ = this.update(cx, |this, cx| {
            this.drop_messages_from(chat_id, seq, cx);
            if let Some(chat) = this.chats.list.iter_mut().find(|c| c.id == chat_id) {
                chat.context_from = chat.context_from.filter(|from| *from < seq);
            }
        });
    }
    if let Some(text) = text {
        let question = match db
            .add_message_with_images(chat_id, Role::User, text, Status::Done, images)
            .await
        {
            Ok(m) => m,
            Err(error) => return failed("The message could not be saved", &error),
        };
        let _ = this.update(cx, |this, cx| this.show_message(question, cx));
    }
    let answer = match db
        .add_message(chat_id, Role::Assistant, String::new(), Status::Streaming)
        .await
    {
        Ok(m) => m,
        Err(error) => return failed("The reply could not be saved", &error),
    };
    let answer_id = answer.id;
    let _ = this.update(cx, |this, cx| {
        if let Some(reply) = &mut this.chats.reply {
            reply.message_id = Some(answer_id);
            reply.phase = if model_id.is_some() {
                Phase::Loading
            } else {
                Phase::Waiting
            };
        }
        this.show_message(answer, cx);
        // The new way is in place now, beside the ones set aside.
        if from_seq.is_some() {
            this.load_forks(chat_id, cx);
        }
    });
    let (instructions, context_from) = this
        .update(cx, |this, _| {
            this.chats.list.iter().find(|c| c.id == chat_id).map(|c| {
                let project = c
                    .project_id
                    .and_then(|p| this.project(p))
                    .and_then(|p| p.instructions.as_deref());
                (
                    combined_instructions(project, c.instructions.as_deref()),
                    c.context_from,
                )
            })
        })
        .ok()
        .flatten()
        .unwrap_or_default();
    let messages = match db.messages(chat_id).await {
        Ok(messages) => messages,
        Err(error) => return failed("The chat could not be read", &error),
    };

    let (model_id, sampling, launch) = match engine {
        Engine::Local {
            model_id,
            sampling,
            launch,
        } => (model_id, sampling, launch),
        Engine::Remote {
            base,
            model,
            key,
            temperature,
            ..
        } => {
            let key = match key.await {
                Ok(key) => key,
                Err(problem) => return Outcome::Failed(Some(problem)),
            };
            let start = messages
                .iter()
                .position(|m| context_from.is_none_or(|seq| m.seq >= seq))
                .unwrap_or(messages.len());
            let history = history(instructions.as_deref(), &messages[start..], &Images::new());
            let remote = runtime::RemoteModel { base, key, model };
            let (sender, deltas) = futures::channel::mpsc::unbounded();
            let Ok(done) = this.update(cx, |this, _| {
                runtime::remote_reply(
                    &this.net,
                    &remote,
                    &history,
                    temperature,
                    move |delta| {
                        let _ = sender.unbounded_send(delta);
                    },
                    &cancel,
                )
            }) else {
                return Outcome::Cancelled;
            };
            return stream_reply(this, cx, done, deltas).await;
        }
    };
    if let Err(outcome) = ensure_server(this, cx, model_id, launch, &cancel).await {
        return outcome;
    }
    if cancel.is_cancelled() {
        return Outcome::Cancelled;
    }
    let images = match read_images(this, cx, &messages, context_from).await {
        Ok(images) => images,
        Err(outcome) => return outcome,
    };
    let sent = Sent {
        chat_id,
        instructions: instructions.as_deref(),
        messages: &messages,
        images: &images,
    };
    let history = match fit_context(
        this,
        cx,
        &db,
        sent,
        context_from,
        sampling.thinking,
        &cancel,
    )
    .await
    {
        Ok(history) => history,
        Err(outcome) => return outcome,
    };
    crate::readings::saved(this, cx).await;
    crate::readings::restore_reading(this, cx, chat_id, model_id, &cancel).await;
    if cancel.is_cancelled() {
        return Outcome::Cancelled;
    }

    let (sender, deltas) = futures::channel::mpsc::unbounded();
    let Ok(Some(done)) = this.update(cx, |this, _| match &this.chats.server {
        ServerState::Ready { server, .. } => Some(runtime::reply(
            &this.net,
            server,
            &history,
            sampling,
            move |delta| {
                let _ = sender.unbounded_send(delta);
            },
            &cancel,
        )),
        _ => None,
    }) else {
        return Outcome::Failed(Some("The runtime stopped before it could answer.".into()));
    };
    stream_reply(this, cx, done, deltas).await
}

/// Shows the reply as it streams in, and what its end means.
async fn stream_reply(
    this: &Weak,
    cx: &mut gpui::AsyncApp,
    done: impl Future<Output = Result<runtime::Finished, ChatError>>,
    mut deltas: futures::channel::mpsc::UnboundedReceiver<Delta>,
) -> Outcome {
    let drain = async {
        while let Some(first) = deltas.next().await {
            let mut batch = vec![first];
            while let Ok(more) = deltas.try_recv() {
                batch.push(more);
            }
            let _ = this.update(cx, |this, cx| this.apply_deltas(batch, cx));
        }
    };
    let (result, ()) = futures::join!(done, drain);
    match result {
        Ok(finished) => Outcome::Done(finished),
        Err(
            ChatError::Local(LocalError::Cancelled)
            | ChatError::Remote(net::RemoteError::Cancelled),
        ) => Outcome::Cancelled,
        Err(ChatError::Remote(error)) if error.is_unauthorized() => Outcome::Failed(Some(
            "The server refused the key. Remove the server in Settings > Remote servers and \
             add it again with a working key."
                .into(),
        )),
        Err(ChatError::Remote(net::RemoteError::Offline)) => Outcome::Failed(Some(
            "Work offline is on, so nothing is sent to the server. Turn it off in Settings > \
             Network to use remote models."
                .into(),
        )),
        Err(ChatError::Local(LocalError::Status { body, .. }))
            if body.contains("exceed_context_size_error") =>
        {
            Outcome::Failed(Some(
                "The chat no longer fits the model's context. Start a new chat, or choose a \
                 longer context in Settings > Models."
                    .into(),
            ))
        }
        Err(error) => Outcome::Failed(Some(
            format!("{}.", format::sentence(&error.to_string())).into(),
        )),
    }
}

/// A chat's conversation as it is sent to the model.
#[derive(Clone, Copy)]
struct Sent<'a> {
    chat_id: i64,
    instructions: Option<&'a str>,
    /// All its messages, in order.
    messages: &'a [Message],
    /// The images to send, by file; empty when the model does not read images.
    images: &'a Images,
}

type Images = HashMap<String, Arc<[u8]>>;

/// The images of the messages that may be sent, read off the UI thread. None when the
/// loaded model does not read images; an image of the newest message that cannot be read
/// stops the reply, an older one is left out.
async fn read_images(
    this: &Weak,
    cx: &mut gpui::AsyncApp,
    messages: &[Message],
    context_from: Option<i64>,
) -> Result<Images, Outcome> {
    let newest = messages
        .iter()
        .rev()
        .find(|m| m.role == Role::User)
        .map(|m| m.id);
    let wanted: Vec<(String, bool)> = messages
        .iter()
        .filter(|m| context_from.is_none_or(|seq| m.seq >= seq))
        .flat_map(|m| {
            m.images
                .iter()
                .map(move |i| (i.file.clone(), Some(m.id) == newest))
        })
        .collect();
    if wanted.is_empty() {
        return Ok(Images::new());
    }
    let Ok((reads, dir)) = this.update(cx, |this, _| {
        let reads = matches!(&this.chats.server, ServerState::Ready { server, .. } if server.reads_images());
        (reads, this.folder.images_dir())
    }) else {
        return Err(Outcome::Cancelled);
    };
    if !reads {
        if wanted.iter().any(|(_, newest)| *newest) {
            return Err(Outcome::Failed(Some(
                "The runtime could not load this model's image support, so it reads text \
                 only. Edit the message and remove the images, or choose another model."
                    .into(),
            )));
        }
        return Ok(Images::new());
    }
    cx.background_executor()
        .spawn(async move {
            let mut images = Images::new();
            for (file, newest) in wanted {
                if images.contains_key(&file) {
                    continue;
                }
                let read = store::image_path(&dir, &file).and_then(|path| std::fs::read(path).ok());
                match read {
                    Some(bytes) => {
                        images.insert(file, Arc::from(bytes));
                    }
                    None if newest => {
                        return Err(Outcome::Failed(Some(
                            "An image of this message is missing from the data folder. Edit \
                             the message and attach it again."
                                .into(),
                        )));
                    }
                    None => {}
                }
            }
            Ok(images)
        })
        .await
}

/// The conversation to send: from where it was last trimmed, and trimmed further when it
/// and room for the reply no longer fit the context. Many turns go at once, so the runtime
/// can keep reusing what it read of the conversation's start; a trim makes it read the
/// whole conversation again.
async fn fit_context(
    this: &Weak,
    cx: &mut gpui::AsyncApp,
    db: &store::Db,
    sent: Sent<'_>,
    saved_from: Option<i64>,
    thinking: ThinkingArg,
    cancel: &Cancel,
) -> Result<Vec<runtime::Message>, Outcome> {
    let Sent {
        chat_id,
        instructions,
        messages,
        images,
    } = sent;
    let mut from = saved_from;
    // A few rounds: the first trim is an estimate from the count, the next one checks it.
    for _ in 0..4 {
        let start = messages
            .iter()
            .position(|m| from.is_none_or(|seq| m.seq >= seq))
            .unwrap_or(messages.len());
        let history = history(instructions, &messages[start..], images);
        let Ok(Some((count, context))) = this.update(cx, |this, _| match &this.chats.server {
            ServerState::Ready {
                server, context, ..
            } => Some((
                runtime::count_tokens(&this.net, server, &history, cancel),
                *context,
            )),
            _ => None,
        }) else {
            return Ok(history);
        };
        let tokens = match count.await {
            Ok(tokens) => tokens,
            Err(ChatError::Local(LocalError::Cancelled)) => return Err(Outcome::Cancelled),
            // Counting helps but is not needed: the runtime refuses a conversation that does
            // not fit, and the reply says so.
            Err(_) => return Ok(history),
        };
        let room = context.saturating_sub(runtime::reply_room(context, thinking));
        if tokens <= room {
            if from != saved_from {
                // Not saved, the chat is trimmed again next time: the same, from the start.
                let _ = db.set_context_from(chat_id, from).await;
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(chat) = this.chats.list.iter_mut().find(|c| c.id == chat_id) {
                    chat.context_from = from;
                }
                // A saved reading starts where the chat started before; it shares nothing
                // with the trimmed one.
                if from != saved_from {
                    this.forget_readings(move |chat, _| chat == chat_id, cx);
                }
                this.chats.context_used = Some((chat_id, tokens, context));
                // The divider moves above the first message still sent.
                if from != saved_from
                    && this.chats.current == Some(chat_id)
                    && let Some(ix) = this.chats.messages.iter().position(|m| Some(m.seq) == from)
                {
                    this.chats.view.splice(ix..ix + 1, 1);
                }
                cx.notify();
            });
            return Ok(history);
        }
        let kept: Vec<(i64, runtime::Turn)> = messages[start..]
            .iter()
            .filter(|m| sendable(m))
            .map(|m| {
                let turn = runtime::Turn {
                    role: runtime_role(m.role),
                    len: m.content.len(),
                };
                (m.seq, turn)
            })
            .collect();
        let turns: Vec<runtime::Turn> = kept.iter().map(|(_, turn)| *turn).collect();
        let fixed = instructions.map_or(0, str::len);
        match runtime::trim_point(&turns, fixed, tokens, room) {
            Some(ix) if ix > 0 => from = Some(kept[ix].0),
            _ => break,
        }
    }
    let context = this
        .update(cx, |this, _| match &this.chats.server {
            ServerState::Ready { context, .. } => format::tokens(*context),
            _ => "its".to_owned(),
        })
        .unwrap_or_else(|_| "its".to_owned());
    Err(Outcome::Failed(Some(
        format!(
            "This message is too long for the model's context of {context} tokens, with room \
             left for the reply. Shorten it, or choose a longer context in Settings > Models."
        )
        .into(),
    )))
}

fn runtime_role(role: Role) -> runtime::Role {
    match role {
        Role::System => runtime::Role::System,
        Role::User => runtime::Role::User,
        Role::Assistant => runtime::Role::Assistant,
    }
}

/// What the loaded model takes, as llama.cpp measured it: "8.9 GB of memory", or with a
/// graphics card that has memory of its own, "7.6 GB on the graphics card and 0.4 GB of
/// memory". A card that borrows system memory counts as memory, as in the fit view; a card
/// the planner has not described counts as one unless it is CUDA, which needs its own.
fn memory_text(devices: &[DeviceUsage], gpus: &[Gpu]) -> Option<String> {
    let own = |name: &str| {
        gpus.iter()
            .find(|g| g.device == name)
            .map_or(name.starts_with("CUDA"), |g| !g.shared)
    };
    let (mut card, mut system) = (0u64, 0u64);
    for d in devices {
        let total = d.usage.total();
        match &d.device {
            Device::Gpu(name) if own(name) => card = card.saturating_add(total),
            _ => system = system.saturating_add(total),
        }
    }
    match (card, system) {
        (0, 0) => None,
        (0, system) => Some(format!("{} of memory", format::bytes(system))),
        (card, 0) => Some(format!("{} on the graphics card", format::bytes(card))),
        (card, system) => Some(format!(
            "{} on the graphics card and {} of memory",
            format::bytes(card),
            format::bytes(system)
        )),
    }
}

/// Waits until the runtime runs `model_id`: joins a load already under way for it, or
/// starts one. Stopping the reply while it loads stops the load too.
async fn ensure_server(
    this: &Weak,
    cx: &mut gpui::AsyncApp,
    model_id: i64,
    launch: (Launch, Option<HelperTarget>),
    cancel: &Cancel,
) -> Result<(), Outcome> {
    let done = this
        .update(cx, |this, cx| match &this.chats.server {
            ServerState::Ready {
                model_id: running, ..
            } if *running == model_id => Ok(None),
            ServerState::Starting {
                model_id: loading,
                done,
                ..
            } if *loading == model_id => Ok(Some(done.clone())),
            // The runtime is measuring a model's speed (ADR 0015).
            _ if this.measuring().is_some() => Err(Outcome::Failed(Some(
                "My models is measuring a model's speed. Send again when it is done, or stop \
                 it there."
                    .into(),
            ))),
            // A reply to the local API runs on another model; it is not cut off (ADR 0012).
            ServerState::Ready {
                model_id: running, ..
            } if this.api.leases > 0 => {
                let name = this.usable_models().find(|m| m.id == *running).map_or_else(
                    || "another model".to_owned(),
                    |m| m.display_name().to_owned(),
                );
                Err(Outcome::Failed(Some(
                    format!(
                        "The local API is answering with {name}. Send again when it is done, \
                         or switch this chat to {name}."
                    )
                    .into(),
                )))
            }
            // Another model, a crashed runtime or none: start afresh.
            _ => Ok(Some(this.start_server(model_id, launch, cx))),
        })
        .map_err(|_| Outcome::Cancelled)??;
    let Some(done) = done else {
        return Ok(());
    };
    let stopped = cancel.cancelled();
    futures::pin_mut!(stopped);
    match futures::future::select(done, stopped).await {
        Either::Left((Ok(StartEnd::Ready), _)) => Ok(()),
        Either::Left((Ok(StartEnd::Failed(reason)), _)) => Err(Outcome::Failed(reason)),
        Either::Left((Ok(StartEnd::Cancelled) | Err(_), _)) => Err(Outcome::Cancelled),
        Either::Right(((), _)) => {
            let _ = this.update(cx, |this, cx| {
                if matches!(this.chats.server, ServerState::Starting { model_id: m, .. } if m == model_id)
                {
                    this.stop_server(cx);
                }
            });
            Err(Outcome::Cancelled)
        }
    }
}

/// Loads `model_id` exactly as `launch` says, stopping whatever runs now, for measuring
/// its speed (ADR 0015). The error is the reason, when there is one to tell.
pub(crate) async fn load_as_given(
    this: &Weak,
    cx: &mut gpui::AsyncApp,
    model_id: i64,
    launch: Launch,
    cancel: &Cancel,
) -> Result<(), Option<SharedString>> {
    let done = this
        .update(cx, |this, cx| {
            this.start_server(model_id, (launch, None), cx)
        })
        .map_err(|_| None)?;
    let stopped = cancel.cancelled();
    futures::pin_mut!(stopped);
    match futures::future::select(done, stopped).await {
        Either::Left((Ok(StartEnd::Ready), _)) => Ok(()),
        Either::Left((Ok(StartEnd::Failed(reason)), _)) => Err(reason),
        Either::Left((Ok(StartEnd::Cancelled) | Err(_), _)) | Either::Right(((), _)) => Err(None),
    }
}

/// Plans and starts the runtime with `model_id`. `generation` is the server generation
/// the load belongs to: once it changes, the load is no longer wanted.
async fn load(
    this: &Weak,
    cx: &mut gpui::AsyncApp,
    model_id: i64,
    (mut launch, target): (Launch, Option<HelperTarget>),
    cancel: &Cancel,
    generation: u64,
) -> StartEnd {
    if let Some(target) = target {
        let (runtime_dir, model) = (launch.runtime.clone(), launch.model.clone());
        let helper = target.helper.clone();
        let planned = cx
            .background_executor()
            .spawn(async move { runtime::plan_with_helper(&runtime_dir, &model, target) })
            .await;
        // Without a plan the model still gets a short context that nearly always fits, and
        // no helper.
        if let Ok(plan) = planned {
            launch.context = plan.estimate.context;
            launch.helper = plan.helper.and(helper);
        }
    }
    let (context, cpu_only) = (launch.context, launch.cpu_only);
    let wants_helper = launch.helper.is_some();
    let Ok(start) = this.update(cx, |this, _| {
        (this.chats.server_generation == generation && !cancel.is_cancelled())
            .then(|| runtime::start(&this.net, launch, cancel))
    }) else {
        return StartEnd::Cancelled;
    };
    let Some(start) = start else {
        return StartEnd::Cancelled;
    };
    let result = start.await;
    let mut exited_watch = None;
    let end = this.update(cx, |this, cx| {
        let current = this.chats.server_generation == generation;
        let end = match result {
            Ok((server, exited)) if current => {
                if wants_helper && !server.helped() {
                    this.chats.helper_dropped = Some(model_id);
                }
                this.chats.server = ServerState::Ready {
                    model_id,
                    fell_back: server.on_processor() && !cpu_only,
                    server,
                    context,
                };
                // A load nobody sends to unloads like a model nobody talks to.
                this.stop_when_idle(cx);
                exited_watch = Some(exited);
                StartEnd::Ready
            }
            Ok((server, _)) => {
                server.stop();
                StartEnd::Cancelled
            }
            Err(StartError::Cancelled) => StartEnd::Cancelled,
            Err(StartError::Exited(exited)) => {
                if current {
                    this.chats.server = ServerState::Crashed {
                        exited,
                        loading: true,
                        model_id,
                        context,
                    };
                }
                // The banner for the stopped runtime says what happened.
                StartEnd::Failed(None)
            }
            Err(error) => StartEnd::Failed(Some(
                format!("{}.", format::sentence(&error.to_string())).into(),
            )),
        };
        if current && matches!(this.chats.server, ServerState::Starting { .. }) {
            this.chats.server = ServerState::Stopped;
        }
        cx.notify();
        end
    });
    let Ok(end) = end else {
        return StartEnd::Cancelled;
    };
    if let Some(exited) = exited_watch {
        let this = this.clone();
        cx.spawn(async move |cx| {
            if let Ok(exited) = exited.await {
                let _ = this.update(cx, |this, cx| this.server_exited(generation, exited, cx));
            }
        })
        .detach();
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_is_one_pool_unless_the_card_has_its_own() {
        const G: u64 = 1 << 30;
        let on = |device: Device, weights: u64| DeviceUsage {
            device,
            usage: domain::fit::Usage {
                weights,
                context: G,
                compute: 0,
            },
        };
        let gpu = |device: &str, shared: bool| Gpu {
            device: device.into(),
            name: "card".into(),
            shared,
            free: 8 * G,
        };
        let loaded = [
            on(Device::Host, 0),
            on(Device::Gpu("Vulkan0".into()), 7 * G),
        ];
        // An integrated card, described or not: one pool, never split or left out.
        for gpus in [vec![gpu("Vulkan0", true)], vec![]] {
            assert_eq!(
                memory_text(&loaded, &gpus).as_deref(),
                Some("9.0 GB of memory")
            );
        }
        assert_eq!(
            memory_text(&loaded, &[gpu("Vulkan0", false)]).as_deref(),
            Some("8.0 GB on the graphics card and 1.0 GB of memory")
        );
        let cuda = [on(Device::Gpu("CUDA0".into()), 7 * G)];
        assert_eq!(
            memory_text(&cuda, &[]).as_deref(),
            Some("8.0 GB on the graphics card")
        );
        assert_eq!(memory_text(&[], &[]), None);
    }

    fn message(role: Role, content: &str, status: Status) -> Message {
        Message {
            id: 1,
            chat_id: 1,
            seq: 0,
            role,
            content: content.into(),
            reasoning: Some("thinking that is never sent back".into()),
            status,
            tokens_per_second: None,
            created_at: 0,
            images: Vec::new(),
        }
    }

    #[test]
    fn images_go_with_their_message_when_they_were_read() {
        let file = |c: char| format!("{}.jpg", c.to_string().repeat(64));
        let image = |c: char| store::ImageFile {
            file: file(c),
            width: 10,
            height: 10,
        };
        let mut only_images = message(Role::User, "", Status::Done);
        only_images.images = vec![image('a'), image('b')];
        let read = HashMap::from([(file('a'), Arc::<[u8]>::from(&b"jpeg"[..]))]);
        let sent = history(None, &[only_images.clone()], &read);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].images.len(), 1);
        // A model that does not read images gets none, and an empty message stays out.
        let sent = history(None, &[only_images], &HashMap::new());
        assert_eq!(sent.len(), 1);
        assert!(sent[0].images.is_empty());
    }

    #[test]
    fn the_model_gets_the_conversation_without_empty_replies_or_thinking() {
        let sent = history(
            None,
            &[
                message(Role::User, "Hi", Status::Done),
                message(Role::Assistant, "", Status::Failed),
                message(Role::User, "Again", Status::Done),
                message(Role::Assistant, "Half a rep", Status::Cancelled),
                message(Role::Assistant, "", Status::Streaming),
            ],
            &HashMap::new(),
        );
        let text: Vec<&str> = sent.iter().map(|m| m.content.as_str()).collect();
        assert_eq!(text, ["Hi", "Again", "Half a rep"]);
    }

    #[test]
    fn thinking_is_asked_for_in_the_terms_each_template_reads() {
        assert_eq!(
            thinking_arg(Some(Thinking::Switch), Effort::Off),
            ThinkingArg::Enabled {
                on: false,
                budget: None
            }
        );
        assert_eq!(
            thinking_arg(Some(Thinking::Switch), Effort::Deep),
            ThinkingArg::Enabled {
                on: true,
                budget: None
            }
        );
        assert_eq!(
            thinking_arg(Some(Thinking::Switch), Effort::Low),
            ThinkingArg::Enabled {
                on: true,
                budget: Some(LOW_THINKING)
            }
        );
        assert_eq!(
            thinking_arg(Some(Thinking::Levels), Effort::Off),
            ThinkingArg::Effort("low")
        );
        assert_eq!(
            thinking_arg(Some(Thinking::Levels), Effort::Deep),
            ThinkingArg::Effort("high")
        );
        // Not read yet, or nothing to set: the template decides.
        assert_eq!(thinking_arg(None, Effort::Off), ThinkingArg::Default);
        assert_eq!(
            thinking_arg(Some(Thinking::None), Effort::Deep),
            ThinkingArg::Default
        );
    }

    #[test]
    fn instructions_come_first_as_a_system_message() {
        let sent = history(
            Some("Answer in one word."),
            &[message(Role::User, "Hi", Status::Done)],
            &HashMap::new(),
        );
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].role, runtime::Role::System);
        assert_eq!(sent[0].content, "Answer in one word.");
        assert_eq!(sent[1].role, runtime::Role::User);
    }

    #[test]
    fn a_title_is_the_first_line_cut_short() {
        assert_eq!(title_for("\n  Привет, мир  \nsecond"), "Привет, мир");
        let long = "x".repeat(100);
        assert_eq!(title_for(&long).chars().count(), TITLE_CHARS + 1);
        assert_eq!(title_for("   "), "New chat");
    }
}
