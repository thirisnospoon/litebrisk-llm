//! Chats: the list of chats, the conversation, and the runtime that answers it
//! (docs/adr/0002-inference-runtime.md).

mod find;
mod own;
mod prompts;
mod side;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use domain::fit::{ContextChoice, Device, DeviceUsage};
use futures::StreamExt;
use futures::channel::oneshot;
use futures::future::{Either, FutureExt, Shared};
use gpui::{
    AnyElement, AppContext, Context, Entity, ExternalPaths, FontWeight, InteractiveElement,
    IntoElement, ListAlignment, ListState, ParentElement, Pixels, RetainAllImageCache,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Task, Window, canvas, div,
    list, prelude::FluentBuilder, px, relative,
};
use net::{Cancel, LocalError, Progress};
use runtime::{
    ChatError, Delta, Diagnosis, Exited, Gpu, HelperTarget, Launch, LoadProgress, Sampling, Server,
    Stage, StartError, ThinkingArg,
};
use store::{
    Attachments, Chat, DocumentFile, Effort, Fork, Message, MessageUpdate, Model, NewDocument,
    Role, Status, Style, Thinking,
};

pub(crate) use self::find::{FindInChat, FindNext, FindPrevious, bindings};
use crate::format;
use crate::icons::icon;
use crate::markdown_view::{self, Heights, ReplyText, Strip};
use crate::model_settings::CONTEXTS;
use crate::models_page::FALLBACK_CONTEXT;
use crate::projects_page::combined_instructions;
use crate::runtime_page::RuntimeState;
use crate::scrollbar::{list_bar, scroll_area};
use crate::shell::{Popup, SettingsSection, Shell, secondary};
use crate::text::{count, decimal, tr};
use crate::text_area::{Down, Edited, PastedImage, Submitted, TextArea, Up};
use crate::theme::Theme;
use crate::widgets::{
    ButtonKind, Opens, button, floating, focus_ring, menu, menu_item, popover, progress_line,
    segment, segments, text_button, tooltip, unnamed_icon_button,
};

/// The runtime holds the model in memory; after this long without a message it stops and
/// gives the memory back.
const IDLE_STOP: Duration = Duration::from_secs(30 * 60);
/// The context offered when a model ran out of memory with a longer one.
const SHORT_CONTEXT: u32 = 4096;
/// While a reply streams, it is saved this often, so a crash loses at most this much.
const SAVE_EVERY: Duration = Duration::from_secs(2);
/// The reply on screen is redrawn at most this often while it streams: about 30 times a
/// second, within the 50 ms the budget allows from token to screen. Each redraw lays out the
/// reply again, so redrawing on every frame would cost twice the processor for no visible
/// gain.
const STREAM_REDRAW: Duration = Duration::from_millis(33);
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
    /// Stops the server after the idle time; a new one replaces the old.
    idle_timer: Option<Task<()>>,
    /// When the idle time last started.
    idle_since: Instant,
    picking_model: bool,
    answer_menu_open: bool,
    thinking_open: HashSet<i64>,
    problem: Option<SharedString>,
    confirm_delete: bool,
    renaming: Option<own::Renaming>,
    chat_menu_open: bool,
    side: side::Side,
    find: Option<find::Find>,
    /// Move focus to the message box at the next render, which has the window.
    pub(crate) focus_composer: bool,
    prompts: prompts::Prompts,
    /// The chat whose last message left no room for the user's earlier ones (ADR 0023).
    asks_left_out: Option<i64>,
    /// Offered beside the problem, when that is what helps.
    longer_context: Option<LongerContext>,
    /// The form of a saved prompt takes the keyboard at the next render.
    focus_prompt: bool,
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
    /// The width of the message list, set as it is laid out, before its rows.
    list_width: Rc<Cell<Pixels>>,
    heights: Rc<RefCell<Heights>>,
    /// The small pictures of the chat on screen.
    pub(crate) pictures: Entity<RetainAllImageCache>,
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
    reveal: Option<(i64, FoundBy)>,
    /// The message Search chats led to, marked until another chat is shown.
    found: Option<(i64, FoundBy)>,
    _composer: [Subscription; 5],
}

/// What led to a message from Search chats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FoundBy {
    Words,
    Star,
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
        Style::Precise => tr("Precise"),
        Style::Balanced => tr("Balanced"),
        Style::Creative => tr("Creative"),
    };
    let think = match (thinking, settings.effort) {
        (None | Some(Thinking::None), _) => None,
        (Some(Thinking::Switch), Effort::Off) => Some(tr("no thinking")),
        (Some(Thinking::Levels), Effort::Off) | (Some(_), Effort::Low) => Some(tr("low thinking")),
        (Some(_), Effort::Normal) => Some(tr("medium thinking")),
        (Some(_), Effort::Deep) => Some(tr("high thinking")),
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

/// Roughly how high a message with `text` is drawn in a conversation `width` wide.
fn about_height(text: &str, width: Pixels) -> f32 {
    const LINE: f32 = 22.;
    /// The gaps around a message and the buttons under it.
    const AROUND: f32 = 70.;
    const LETTER: f32 = 7.;
    let letters = (f32::from(width).clamp(240., 720.) / LETTER) as usize;
    let lines: usize = text
        .lines()
        .map(|line| line.len().div_ceil(letters).max(1))
        .sum();
    AROUND + LINE * lines as f32
}

/// A finished reply's Markdown, with a hash of the text it was parsed from.
struct Parsed {
    hash: u64,
    strips: Rc<[Strip]>,
}

fn text_hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// What a reply answers.
enum Ask {
    /// A new message.
    Send { text: String, attached: Attachments },
    /// The conversation again, without the reply at `from_seq`.
    Again { from_seq: i64 },
    /// The rest of this reply, which was cut off.
    Continue { message: Box<Message> },
    /// The message at `from_seq` rewritten: it and the messages after it are replaced.
    Edit {
        from_seq: i64,
        text: String,
        attached: Attachments,
    },
}

struct Reply {
    chat_id: Option<i64>,
    /// The local model; `None` for a remote one.
    model_id: Option<i64>,
    /// The server of the remote model it runs on.
    server_id: Option<i64>,
    /// Whether the model can pick up its own words, so Continue is offered if the context cuts
    /// the reply short.
    can_go_on: bool,
    /// The chat has older messages that can be left out to make room.
    has_older: bool,
    /// How long the reply was when it started: not empty when an earlier one goes on.
    began_len: usize,
    /// The message as far as it is written. The one on screen follows it, when its chat is the
    /// one shown.
    written: Option<Message>,
    cancel: Cancel,
    phase: Phase,
    last_save: Instant,
    /// How much text the loop check had seen.
    checked: usize,
    /// It was stopped because the model kept writing the same text.
    looped: bool,
}

impl Reply {
    /// Whether leaving out older messages makes room for the rest of it.
    fn makes_room(&self, finished: &runtime::Finished, context: Option<u32>) -> bool {
        let (Some(message), Some(tokens), Some(context)) =
            (&self.written, finished.written, context)
        else {
            return self.has_older;
        };
        let written_len = text_len(message).saturating_sub(self.began_len);
        self.has_older
            && runtime::room_to_go_on(context, tokens, written_len, message.content.len())
    }
}

/// The bytes of `message`, its thinking included.
fn text_len(message: &Message) -> usize {
    message.content.len() + message.reasoning.as_ref().map_or(0, String::len)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The message is being saved, or the loaded model is about to read it.
    Preparing,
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
        progress: LoadProgress,
    },
    Ready {
        model_id: i64,
        server: Server,
        /// The context it was started with, in tokens.
        context: u32,
        /// The temperature the model's author recommends, from the file.
        temperature: Option<f64>,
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

/// The way out for a message that does not fit: the model with a longer context.
#[derive(Debug, Clone, Copy)]
struct LongerContext {
    chat_id: i64,
    model_id: i64,
    context: u32,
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
        let composer =
            cx.new(|cx| TextArea::new("Ask anything, or / for saved prompts".into(), theme, cx));
        let submitted = cx.subscribe(&composer, |this, _, _: &Submitted, cx| this.send(cx));
        let pasted = cx.subscribe(&composer, |this, _, image: &PastedImage, cx| {
            this.paste_image(image.0.clone(), cx);
        });
        let typed = cx.subscribe(&composer, |this, _, _: &Edited, _| this.composer_edited());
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
            idle_timer: None,
            idle_since: Instant::now(),
            picking_model: false,
            answer_menu_open: false,
            thinking_open: HashSet::new(),
            problem: None,
            confirm_delete: false,
            renaming: None,
            chat_menu_open: false,
            side: side::Side::default(),
            find: None,
            focus_composer: false,
            prompts: prompts::Prompts::default(),
            asks_left_out: None,
            longer_context: None,
            focus_prompt: false,
            editing: None,
            instructions,
            instructions_open: false,
            instructions_new: None,
            show_log: false,
            parsed: RefCell::new(HashMap::new()),
            live: RefCell::new(None),
            list_width: Rc::new(Cell::new(px(COLUMN))),
            heights: Rc::default(),
            pictures: RetainAllImageCache::new(cx),
            context_used: None,
            slot: None,
            saved_readings: HashMap::new(),
            helper_dropped: None,
            saving: None,
            reveal: None,
            found: None,
            _composer: [submitted, pasted, typed, edited, saved],
        }
    }
}

impl Chats {
    /// For the fields that exist only while they are open.
    pub(crate) fn set_theme(&self, theme: Theme, cx: &mut Context<Shell>) {
        if let Some(renaming) = &self.renaming {
            renaming.field.update(cx, |f, cx| f.set_theme(theme, cx));
        }
        if let Some(find) = &self.find {
            find.set_theme(theme, cx);
        }
        self.prompts.set_theme(theme, cx);
    }
}

/// A chat's title: the first line of its first message, or else the document it is about.
fn title_for(text: &str, attached: &Attachments) -> String {
    let document = attached.documents.iter().find_map(|d| match d {
        NewDocument::Read { name, .. } => Some(name.as_str()),
        NewDocument::CopyOf(_) => None,
    });
    let line = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .or(document)
        .unwrap_or(tr("New chat"));
    let line = line.trim();
    let mut title: String = line.chars().take(TITLE_CHARS).collect();
    if title.len() < line.len() {
        title.push('\u{2026}');
    }
    title
}

/// What the model is sent: the chat's instructions, then the conversation so far, without
/// replies that produced nothing and without the model's thinking. A message's images and
/// documents go with it when they are in `files`.
fn history(
    instructions: Option<&str>,
    messages: &[Message],
    files: &Files,
) -> Vec<runtime::Message> {
    let instructions =
        instructions.map(|text| runtime::Message::text(runtime::Role::System, text.to_owned()));
    instructions
        .into_iter()
        .chain(messages.iter().filter(|m| sendable(m)).map(|m| {
            runtime::Message {
                role: runtime_role(m.role),
                content: with_documents(m, &files.documents),
                images: m
                    .images
                    .iter()
                    .filter_map(|i| files.images.get(&i.file).cloned())
                    .collect(),
            }
        }))
        .collect()
}

/// The message as the model reads it: its documents, each between two lines that name it, and
/// then its text.
fn with_documents(m: &Message, texts: &HashMap<i64, String>) -> String {
    let mut content = String::with_capacity(sent_len(m));
    for document in &m.documents {
        if let Some(text) = texts.get(&document.id) {
            let name = document_name(document);
            content.push_str(&format!(
                "--- Start of {name} ---\n{}\n--- End of {name} ---\n\n",
                text.trim_end()
            ));
        }
    }
    content.push_str(&m.content);
    content
}

/// The name on one line, whatever the file system allowed.
fn document_name(document: &DocumentFile) -> String {
    document
        .name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// About how many bytes `m` is when it is sent.
fn sent_len(m: &Message) -> usize {
    let documents: u64 = m.documents.iter().map(|d| d.size).sum();
    m.content.len() + documents as usize
}

/// A message with text, or a question that is only files.
fn sendable(m: &Message) -> bool {
    !m.content.trim().is_empty()
        || (m.role == Role::User && !(m.images.is_empty() && m.documents.is_empty()))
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
                            Some(tr!("The chat list could not be read: {error}.", error).into());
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
        self.open_at(id, message.map(|m| (m, FoundBy::Words)), window, cx);
    }

    /// Shows a starred reply in its chat, bringing back the version of the chat it is in if
    /// that one was set aside.
    pub(crate) fn open_starred(
        &mut self,
        id: i64,
        message: i64,
        set_aside: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = Some((message, FoundBy::Star));
        if !set_aside {
            self.open_at(id, found, window, cx);
            return;
        }
        self.show_chats(cx);
        self.open_chat(id, window, cx);
        let replying = self.chats.reply.as_ref();
        if replying.is_some_and(|r| r.chat_id == Some(id)) || self.chats.editing.is_some() {
            self.chats.problem = Some(
                tr(
                    "This reply is in another version of the chat, which cannot be shown while \
                     a reply is being written or a message is edited.",
                )
                .into(),
            );
            cx.notify();
            return;
        }
        let brought = self.db.bring_back(message);
        // A load of the chat from before the switch must not land after it.
        self.chats.shown += 1;
        cx.spawn(async move |this, cx| {
            let brought = brought.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = brought {
                    this.chats.problem =
                        Some(tr!("The other answer could not be shown: {error}.", error).into());
                }
                if this.chats.current == Some(id) {
                    this.chats.reveal = found;
                }
                this.versions_switched(id, cx);
            });
        })
        .detach();
    }

    fn open_at(
        &mut self,
        id: i64,
        message: Option<(i64, FoundBy)>,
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
        let Some((id, by)) = self.chats.reveal.take() else {
            return;
        };
        if let Some(ix) = self.chats.messages.iter().position(|m| m.id == id) {
            self.chats.view.scroll_to(gpui::ListOffset {
                item_ix: ix,
                offset_in_item: px(0.),
            });
            // New text must not pull the conversation away from it.
            self.chats.scrolled_up.set(true);
            self.chats.found = Some((id, by));
        }
    }

    /// Whether `message` is the one Search chats led to.
    pub(crate) fn shows_found(&self, message: Option<i64>) -> bool {
        message.is_some() && self.chats.found.map(|(id, _)| id) == message
    }

    /// Stars a reply of the chat shown, or takes the star off.
    fn toggle_star(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(message) = self.chats.messages.iter_mut().find(|m| m.id == id) else {
            return;
        };
        let starred = !message.starred;
        message.starred = starred;
        let saved = self.db.set_starred(id, starred);
        cx.spawn(async move |this, cx| {
            let saved = saved.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = saved {
                    if let Some(message) = this.chats.messages.iter_mut().find(|m| m.id == id) {
                        message.starred = !starred;
                    }
                    this.chats.problem =
                        Some(tr!("The star could not be saved: {error}.", error).into());
                }
                this.stars_changed(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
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
                        this.find_in_changed(cx);
                    }
                    Err(error) => {
                        this.chats.problem =
                            Some(tr!("The chat could not be read: {error}.", error).into());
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
                        Some(tr!("The other answer could not be shown: {error}.", error).into());
                }
                this.versions_switched(chat_id, cx);
            });
        })
        .detach();
    }

    /// Another version of chat `id` is the one to show now.
    fn versions_switched(&mut self, id: i64, cx: &mut Context<Self>) {
        // What the last reply took no longer describes the conversation.
        if self.chats.context_used.is_some_and(|(c, ..)| c == id) {
            self.chats.context_used = None;
        }
        // Where the model is sent from may have moved with the messages.
        self.load_chats(cx);
        if self.chats.current == Some(id) {
            self.load_chat(id, cx);
        }
        self.stars_changed(cx);
        cx.notify();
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
        self.chats.side.close_menu();
        self.chats.focus_composer = true;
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
            self.attached.clear();
        }
        self.chats.instructions_open = false;
        self.chats.find = None;
        self.chats.found = None;
        self.chats.renaming = None;
        // The old chat's pictures leave the memory with their cache.
        self.chats.pictures = RetainAllImageCache::new(cx);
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
                        this.chats.problem = Some(
                            tr!("The instructions could not be saved: {error}.", error).into(),
                        );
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
        self.attached
            .replace(message.images.clone(), &message.documents);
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
            self.attached.clear();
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

    /// Whether the rest of `message`, the last one, can be written. A local model goes on from
    /// its own words; a server of someone else's would start over. A model that always thinks
    /// first cannot pick up an answer in the middle.
    fn can_continue(&self, message: &Message) -> bool {
        matches!(
            message.status,
            Status::Cancelled | Status::Failed | Status::Interrupted
        ) && message.role == Role::Assistant
            && !message.content.trim().is_empty()
            && self.chat_remote().is_none()
            && self.chat_model().is_some_and(goes_on)
    }

    /// Writes the rest of the last reply.
    fn continue_reply(&mut self, cx: &mut Context<Self>) {
        if self.chats.reply.is_some() {
            return;
        }
        let Some(message) = self.chats.messages.last().filter(|m| self.can_continue(m)) else {
            return;
        };
        let message = Box::new(message.clone());
        self.start_reply(Ask::Continue { message }, cx);
    }

    /// Takes the messages of chat `chat_id` from `seq` on off the screen, after they were
    /// set aside.
    fn drop_messages_from(&mut self, chat_id: i64, seq: i64, cx: &mut Context<Self>) {
        self.stars_changed(cx);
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
        self.find_in_changed(cx);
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
        self.chats.focus_composer = true;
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
                                Some(tr!("The model choice was not saved: {error}.", error).into());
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
        self.chats.focus_composer = true;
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
                                Some(tr!("The model choice was not saved: {error}.", error).into());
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
        // It was set for the last model. A loaded one gets its own.
        self.chats.idle_timer = None;
        let cancel = Cancel::new();
        let (sender, done) = oneshot::channel();
        let done = done.shared();
        self.chats.server = ServerState::Starting {
            model_id,
            cancel: cancel.clone(),
            done: done.clone(),
            progress: launch.0.progress.clone(),
        };
        let generation = self.chats.server_generation;
        self.show_load_progress(launch.0.progress.clone(), generation, cx);
        cx.spawn(async move |this, cx| {
            let end = load(&this, cx, model_id, launch, &cancel, generation).await;
            let _ = sender.send(end);
        })
        .detach();
        cx.notify();
        done
    }

    /// Redraws as the load of `generation` goes on, until it ends.
    fn show_load_progress(&self, progress: LoadProgress, generation: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut shown = None;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let loading = this.update(cx, |this, cx| {
                    let percent = progress.percent();
                    if percent != shown {
                        shown = percent;
                        cx.notify();
                    }
                    this.chats.server_generation == generation
                        && matches!(this.chats.server, ServerState::Starting { .. })
                });
                if !matches!(loading, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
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
            progress: LoadProgress::default(),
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
        if self.close_prompt_list(cx) {
            return;
        }
        if self.chats.renaming.take().is_some() {
            self.chats.focus_composer = true;
            cx.notify();
        } else if self.chats.picking_model
            || self.chats.answer_menu_open
            || self.chats.chat_menu_open
            || self.chats.confirm_delete
        {
            self.chats.picking_model = false;
            self.chats.answer_menu_open = false;
            self.chats.chat_menu_open = false;
            self.chats.confirm_delete = false;
            self.chats.focus_composer = true;
            cx.notify();
        } else if self.chats.instructions_open {
            self.close_instructions(cx);
        } else if self.close_prompt_form(cx) || self.close_find(cx) {
        } else if self.chats.reply.is_some() {
            self.stop_reply();
        } else {
            self.cancel_edit(cx);
        }
    }

    fn stop_reply(&self) {
        if let Some(reply) = &self.chats.reply {
            reply.cancel.cancel();
        }
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        if self.take_chosen_prompt(cx) {
            return;
        }
        if self.chats.reply.is_some() {
            return;
        }
        let text = self.chats.composer.read(cx).text().trim().to_owned();
        if text.is_empty() && self.attached.is_empty() {
            return;
        }
        if self.attached.busy() {
            self.chats.problem = Some(tr("The attached files are still being read.").into());
            cx.notify();
            return;
        }
        if self.attached.has_images() && !self.chat_reads_images() {
            self.chats.problem = Some(self.no_images_reason());
            cx.notify();
            return;
        }
        let attached = self.attached.contents();
        let edited = self
            .chats
            .editing
            .and_then(|id| self.chats.messages.iter().find(|m| m.id == id));
        let ask = match edited {
            Some(message) => Ask::Edit {
                from_seq: message.seq,
                text,
                attached,
            },
            None => Ask::Send { text, attached },
        };
        self.start_reply(ask, cx);
    }

    fn start_reply(&mut self, ask: Ask, cx: &mut Context<Self>) {
        let (engine, model_id, server_id, can_go_on) = if let Some(remote_id) = self.chat_remote() {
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
            (engine, None, Some(server_id), false)
        } else {
            let Some(model) = self.chat_model().cloned() else {
                self.chats.problem = Some(tr("Choose a model for this chat first.").into());
                cx.notify();
                return;
            };
            let Some(launch) = self.launch_for(&model) else {
                return;
            };
            // The rest of an answer follows its beginning, with no thinking in between.
            let effort = match ask {
                Ask::Continue { .. } => Effort::Off,
                _ => self.settings.effort,
            };
            let engine = Engine::Local {
                model_id: model.id,
                style: self.settings.style,
                thinking: thinking_arg(model.new.thinking, effort),
                launch,
            };
            (engine, Some(model.id), None, goes_on(&model))
        };
        if matches!(ask, Ask::Send { .. } | Ask::Edit { .. }) {
            self.chats
                .composer
                .update(cx, |composer, cx| composer.set_text("", cx));
            self.attached.clear();
        }
        self.chats.editing = None;
        self.chats.problem = None;
        self.chats.longer_context = None;
        self.chats.confirm_delete = false;
        let cancel = Cancel::new();
        self.chats.reply = Some(Reply {
            chat_id: self.chats.current,
            model_id,
            server_id,
            can_go_on,
            has_older: false,
            began_len: 0,
            written: None,
            cancel: cancel.clone(),
            phase: Phase::Preparing,
            last_save: Instant::now(),
            checked: 0,
            looped: false,
        });
        // Taken now: another chat may be on screen by the time the task runs.
        let place = ReplyPlace {
            chat_id: self.chats.current,
            instructions: self.chats.instructions_new.clone(),
            project: self.chats.project_for_new,
        };
        let db = self.db.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = run_reply(&this, cx, &db, place, ask, engine, cancel).await;
            let _ = this.update(cx, |this, cx| this.finish_reply(outcome, cx));
        })
        .detach();
    }

    fn finish_reply(&mut self, outcome: Outcome, cx: &mut Context<Self>) {
        let Some(reply) = self.chats.reply.take() else {
            return;
        };
        *self.chats.live.borrow_mut() = None;
        let context_size = match &self.chats.server {
            ServerState::Ready { context, .. } => Some(*context),
            _ => None,
        };
        let context = context_size.map_or_else(|| "its".to_owned(), format::tokens);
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
                Some(SharedString::from(tr(
                    "The model kept writing the same text, so the reply was stopped. Regenerate \
                     it, or try a larger model.",
                ))),
            ),
            Outcome::Done(finished)
                if finished.cut_short
                    && reply.can_go_on
                    && reply
                        .written
                        .as_ref()
                        .is_some_and(|m| !m.content.trim().is_empty()) =>
            {
                let problem = if reply.makes_room(&finished, context_size) {
                    tr!(
                        "The reply stopped at the model's context limit of {context} tokens. \
                         Continue makes room by leaving out the oldest messages. A longer \
                         context is in Settings > Models.",
                        context
                    )
                } else {
                    tr!(
                        "The model's context of {context} tokens has no room for the rest of \
                         this reply. Choose a longer context in Settings > Models.",
                        context
                    )
                };
                (Status::Cancelled, None, Some(problem.into()))
            }
            Outcome::Done(finished) => (
                Status::Done,
                finished.tokens_per_second,
                finished.cut_short.then(|| {
                    if reply.model_id.is_some() {
                        return SharedString::from(tr!(
                            "The reply stopped at the model's context limit of {context} tokens. \
                             Start a new chat, or choose a longer context in Settings > Models.",
                            context
                        ));
                    }
                    SharedString::from(tr(
                        "The server stopped the reply at its length limit. Start a new chat, or \
                         ask for a shorter answer.",
                    ))
                }),
            ),
            Outcome::Cancelled => (Status::Cancelled, None, None),
            Outcome::Failed(message) => (Status::Failed, None, message),
        };
        self.chats.problem = problem.or(self.chats.problem.take());
        if let Some(written) = reply.written {
            let shown = self.chats.messages.iter().position(|m| m.id == written.id);
            if let Some(ix) = shown {
                let message = &mut self.chats.messages[ix];
                show_written(message, &written);
                message.status = status;
                message.tokens_per_second = tokens_per_second;
                self.chats.view.splice(ix..ix + 1, 1);
                self.keep_at_end();
                self.find_in_changed(cx);
            }
            let saved = self.db.update_message(
                written.id,
                MessageUpdate {
                    content: written.content,
                    reasoning: written.reasoning,
                    status,
                    tokens_per_second,
                    model_id: reply.model_id,
                },
            );
            // The chat was opened a moment ago and its messages are still being read, as they
            // were before this save: read them once more after it.
            if shown.is_none() && self.chats.current == Some(written.chat_id) {
                self.load_chat(written.chat_id, cx);
            }
            cx.spawn(async move |this, cx| {
                let result = saved.await;
                let _ = this.update(cx, |this, cx| match result {
                    Ok(_) => this.load_speeds(cx),
                    Err(error) => {
                        this.chats.problem =
                            Some(tr!("The reply could not be saved: {error}.", error).into());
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
        let timer = cx.background_executor().timer(IDLE_STOP);
        self.chats.idle_timer = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |this, cx| {
                if this.chats.reply.is_none() && this.api.leases == 0 && this.measuring().is_none()
                {
                    this.stop_server(cx);
                }
            });
        }));
    }

    /// Appends a piece of the reply to the message on screen, and saves it now and then.
    fn apply_deltas(&mut self, deltas: Vec<Delta>, cx: &mut Context<Self>) {
        let Some(reply) = &mut self.chats.reply else {
            return;
        };
        let Some(written) = reply.written.as_mut() else {
            return;
        };
        for delta in deltas {
            reply.phase = add_delta(written, delta, reply.phase);
        }
        let length = text_len(written);
        if length >= reply.checked + LOOP_CHECK_EVERY {
            reply.checked = length;
            let tail = match reply.phase {
                Phase::Thinking => written.reasoning.as_deref().unwrap_or_default(),
                _ => &written.content,
            };
            if !reply.looped && runtime::repeating(tail) {
                reply.looped = true;
                reply.cancel.cancel();
            }
        }
        if let Some(ix) = self.chats.messages.iter().rposition(|m| m.id == written.id) {
            show_written(&mut self.chats.messages[ix], written);
            self.chats.view.splice(ix..ix + 1, 1);
            keep_at_end(&self.chats.view, &self.chats.scrolled_up);
        }
        if reply.last_save.elapsed() >= SAVE_EVERY {
            reply.last_save = Instant::now();
            let saved = self.db.update_message(
                written.id,
                MessageUpdate {
                    content: written.content.clone(),
                    reasoning: written.reasoning.clone(),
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
        self.find_in_changed(cx);
        cx.notify();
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
        self.leave_chat(cx);
        self.show_chats(cx);
    }

    /// What had the keyboard is gone from the window, such as a menu after a choice: it goes to
    /// the message box, or to the window where there is none, so that shortcuts still work.
    pub(crate) fn focus_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(self.window_focus());
        self.chats.focus_composer = true;
        cx.notify();
    }

    /// Focuses the message box if something asked for it since the last render. Returns
    /// whether the message box is focused but not shown, which leaves the keyboard nowhere.
    pub(crate) fn focus_composer_if_asked(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.focus_prompt_if_asked(window, cx);
        let shown = self.showing_chats() && !self.showing_picks() && !self.reads_only();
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

    /// The models to download take the place of a new chat; a saved one can still be read.
    pub(super) fn showing_picks(&self) -> bool {
        self.chats.current.is_none() && self.without_models()
    }

    /// The chat has no message box, as no model could answer.
    fn reads_only(&self) -> bool {
        self.without_models() && self.chat_remote_label().is_none()
    }

    /// Nothing can answer: no model file that is still in place, and no server's model.
    fn without_models(&self) -> bool {
        self.usable_models().next().is_none()
            && self.remotes.models.is_empty()
            && (self.models_loaded() || self.downloading())
    }

    pub(crate) fn chats_page(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(project) = self.open_project_id() {
            return self.project_page(project, cx);
        }
        let t = self.theme;
        let no_models = self.showing_picks();
        let body: AnyElement = if no_models {
            scroll_area("picks", &t, |d| {
                d.flex()
                    .flex_col()
                    .items_center()
                    .px(px(24.))
                    .py(px(32.))
                    .child(self.picks_view(cx))
            })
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
                    this.drop_files(paths, cx);
                }))
                .children(self.find_bar(cx))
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

    fn chat_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let chats = &self.chats;
        let title: SharedString = chats
            .current
            .and_then(|id| chats.list.iter().find(|c| c.id == id))
            .map_or(tr("New chat").into(), |c| c.title.clone().into());
        let has_instructions = self.shown_instructions().is_some();
        let instructions_item = menu_item(
            "chat-instructions",
            Some("scroll-text"),
            if has_instructions {
                tr("Edit instructions")
            } else {
                tr("Add instructions")
            },
            &t,
            cx.listener(|this, _, window, cx| this.open_instructions(window, cx)),
        )
        .into_any_element();
        let items = match chats.current {
            Some(id) => self.chat_items(
                &[id],
                vec![
                    instructions_item,
                    menu_item(
                        "chat-find",
                        Some("search"),
                        tr("Find in this chat"),
                        &t,
                        cx.listener(|this, _, window, cx| this.find_in_chat(window, cx)),
                    )
                    .child(secondary(&t, "Ctrl+F").ml_auto())
                    .into_any_element(),
                ],
                |this, _, _, cx| {
                    this.chats.chat_menu_open = false;
                    this.chats.confirm_delete = true;
                    cx.notify();
                },
                cx,
            ),
            None => vec![instructions_item],
        };
        let badge = has_instructions.then(|| {
            text_button(
                "instructions-badge",
                Some("scroll-text"),
                tr("Instructions"),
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
                .child({
                    let open = chats.chat_menu_open;
                    unnamed_icon_button(
                        "chat-menu",
                        "ellipsis",
                        &t,
                        cx.listener(|this, e, window, cx| {
                            if !this.closed_by(Popup::Chat, e) {
                                this.chats.chat_menu_open = !this.chats.chat_menu_open;
                                window.focus(&this.menu_focus);
                                cx.notify();
                            }
                        }),
                    )
                    .when(!open, |b| b.tooltip(tooltip(tr("Chat options"), t)))
                })
                .when(chats.chat_menu_open, |d| {
                    d.child(popover(
                        Opens::DownLeftward,
                        &self.menu_focus,
                        menu(&t, 232., items),
                        cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                            this.close_popups(e, window, cx)
                        }),
                    ))
                })
                .into_any_element(),
            (None, true) => div().into_any_element(),
            (Some(id), true) => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(secondary(&t, tr("Delete this chat and its messages?")))
                .child(button(
                    "delete-confirm",
                    tr("Delete"),
                    ButtonKind::Danger,
                    &t,
                    cx.listener(move |this, _, _, cx| this.delete_chats(vec![id], cx)),
                ))
                .child(button(
                    "delete-cancel",
                    tr("Keep"),
                    ButtonKind::Secondary,
                    &t,
                    cx.listener(|this, _, _, cx| {
                        this.chats.confirm_delete = false;
                        cx.notify();
                    }),
                ))
                .into_any_element(),
        };
        let bar = div()
            // Taller while a long name is being written.
            .min_h(px(44.))
            .py(px(3.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .pl(px(20.))
            .pr(px(8.))
            .border_b_1()
            .border_color(t.divider);
        if let Some(renaming) = &chats.renaming {
            return bar
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(t.focus_ring)
                        .bg(t.bg)
                        .child(renaming.field.clone()),
                )
                .child(button(
                    "chat-rename-save",
                    tr("Save"),
                    ButtonKind::Primary,
                    &t,
                    cx.listener(|this, _, _, cx| this.save_title(cx)),
                ))
                .child(button(
                    "chat-rename-cancel",
                    tr("Cancel"),
                    ButtonKind::Secondary,
                    &t,
                    cx.listener(|this, _, _, cx| {
                        this.chats.renaming = None;
                        this.chats.focus_composer = true;
                        cx.notify();
                    }),
                ));
        }
        bar.child(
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
                                    d.child(
                                        div().text_color(t.text_muted).child(tr("Reads images")),
                                    )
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
                    .child(tr!(
                        "{name} \u{b7} sent to {host}",
                        name = server.name,
                        host = crate::remote_page::host_of(server)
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
                tr("Get more models"),
                &t,
                cx.listener(|this, _, _, cx| {
                    this.chats.picking_model = false;
                    this.show_discover(cx);
                }),
            )
            .into_any_element(),
        );
        popover(
            Opens::Up,
            &self.menu_focus,
            menu(&t, 300., items),
            cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                this.close_popups(e, window, cx)
            }),
        )
    }

    /// How the next reply is asked for: the style, and thinking in the terms the model's
    /// template reads.
    fn set_answer(&mut self, effort: Option<Effort>, style: Option<Style>, cx: &mut Context<Self>) {
        if let Some(effort) = effort {
            self.settings.effort = effort;
        }
        if let Some(style) = style {
            self.settings.style = style;
        }
        self.chats.answer_menu_open = false;
        self.chats.focus_composer = true;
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
                        tr("Off"),
                        effort == Effort::Off,
                        (Some(Effort::Off), None),
                        cx,
                    ));
                }
                panel = panel.child(section(
                    tr("Thinking"),
                    choices
                        .child(pick(
                            "think-low",
                            tr("Low"),
                            low,
                            (Some(Effort::Low), None),
                            cx,
                        ))
                        .child(pick(
                            "think-medium",
                            tr("Medium"),
                            effort == Effort::Normal,
                            (Some(Effort::Normal), None),
                            cx,
                        ))
                        .child(pick(
                            "think-high",
                            tr("High"),
                            effort == Effort::Deep,
                            (Some(Effort::Deep), None),
                            cx,
                        )),
                    match effort {
                        Effort::Off if can_stop => tr("Answers at once."),
                        Effort::Off | Effort::Low => tr("A short look first: fast."),
                        Effort::Normal => tr("For most questions."),
                        Effort::Deep => tr("For hard problems: can think for minutes."),
                    },
                ));
            }
            Some(Thinking::None) | None => {}
        }
        panel = panel.child(section(
            tr("Style"),
            segments(&t)
                .child(pick(
                    "style-precise",
                    tr("Precise"),
                    style == Style::Precise,
                    (None, Some(Style::Precise)),
                    cx,
                ))
                .child(pick(
                    "style-balanced",
                    tr("Balanced"),
                    style == Style::Balanced,
                    (None, Some(Style::Balanced)),
                    cx,
                ))
                .child(pick(
                    "style-creative",
                    tr("Creative"),
                    style == Style::Creative,
                    (None, Some(Style::Creative)),
                    cx,
                )),
            match style {
                Style::Precise => tr("Facts and code: keeps to the likeliest answer."),
                Style::Balanced => tr("For most chats."),
                Style::Creative => tr("Ideas and stories: more varied."),
            },
        ));
        popover(
            Opens::Up,
            &self.menu_focus,
            floating(
                div()
                    .w(px(340.))
                    .bg(t.panel)
                    .border_1()
                    .border_color(t.divider)
                    .child(panel),
                &t,
            ),
            cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                this.close_popups(e, window, cx)
            }),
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
    fn close_popups(
        &mut self,
        press: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        self.dismissed_by = Some((open, press.position));
        // What was pressed takes the keyboard after this, if it wants it.
        window.focus(chats.composer.read(cx).focus_handle());
        cx.notify();
    }

    fn chat_banners(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = self.theme;
        let mut banners = Vec::new();
        if let Some(problem) = &self.chats.problem {
            banners.push(
                banner(&t, t.warning, t.warning_bg, problem.clone())
                    .children(self.settings_link("problem-settings", problem, cx))
                    .children(self.longer_context_button(cx))
                    .child(text_button(
                        "problem-dismiss",
                        Some("x"),
                        tr("Dismiss"),
                        &t,
                        cx.listener(|this, _, _, cx| {
                            this.chats.problem = None;
                            this.chats.longer_context = None;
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
                                tr("Details"),
                                &t,
                                cx.listener(|this, _, _, cx| {
                                    this.chats.show_log = !this.chats.show_log;
                                    cx.notify();
                                }),
                            ))
                            .child(text_button(
                                "crash-report",
                                None,
                                tr("Report"),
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
                        // As in the message box: the height is measured without a limit.
                        .w(px(COLUMN))
                        .min_w_0()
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
                                .child(tr("Instructions for this chat")),
                        )
                        .child(secondary(
                            &t,
                            tr(
                                "The model reads these before every message: a role, a language, \
                                 how long to answer. They take part of the context. Leave empty \
                                 for none.",
                            ),
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_col()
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
                                    tr("Save"),
                                    ButtonKind::Primary,
                                    &t,
                                    cx.listener(|this, _, _, cx| this.save_instructions(cx)),
                                ))
                                .child(button(
                                    "instructions-cancel",
                                    tr("Cancel"),
                                    ButtonKind::Secondary,
                                    &t,
                                    cx.listener(|this, _, _, cx| this.close_instructions(cx)),
                                ))
                                .child(div().flex_1().min_w_0().child(secondary(
                                    &t,
                                    tr("Enter saves, Shift+Enter adds a line. Applies from the \
                                        next message."),
                                ))),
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
                        tr("What can I help with?").into(),
                        tr!(
                            "{model} runs on {server}. What you type here is sent to {host}.",
                            model,
                            server,
                            host
                        )
                        .into(),
                    )
                }
                Some(m) => (
                    tr("What can I help with?").into(),
                    tr!(
                        "{model} runs on this computer. Nothing you type here leaves it.",
                        model = m.display_name()
                    )
                    .into(),
                ),
                None => (
                    tr("Which model should answer?").into(),
                    tr("The larger ones answer better, the smaller ones faster.").into(),
                ),
            };
            let choose =
                (self.chat_model().is_none() && self.chat_remote_label().is_none()).then(|| {
                    div().pt(px(8.)).child(button(
                        "choose-model",
                        tr("Choose a model"),
                        ButtonKind::Primary,
                        &t,
                        cx.listener(|this, _, window, cx| {
                            this.chats.picking_model = true;
                            window.focus(&this.menu_focus);
                            cx.notify();
                        }),
                    ))
                });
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
                .child(div().text_center().text_color(t.text_muted).child(line))
                .children(choose)
                .into_any_element();
        }
        let width = self.chats.list_width.clone();
        let heights = self.chats.messages.iter();
        let heights = heights.map(|m| about_height(&m.content, width.get()));
        let heights: Rc<[f32]> = heights.collect();
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .flex()
            .flex_col()
            .child(
                canvas(
                    move |bounds, _, _| width.set(bounds.size.width),
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(
                list(
                    self.chats.view.clone(),
                    cx.processor(|this: &mut Shell, ix: usize, _, cx| this.message_view(ix, cx)),
                )
                .flex_1(),
            )
            .children(self.find_follow())
            .child(list_bar(
                &self.chats.view,
                &self.chats.scrolled_up,
                heights,
                &self.theme,
            ))
            .when(self.chats.scrolled_up.get(), |d| {
                d.child(self.to_end_button(cx))
            })
            .into_any_element()
    }

    /// Floats over a conversation scrolled away from its end.
    fn to_end_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme;
        div()
            .absolute()
            .bottom(px(8.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                round_button("to-end", "arrow-down", tr("To the end"), t.text, t.bg, &t)
                    .occlude()
                    .shadow_md()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.chats.scrolled_up.set(false);
                        this.keep_at_end();
                        cx.notify();
                    })),
            )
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
            .filter(|r| r.written.as_ref().is_some_and(|m| m.id == id))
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
                Some(Phase::Thinking) => count!(
                    words,
                    "Thinking\u{2026} 1 word",
                    "Thinking\u{2026} {n} words"
                ),
                _ => count!(words, "Thought for 1 word", "Thought for {n} words"),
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
            body = if user {
                let marks = self.chats.find.as_ref().and_then(|f| f.marks(id));
                body.child(markdown_view::plain(&message.content, marks.as_ref(), &t))
            } else {
                body.child(self.reply_markdown(id, &message.content, live.is_some()))
            };
        }
        if matches!(live, Some(Phase::Loading)) {
            let percent = match &self.chats.server {
                ServerState::Starting { progress, .. } => progress.percent(),
                _ => None,
            };
            body = match percent {
                Some(percent) => body
                    .child(secondary(
                        &t,
                        tr!("Loading the model\u{2026} {percent}%", percent),
                    ))
                    .child(progress_line(&t, percent)),
                None => body.child(secondary(&t, tr("Loading the model\u{2026}"))),
            };
        } else if let Some(Phase::Reading(percent)) = live {
            body = body
                .child(secondary(
                    &t,
                    tr!("Reading the conversation\u{2026} {percent}%", percent),
                ))
                .child(progress_line(&t, percent));
        } else if matches!(live, Some(Phase::Waiting)) {
            body = body.child(secondary(&t, tr("Waiting for the server\u{2026}")));
        } else if matches!(live, Some(Phase::Preparing)) {
            body = body.child(secondary(&t, tr("Reading your message\u{2026}")));
        }
        let note: Option<(SharedString, gpui::Hsla)> = match (message.role, message.status, live) {
            (Role::Assistant, _, Some(_)) => None,
            (Role::Assistant, Status::Done, None) => message
                .tokens_per_second
                .map(|tps| (format::pace(tps).into(), t.text_muted)),
            (_, Status::Cancelled, _) => Some((tr("Stopped").into(), t.warning)),
            (_, Status::Failed, _) => Some((tr("Failed").into(), t.error)),
            (_, Status::Interrupted, _) => Some((
                tr("Cut off: the app closed before the reply finished").into(),
                t.warning,
            )),
            _ => None,
        };
        let copy = (!user && live.is_none() && !message.content.is_empty()).then(|| {
            let text = message.content.clone();
            text_button(
                ("copy", id as u64),
                Some("copy"),
                tr("Copy"),
                &t,
                move |_, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()))
                },
            )
            .ml(px(-6.))
        });
        let star = copy.is_some().then(|| {
            let (name, color, tip) = if message.starred {
                ("star-solid", t.warning, tr("Remove the star"))
            } else {
                ("star", t.text_muted, tr("Star this reply"))
            };
            text_button(
                ("star", id as u64),
                None,
                icon(name, 14., color),
                &t,
                cx.listener(move |this, _, _, cx| this.toggle_star(id, cx)),
            )
            .tooltip(tooltip(tip, t))
        });
        let idle = self.chats.reply.is_none();
        let last = ix + 1 == self.chats.messages.len();
        let again = (!user && last && idle).then(|| {
            text_button(
                ("again", id as u64),
                Some("rotate-ccw"),
                tr("Regenerate"),
                &t,
                cx.listener(|this, _, _, cx| this.regenerate(cx)),
            )
        });
        let rest = (last && idle && self.can_continue(message)).then(|| {
            text_button(
                ("continue", id as u64),
                Some("chevron-right"),
                tr("Continue"),
                &t,
                cx.listener(|this, _, _, cx| this.continue_reply(cx)),
            )
        });
        let editing = self.chats.editing == Some(id);
        let edit = (user && idle && !editing).then(|| {
            text_button(
                ("edit", id as u64),
                Some("pencil"),
                tr("Edit"),
                &t,
                cx.listener(move |this, _, window, cx| this.edit_message(id, window, cx)),
            )
            .mr(px(-6.))
        });
        let ways = self.fork_control(message.seq, idle && !editing, cx);
        let footer = (note.is_some()
            || copy.is_some()
            || again.is_some()
            || rest.is_some()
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
                .children(star)
                .children(rest)
                .children(again)
                .children(note.map(|(text, color)| {
                    let speed = message.tokens_per_second.filter(|_| live.is_none());
                    div()
                        .id(("note", id as u64))
                        .text_size(px(12.))
                        .text_color(color)
                        .child(text)
                        .when_some(speed, |d, tps| {
                            d.tooltip(tooltip(
                                tr!(
                                    "Written at {tps} tokens (word parts) a second",
                                    tps = decimal(tps, 1)
                                ),
                                t,
                            ))
                        })
                }))
                .children(after)
                .children(edit)
        });
        // A width the layout knows before it measures the text: "full, at most 720" is
        // resolved after a first pass that measures the text at the wider width.
        let column = div().w(px(COLUMN)).max_w_full().flex().flex_col();
        let column = if user {
            let images = self.message_images(id, &message.images);
            let documents = self.message_documents(&message.documents);
            let only_text = images.is_none() && documents.is_none();
            let bubble = (!message.content.is_empty() || only_text).then(|| {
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
                .children(documents)
                .children(bubble)
        } else {
            column.gap(px(6.)).child(body)
        };
        // A column, not a row: in a row the text's height is measured at its one-line width
        // before the column's width limit applies, so long replies came out too short for
        // the list and their end hid under the message box.
        let found = self.chats.found.filter(|(found, _)| *found == id);
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .px(px(SIDE))
            .py(px(10.))
            .when(found.is_some(), |d| d.bg(t.hover))
            .children(self.context_start(ix))
            .when_some(found, |d, (_, by)| {
                let (name, text) = match by {
                    FoundBy::Words => ("search", tr("Found by search")),
                    FoundBy::Star => ("star", tr("Starred reply")),
                };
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
                        .child(icon(name, 12., t.text_muted))
                        .child(text),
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
                    tr("Previous version"),
                    before,
                ))
                .child(format!("{} / {}", shown + 1, fork.ways.len()))
                .child(step(
                    "fork-next",
                    "chevron-right",
                    tr("Next version"),
                    after,
                )),
        )
    }

    /// Above the first message the model is still sent, once older ones no longer fit.
    fn context_start(&self, ix: usize) -> Option<AnyElement> {
        let t = self.theme;
        let chat = self
            .chats
            .list
            .iter()
            .find(|c| Some(c.id) == self.chats.current)?;
        let from = chat.context_from?;
        let message = self.chats.messages.get(ix)?;
        let first = self.chats.messages.first()?;
        if message.seq != from || first.seq >= from {
            return None;
        }
        let documents = self.chats.messages[..ix]
            .iter()
            .any(|m| !m.documents.is_empty());
        let rule = || div().flex_1().min_w(px(24.)).h(px(1.)).bg(t.divider);
        Some(
            div()
                .w(px(COLUMN))
                .max_w_full()
                .flex()
                .items_center()
                .gap(px(12.))
                .pb(px(16.))
                .child(rule())
                .child(div().min_w_0().text_center().child(secondary(
                    &t,
                    if self.chats.asks_left_out == self.chats.current {
                        tr("The model no longer sees the messages above: they do not fit its context.")
                    } else if documents {
                        tr(
                            "Above this line the model sees only your messages, shortened and without \
                             documents.",
                        )
                    } else {
                        tr(
                            "The chat no longer fits the model's context. Above this line it \
                             sees only your messages, shortened.",
                        )
                    },
                )))
                .child(rule())
                .into_any_element(),
        )
    }

    /// A reply drawn as Markdown: a finished one parsed once, the one being written parsed
    /// as it grows, only its unfinished tail each time.
    fn reply_markdown(&self, id: i64, text: &str, live: bool) -> ReplyText {
        ReplyText {
            id: id as u64,
            strips: self.reply_strips(id, text, live),
            width: (self.chats.list_width.get() - px(2. * SIDE)).clamp(px(0.), px(COLUMN)),
            heights: self.chats.heights.clone(),
            theme: self.theme,
            marks: self.chats.find.as_ref().and_then(|f| f.marks(id)),
        }
    }

    fn reply_strips(&self, id: i64, text: &str, live: bool) -> Rc<[Strip]> {
        if live {
            let mut slot = self.chats.live.borrow_mut();
            let stream = match &mut *slot {
                Some((live_id, stream)) if *live_id == id => stream,
                slot => &mut slot.insert((id, markdown::Stream::default())).1,
            };
            stream.update(text);
            return markdown_view::strips(stream.blocks());
        }
        // Ids come back after deletes (SQLite reuses the highest one), so the text decides
        // whether the parse still applies.
        let hash = text_hash(text);
        let mut parsed = self.chats.parsed.borrow_mut();
        if let Some(kept) = parsed.get(&id).filter(|p| p.hash == hash) {
            return kept.strips.clone();
        }
        if parsed.len() >= PARSED_CAP {
            parsed.clear();
        }
        let strips = markdown_view::reply_strips(text);
        parsed.insert(
            id,
            Parsed {
                hash,
                strips: strips.clone(),
            },
        );
        strips
    }

    fn composer_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let remote = self.chat_remote_label();
        if self.reads_only() {
            let get = button(
                "get-model",
                tr("Choose a model"),
                ButtonKind::Primary,
                &t,
                cx.listener(|this, _, window, cx| this.new_chat(window, cx)),
            );
            return centered_note(
                &t,
                tr("There are no models on this computer. Download one to go on with this chat."),
                Some(get.into_any_element()),
            );
        }
        if let Some(note) = self.runtime_note(cx) {
            return note;
        }
        let busy = self.chats.reply.is_some();
        let empty =
            self.chats.composer.read(cx).text().trim().is_empty() && self.attached.is_empty();
        let ready = !busy
            && !empty
            && !self.attached.busy()
            && (self.chat_model().is_some() || remote.is_some());
        let action = if busy {
            round_button("stop", "stop-solid", tr("Stop (Esc)"), t.text, t.bg, &t)
                .on_click(cx.listener(|this, _, _, _| this.stop_reply()))
        } else {
            let (fg, bg) = if ready {
                (t.on_fill, t.fill)
            } else {
                (t.text_muted, t.press)
            };
            round_button("send", "arrow-up", tr("Send (Enter)"), fg, bg, &t)
                .on_click(cx.listener(|this, _, _, cx| this.send(cx)))
        };
        let model_name: SharedString = match (&remote, self.chat_model()) {
            (Some((model, _, host)), _) => tr!("{model} on {host}", model, host).into(),
            (None, Some(m)) => m.display_name().to_owned().into(),
            (None, None) => tr("Choose a model").into(),
        };
        let hint = match &remote {
            _ if busy => Some(tr("Stop the reply or wait for it to change the model").to_owned()),
            Some((_, server, host)) => Some(tr!(
                "Runs on {server}. Messages in this chat are sent to {host}.",
                server,
                host
            )),
            None => self.chat_model().map(model_hint),
        };
        // In a narrow window the model's name is cut, so that the send button stays inside.
        let picker = div()
            .relative()
            .min_w_0()
            .child(
                text_button(
                    "pick-model",
                    Some(if remote.is_some() {
                        "external-link"
                    } else {
                        "box"
                    }),
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(model_name),
                        )
                        .child(icon("chevron-down", 12., t.text_muted)),
                    &t,
                    cx.listener(|this, e, window, cx| {
                        if this.chats.reply.is_none() && !this.closed_by(Popup::Model, e) {
                            window.focus(&this.menu_focus);
                            this.chats.picking_model = !this.chats.picking_model;
                            this.chats.answer_menu_open = false;
                            cx.notify();
                        }
                    }),
                )
                .flex_shrink()
                .min_w_0()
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
            .flex_none()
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
                    cx.listener(|this, e, window, cx| {
                        if !this.closed_by(Popup::Answer, e) {
                            window.focus(&this.menu_focus);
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
            .flex()
            .justify_center()
            .px(px(24.))
            .pb(px(16.))
            .pt(px(4.))
            .child(
                // A width that may shrink, not all of it up to a limit: the height is measured
                // without the limit, and the box would be a line or more too low.
                div()
                    .w(px(COLUMN))
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(self.prompt_form(cx))
                    .child(
                        div()
                            .relative()
                            .children(self.prompt_list(cx))
                            .w_full()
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
                                .child(div().flex_1().min_w_0().child(tr(
                                    "Editing your message. Sending replaces it and everything \
                                     after it.",
                                )))
                                .child(text_button(
                                    "edit-cancel",
                                    None,
                                    tr("Cancel"),
                                    &t,
                                    cx.listener(|this, _, _, cx| this.cancel_edit(cx)),
                                )),
                        )
                            })
                            .children(self.attached_strip(cx))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .px(px(4.))
                                    .line_height(px(22.))
                                    .capture_action(cx.listener(|this, _: &Up, _, cx| {
                                        if this.move_prompt_choice(false, cx) {
                                            cx.stop_propagation();
                                        }
                                    }))
                                    .capture_action(cx.listener(|this, _: &Down, _, cx| {
                                        if this.move_prompt_choice(true, cx) {
                                            cx.stop_propagation();
                                        }
                                    }))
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
                    ),
            )
            .into_any_element()
    }

    /// How full the model's context was when the chat on screen was last sent, once that is
    /// something to think about.
    fn context_meter(&self) -> Option<AnyElement> {
        let t = self.theme;
        let (chat_id, used, context) = self.chats.context_used?;
        if self.chats.current != Some(chat_id) {
            return None;
        }
        let share = f64::from(used) / f64::from(context.max(1));
        if share < 0.5 {
            return None;
        }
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
                .child(tr!(
                    "Chat memory {percent}% full",
                    percent = (share * 100.).min(100.).round()
                ))
                .tooltip(tooltip(
                    tr!(
                        "{used} of {total} tokens. When it is full, the model no longer sees the \
                         oldest messages.",
                        used = format::thousands(used),
                        total = format::tokens(context)
                    ),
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
                tr!(
                    "Downloading llama.cpp, which runs models: {done} of {total}",
                    done = format::bytes(*done),
                    total = format::bytes(*total)
                ),
                Some(
                    button(
                        "runtime-cancel",
                        tr("Cancel"),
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
                centered_note(&t, tr("Unpacking llama.cpp\u{2026}"), None)
            }
            RuntimeState::Missing { .. } if self.settings.work_offline => centered_note(
                &t,
                tr(
                    "Chats need llama.cpp, the program that runs models. Work offline is on, so \
                     it cannot be downloaded.",
                ),
                Some(
                    button(
                        "runtime-network",
                        tr("Network settings"),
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
                    Some(error) => tr!("{error} Try again, or check the network.", error),
                    None => tr!(
                        "Chats need llama.cpp, the program that runs models: {size} from GitHub, \
                         downloaded once.",
                        size = format::bytes(package.size())
                    ),
                };
                let label = if *downloaded > 0 {
                    tr("Resume download")
                } else {
                    tr("Download")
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
        let name = self.listed_model(model_id).map_or_else(
            || tr("The model").to_owned(),
            |m| m.display_name().to_owned(),
        );
        let cuda = self.runtime_package().backend == runtime::Backend::Cuda;
        match runtime::diagnose(exited) {
            Diagnosis::OutOfMemory if context > SHORT_CONTEXT => (
                tr!(
                    "{name} ran out of memory with a {context} context. A shorter context needs \
                     less; closing other programs frees more.",
                    name,
                    context = format::tokens(context)
                ),
                Some((tr("Use a 4K context"), Fix::ShorterContext)),
            ),
            Diagnosis::OutOfMemory => (
                tr!(
                    "{name} does not fit in the memory that is free now. Close other programs, \
                     or pick a smaller file of this model in Discover.",
                    name
                ),
                None,
            ),
            Diagnosis::DamagedFile => (
                tr!(
                    "{name}'s file is damaged or incomplete, so llama.cpp cannot read it. Delete \
                     it and download it again, or import a whole copy.",
                    name
                ),
                Some((tr("Open My models"), Fix::OpenModels)),
            ),
            Diagnosis::UnknownArchitecture(arch) => (
                tr!(
                    "This version of llama.cpp cannot run {kind} models yet. A later version of \
                     Litebrisk LLM may.",
                    kind = arch.as_deref().unwrap_or(tr("this kind of"))
                ),
                None,
            ),
            Diagnosis::MissingLibrary if cuda => (
                tr!(
                    "CUDA could not start. It needs NVIDIA driver {driver} or newer and a \
                     GeForce 16, RTX 20 or newer card. Update the driver from nvidia.com, or \
                     turn CUDA off.",
                    driver = runtime::CUDA_MIN_DRIVER
                ),
                Some((tr("Turn CUDA off"), Fix::TurnCudaOff)),
            ),
            Diagnosis::MissingLibrary => (
                tr(
                    "A file llama.cpp needs could not be loaded. Installing llama.cpp again \
                     usually fixes this.",
                )
                .to_owned(),
                Some((tr("Install llama.cpp again"), Fix::ReinstallRuntime)),
            ),
            Diagnosis::PortTaken => (
                tr("Another program took the port llama.cpp was given. Send your message again.")
                    .to_owned(),
                None,
            ),
            Diagnosis::Unknown => {
                let code = exited
                    .code
                    .map_or_else(|| tr("unknown").to_owned(), |c| c.to_string());
                let text = if loading {
                    tr!(
                        "{name} could not be loaded (exit code {code}). The file may be damaged, \
                         or the model may need more memory than is free.",
                        name,
                        code
                    )
                } else {
                    tr!(
                        "llama.cpp stopped unexpectedly (exit code {code}). Your next message \
                         starts it again.",
                        code
                    )
                };
                (text, None)
            }
        }
    }

    fn longer_context_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let offer = self
            .chats
            .longer_context
            .filter(|offer| Some(offer.chat_id) == self.chats.current)?;
        Some(
            button(
                "longer-context",
                tr!(
                    "Use a {context} context",
                    context = format::tokens(offer.context)
                ),
                ButtonKind::Secondary,
                &self.theme,
                cx.listener(move |this, _, _, cx| this.use_longer_context(offer, cx)),
            )
            .into_any_element(),
        )
    }

    /// Gives the model the longer context from now on, and answers the message that needs it.
    fn use_longer_context(&mut self, offer: LongerContext, cx: &mut Context<Self>) {
        if self.chats.reply.is_some() || self.chats.current != Some(offer.chat_id) {
            return;
        }
        // Both use the runtime that would be stopped here.
        if self.measuring().is_some() {
            self.chats.problem = Some(
                tr(
                    "My models is measuring a model's speed. Send again when it is done, or stop \
                     it there.",
                )
                .into(),
            );
            cx.notify();
            return;
        }
        if self.api.leases > 0 {
            self.chats.problem = Some(
                tr("The local API is answering with this model. Try again when it is done.").into(),
            );
            cx.notify();
            return;
        }
        let mut own = self
            .listed_model(offer.model_id)
            .map(|m| m.overrides)
            .unwrap_or_default();
        own.context_tokens = Some(Some(offer.context));
        self.set_model_overrides(offer.model_id, own, cx);
        self.stop_server(cx);
        self.regenerate(cx);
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
                "llama.cpp is not installed yet; open a chat in the app to install it".into(),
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
                        "llama.cpp stopped while loading the model; the app shows its last \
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

    /// What the model is doing, and the details for a tooltip.
    pub(crate) fn runtime_status(&self) -> Option<(SharedString, Option<SharedString>)> {
        let name = |id: i64| {
            self.usable_models().find(|m| m.id == id).map_or_else(
                || tr("The model").to_owned(),
                |m| m.display_name().to_owned(),
            )
        };
        match &self.chats.server {
            ServerState::Starting {
                model_id, progress, ..
            } => {
                let name = name(*model_id);
                let text = match progress.percent() {
                    Some(percent) => tr!("Loading {name}\u{2026} {percent}%", name, percent),
                    None => tr!("Loading {name}\u{2026}", name),
                };
                Some((text.into(), None))
            }
            ServerState::Ready {
                model_id,
                server,
                context,
                fell_back,
                ..
            } => {
                let name = name(*model_id);
                let idle = self.chats.reply.is_none();
                let mut line = if self.measuring().is_some() {
                    tr!("Measuring the speed of {name}", name)
                } else if self.api.leases > 0 {
                    tr!("{name} is answering the local API", name)
                } else if idle {
                    tr!("{name} ready", name)
                } else {
                    tr!("{name} is answering", name)
                };
                if *fell_back {
                    line.push_str(tr(
                        ". Runs on the processor: the graphics card could not load it",
                    ));
                }
                let mut details = tr!(
                    "{context}-token context",
                    context = format::tokens(*context)
                );
                if let Some(memory) = memory_text(&server.measured(), &self.gpus) {
                    details.push_str(", ");
                    details.push_str(&memory);
                }
                if idle && self.measuring().is_none() && self.api.leases == 0 {
                    details.push_str(tr(". Unloads after 30 min without a message"));
                }
                Some((line.into(), Some(details.into())))
            }
            ServerState::Stopped | ServerState::Crashed { .. } => None,
        }
    }
}

/// The width of the conversation column: lines short enough to read.
const COLUMN: f32 = 720.;
/// The space kept on each side of the column.
const SIDE: f32 = 24.;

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
        .focus(move |s| focus_ring(s, ring))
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
        style: Style,
        thinking: ThinkingArg,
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

/// Whether `model` can go on from the middle of its answer. One that always thinks first
/// cannot.
fn goes_on(model: &Model) -> bool {
    matches!(model.new.thinking, Some(Thinking::None | Thinking::Switch))
}

/// The chat a reply goes to, or what a new one starts with.
struct ReplyPlace {
    chat_id: Option<i64>,
    instructions: Option<String>,
    project: Option<i64>,
}

/// Saves the message, starts the runtime if needed and streams the reply into the chat.
async fn run_reply(
    this: &Weak,
    cx: &mut gpui::AsyncApp,
    db: &store::Db,
    place: ReplyPlace,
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
    let mut unfinished = None;
    let (from_seq, text, attached) = match ask {
        Ask::Send { text, attached } => (None, Some(text), attached),
        Ask::Again { from_seq } => (Some(from_seq), None, Attachments::default()),
        Ask::Continue { message } => {
            unfinished = Some(*message);
            (None, None, Attachments::default())
        }
        Ask::Edit {
            from_seq,
            text,
            attached,
        } => (Some(from_seq), Some(text), attached),
    };
    let chat_id = match place.chat_id {
        Some(id) => id,
        None => match db
            .create_chat_in(
                title_for(text.as_deref().unwrap_or_default(), &attached),
                model_id,
                remote_model_id,
                place.instructions.as_deref(),
                place.project,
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
            Err(error) => return failed(tr("The chat could not be saved"), &error),
        },
    };
    if let Some(seq) = from_seq {
        if let Err(error) = db.branch_from(chat_id, seq).await {
            return failed(tr("The chat could not be saved"), &error);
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
            .add_message_with(chat_id, Role::User, text, Status::Done, attached)
            .await
        {
            Ok(m) => m,
            Err(error) => return failed(tr("The message could not be saved"), &error),
        };
        let _ = this.update(cx, |this, cx| this.show_message(question, cx));
    }
    let new = unfinished.is_none();
    let answer = match unfinished {
        Some(message) => message,
        None => match db
            .add_message(chat_id, Role::Assistant, String::new(), Status::Streaming)
            .await
        {
            Ok(m) => m,
            Err(error) => return failed(tr("The reply could not be saved"), &error),
        },
    };
    let _ = this.update(cx, |this, cx| {
        if let Some(reply) = &mut this.chats.reply {
            reply.began_len = text_len(&answer);
            reply.written = Some(answer.clone());
            reply.phase = if model_id.is_some() {
                Phase::Loading
            } else {
                Phase::Waiting
            };
        }
        if new {
            this.show_message(answer, cx);
        }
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
        Err(error) => return failed(tr("The chat could not be read"), &error),
    };
    let _ = this.update(cx, |this, _| {
        if let Some(reply) = &mut this.chats.reply {
            // More than the question and its answer.
            reply.has_older = messages.len() > 2;
        }
    });

    let documents = match read_documents(db, &messages, context_from).await {
        Ok(documents) => documents,
        Err(error) => return failed(tr("The chat could not be read"), &error),
    };
    let (model_id, style, thinking, launch) = match engine {
        Engine::Local {
            model_id,
            style,
            thinking,
            launch,
        } => (model_id, style, thinking, launch),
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
            let (earlier, sent) = messages.split_at(position_of(&messages, context_from));
            let room = runtime::asks_room(LEAST_REMOTE_CONTEXT);
            let asks = runtime::earlier_asks(&asks_in(earlier), room);
            let system = combined_instructions(instructions.as_deref(), asks.as_deref());
            let files = Files {
                images: Images::new(),
                documents,
            };
            let history = history(system.as_deref(), sent, &files);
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
    set_phase(this, cx, Phase::Preparing);
    let images = match read_images(this, cx, &messages, context_from).await {
        Ok(images) => images,
        Err(outcome) => return outcome,
    };
    let files = Files { images, documents };
    let sent = Sent {
        chat_id,
        model_id,
        instructions: instructions.as_deref(),
        messages: &messages,
        files: &files,
        context_from,
    };
    let history = match fit_context(this, cx, db, sent, thinking, &cancel).await {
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
        ServerState::Ready {
            server,
            temperature,
            ..
        } => Some(runtime::reply(
            &this.net,
            server,
            &history,
            Sampling {
                temperature: temperature_for(style, *temperature),
                thinking,
            },
            move |delta| {
                let _ = sender.unbounded_send(delta);
            },
            &cancel,
        )),
        _ => None,
    }) else {
        return Outcome::Failed(Some(tr("llama.cpp stopped before it could answer.").into()));
    };
    stream_reply(this, cx, done, deltas).await
}

/// Balanced is the model as its author meant it, when the file says so.
fn temperature_for(style: Style, authors: Option<f64>) -> f64 {
    match (style, authors) {
        (Style::Balanced, Some(authors)) => authors,
        _ => style.temperature(),
    }
}

/// Shows the reply as it streams in, and what its end means.
async fn stream_reply(
    this: &Weak,
    cx: &mut gpui::AsyncApp,
    done: impl Future<Output = Result<runtime::Finished, ChatError>>,
    mut deltas: futures::channel::mpsc::UnboundedReceiver<Delta>,
) -> Outcome {
    let drain = async {
        let mut last = Instant::now() - STREAM_REDRAW;
        while let Some(first) = deltas.next().await {
            // What arrives in the meantime goes into the same redraw.
            if let Some(wait) = STREAM_REDRAW.checked_sub(last.elapsed()) {
                cx.background_executor().timer(wait).await;
            }
            let mut batch = vec![first];
            while let Ok(more) = deltas.try_recv() {
                batch.push(more);
            }
            last = Instant::now();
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
            tr("The server refused the key. Enter a working one in Settings > Remote servers.")
                .into(),
        )),
        Err(ChatError::Remote(net::RemoteError::Offline)) => Outcome::Failed(Some(
            tr(
                "Work offline is on, so nothing is sent to the server. Turn it off in Settings > \
                 Network to use remote models.",
            )
            .into(),
        )),
        Err(ChatError::Local(LocalError::Status { body, .. }))
            if body.contains("exceed_context_size_error") =>
        {
            Outcome::Failed(Some(
                tr(
                    "The chat no longer fits the model's context. Start a new chat, or choose a \
                     longer context in Settings > Models.",
                )
                .into(),
            ))
        }
        Err(error) => Outcome::Failed(Some(
            format!("{}.", format::sentence(&error.to_string())).into(),
        )),
    }
}

/// Adds a piece to `written`, and says what the model is doing now.
fn add_delta(written: &mut Message, delta: Delta, phase: Phase) -> Phase {
    match delta {
        Delta::Reading {
            done,
            total,
            cached,
        } => {
            let new = total - cached;
            if new < READING_SHOWN || !matches!(phase, Phase::Preparing | Phase::Reading(_)) {
                return phase;
            }
            let percent = u64::from(done.saturating_sub(cached)) * 100 / u64::from(new);
            Phase::Reading(u8::try_from(percent).unwrap_or(100))
        }
        Delta::Reasoning(text) => {
            written.reasoning.get_or_insert_default().push_str(&text);
            Phase::Thinking
        }
        Delta::Content(text) => {
            written.content.push_str(&text);
            Phase::Writing
        }
    }
}

/// Brings `shown`, which holds the beginning of `written` or all of it, up to it.
fn show_written(shown: &mut Message, written: &Message) {
    let catch_up = |shown: &mut String, written: &str| match written.get(shown.len()..) {
        Some(rest) => shown.push_str(rest),
        None => written.clone_into(shown),
    };
    catch_up(&mut shown.content, &written.content);
    if let Some(reasoning) = &written.reasoning {
        catch_up(shown.reasoning.get_or_insert_default(), reasoning);
    }
}

/// A chat's conversation as it is sent to the model.
#[derive(Clone, Copy)]
struct Sent<'a> {
    chat_id: i64,
    model_id: i64,
    instructions: Option<&'a str>,
    /// All its messages, in order.
    messages: &'a [Message],
    files: &'a Files,
    /// Where it started when it was last sent.
    context_from: Option<i64>,
}

type Images = HashMap<String, Arc<[u8]>>;

/// What the messages sent carry.
#[derive(Debug, Default)]
struct Files {
    /// By file; empty when the model does not read images.
    images: Images,
    /// The texts of the documents, by document.
    documents: HashMap<i64, String>,
}

/// The documents of the messages that may be sent.
async fn read_documents(
    db: &store::Db,
    messages: &[Message],
    context_from: Option<i64>,
) -> Result<HashMap<i64, String>, store::DbError> {
    let Some(first) = messages[position_of(messages, context_from)..]
        .iter()
        .find(|m| !m.documents.is_empty())
    else {
        return Ok(HashMap::new());
    };
    db.document_texts(first.chat_id, first.seq).await
}

/// A remote server does not say how long its model's context is; any in use has this much.
const LEAST_REMOTE_CONTEXT: u32 = 4096;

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
                tr(
                    "llama.cpp could not load this model's image support, so it reads text only. \
                     Edit the message and remove the images, or choose another model.",
                )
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
                            tr(
                                "An image of this message is missing from the data folder. Edit \
                                 the message and attach it again.",
                            )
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
    thinking: ThinkingArg,
    cancel: &Cancel,
) -> Result<Vec<runtime::Message>, Outcome> {
    let Sent {
        chat_id,
        model_id,
        instructions,
        messages,
        files,
        context_from: saved_from,
    } = sent;
    let mut from = saved_from;
    let Ok(Some(context)) = this.update(cx, |this, _| match &this.chats.server {
        ServerState::Ready { context, .. } => Some(*context),
        _ => None,
    }) else {
        return Err(Outcome::Failed(Some(
            tr("llama.cpp stopped before it could answer.").into(),
        )));
    };
    let mut with_asks = true;
    // A few rounds: the first trim is an estimate from the count, the next one checks it.
    for _ in 0..6 {
        let start = position_of(messages, from);
        let asks = if with_asks {
            asks_that_fit(this, cx, &messages[..start], context, cancel).await?
        } else {
            None
        };
        let system = combined_instructions(instructions, asks.as_deref());
        let history = history(system.as_deref(), &messages[start..], files);
        let Some(tokens) = count(this, cx, &history, cancel).await? else {
            return Ok(history);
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
                let left_out = (start > 0 && asks.is_none()).then_some(chat_id);
                let line_changed = from != saved_from || this.chats.asks_left_out != left_out;
                this.chats.asks_left_out = left_out;
                // The line moves above the first message still sent, or says something else.
                if line_changed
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
                    len: sent_len(m),
                };
                (m.seq, turn)
            })
            .collect();
        let turns: Vec<runtime::Turn> = kept.iter().map(|(_, turn)| *turn).collect();
        let fixed = system.as_deref().map_or(0, str::len);
        match runtime::trim_point(&turns, fixed, tokens, room) {
            Some(ix) if ix > 0 => from = Some(kept[ix].0),
            // The newest message may fit without the earlier ones quoted before it.
            _ if with_asks && start > 0 => with_asks = false,
            _ => break,
        }
    }
    // A reply that goes on ends with its own beginning.
    if messages
        .last()
        .is_some_and(|m| m.role == Role::Assistant && !m.content.is_empty())
    {
        let context = format::tokens(context);
        return Err(Outcome::Failed(Some(
            tr!(
                "The model's context of {context} tokens has no room for the rest of this reply. \
                 Choose a longer context in Settings > Models.",
                context
            )
            .into(),
        )));
    }
    let question = messages
        .iter()
        .rposition(|m| m.role == Role::User)
        .unwrap_or_default();
    let alone = history(instructions, &messages[question..], files);
    let Some(tokens) = count(this, cx, &alone, cancel).await? else {
        return Ok(alone);
    };
    let longer = longer_context(this, cx, model_id, tokens, context, thinking).await;
    let mut problem = tr!(
        "This message takes {tokens} tokens, and the model's context of {context} has room for \
         {room} beside the reply.",
        tokens = format::thousands(tokens),
        context = format::tokens(context),
        room = format::thousands(context.saturating_sub(runtime::reply_room(context, thinking)))
    );
    if longer.is_none() {
        problem.push(' ');
        problem.push_str(tr(
            "Shorten it, attach less, or choose a model with a longer context.",
        ));
    }
    let _ = this.update(cx, |this, _| {
        this.chats.longer_context = longer.map(|context| LongerContext {
            chat_id,
            model_id,
            context,
        });
    });
    Err(Outcome::Failed(Some(problem.into())))
}

/// The shortest choice of context that has room for a message of `tokens` and the reply, if
/// the model was trained for it and it fits this computer.
async fn longer_context(
    this: &Weak,
    cx: &mut gpui::AsyncApp,
    model_id: i64,
    tokens: u32,
    now: u32,
    thinking: ThinkingArg,
) -> Option<u32> {
    let (choice, runtime_dir, path, target) = this
        .update(cx, |this, _| {
            let RuntimeState::Installed(runtime_dir) = &this.runtime else {
                return None;
            };
            let model = this.listed_model(model_id)?;
            let model_max = model.new.context_length.and_then(|n| u32::try_from(n).ok());
            let (choice, wanted) = context_with_room(tokens, now, model_max, thinking)?;
            let mut target = this.plan_target(model)?;
            target.wanted = wanted;
            Some((
                choice,
                runtime_dir.clone(),
                PathBuf::from(&model.new.path),
                target,
            ))
        })
        .ok()??;
    let plan = cx
        .background_executor()
        .spawn(async move { runtime::plan(&runtime_dir, &path, target) })
        .await
        .ok()?;
    (plan.estimate.context == target.wanted && plan.memory.holds(&plan.estimate)).then_some(choice)
}

/// The shortest choice longer than `now` that holds `tokens` and the reply, and what a model
/// trained for `model_max` tokens gets with it.
fn context_with_room(
    tokens: u32,
    now: u32,
    model_max: Option<u32>,
    thinking: ThinkingArg,
) -> Option<(u32, u32)> {
    CONTEXTS
        .iter()
        .filter_map(|(choice, _)| *choice)
        .find_map(|choice| {
            let gets = ContextChoice::Tokens(choice).wanted(model_max);
            let room = gets.saturating_sub(runtime::reply_room(gets, thinking));
            (gets > now && tokens <= room).then_some((choice, gets))
        })
}

/// The index of the first message that is sent.
fn position_of(messages: &[Message], from: Option<i64>) -> usize {
    messages
        .iter()
        .position(|m| from.is_none_or(|seq| m.seq >= seq))
        .unwrap_or(messages.len())
}

/// The tokens `history` takes. `None` when it cannot be counted: counting helps but is not
/// needed, as the runtime refuses a conversation that does not fit, and the reply says so.
async fn count(
    this: &Weak,
    cx: &mut gpui::AsyncApp,
    history: &[runtime::Message],
    cancel: &Cancel,
) -> Result<Option<u32>, Outcome> {
    let Ok(Some(counted)) = this.update(cx, |this, _| match &this.chats.server {
        ServerState::Ready { server, .. } => {
            Some(runtime::count_tokens(&this.net, server, history, cancel))
        }
        _ => None,
    }) else {
        return Ok(None);
    };
    match counted.await {
        Ok(tokens) => Ok(Some(tokens)),
        Err(ChatError::Local(LocalError::Cancelled)) => Err(Outcome::Cancelled),
        Err(_) => Ok(None),
    }
}

/// What the user wrote in `earlier`, the messages that are not sent, in at most a tenth of
/// the context (ADR 0023). The same messages always give the same text.
async fn asks_that_fit(
    this: &Weak,
    cx: &mut gpui::AsyncApp,
    earlier: &[Message],
    context: u32,
    cancel: &Cancel,
) -> Result<Option<String>, Outcome> {
    let asks = asks_in(earlier);
    let Some(text) = runtime::earlier_asks(&asks, runtime::asks_room(context)) else {
        return Ok(None);
    };
    let message = runtime::Message::text(runtime::Role::User, text.clone());
    let limit = context / 10;
    match count(this, cx, &[message], cancel).await? {
        // Digits or a rare script take more tokens than their length says.
        Some(tokens) if tokens > limit => {
            let room = text.len() as u64 * u64::from(limit) / u64::from(tokens);
            Ok(runtime::earlier_asks(&asks, room as usize))
        }
        _ => Ok(Some(text)),
    }
}

fn asks_in(messages: &[Message]) -> Vec<&str> {
    messages
        .iter()
        .filter(|m| m.role == Role::User)
        .map(|m| m.content.as_str())
        .collect()
}

fn set_phase(this: &Weak, cx: &mut gpui::AsyncApp, phase: Phase) {
    let _ = this.update(cx, |this, cx| {
        if let Some(reply) = &mut this.chats.reply {
            reply.phase = phase;
        }
        cx.notify();
    });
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
        (0, system) => Some(tr!("{memory} of memory", memory = format::bytes(system))),
        (card, 0) => Some(tr!(
            "{card} on the graphics card",
            card = format::bytes(card)
        )),
        (card, system) => Some(tr!(
            "{card} on the graphics card and {memory} of memory",
            card = format::bytes(card),
            memory = format::bytes(system)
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
                tr(
                    "My models is measuring a model's speed. Send again when it is done, or stop \
                     it there.",
                )
                .into(),
            ))),
            // A reply to the local API runs on another model; it is not cut off (ADR 0012).
            ServerState::Ready {
                model_id: running, ..
            } if this.api.leases > 0 => {
                let name = this.usable_models().find(|m| m.id == *running).map_or_else(
                    || tr("another model").to_owned(),
                    |m| m.display_name().to_owned(),
                );
                Err(Outcome::Failed(Some(
                    tr!(
                        "The local API is answering with {name}. Send again when it is done, or \
                         switch this chat to {name}.",
                        name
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
    let model = launch.model.clone();
    let temperature = cx.background_executor().spawn(async move {
        let file = std::fs::File::open(model).ok()?;
        gguf::Header::read(std::io::BufReader::new(file))
            .ok()?
            .temperature()
    });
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
    let temperature = temperature.await;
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
                    temperature,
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
    fn a_reply_keeps_growing_while_its_chat_is_off_the_screen() {
        let mut written = Message {
            id: 1,
            chat_id: 1,
            seq: 1,
            role: Role::Assistant,
            content: "Saved text".into(),
            reasoning: None,
            status: Status::Cancelled,
            tokens_per_second: None,
            created_at: 0,
            images: Vec::new(),
            documents: Vec::new(),
            starred: false,
        };
        // The chat was opened again and shows what was saved so far.
        let mut shown = written.clone();
        let phase = add_delta(&mut written, Delta::Reasoning("Да".into()), Phase::Loading);
        assert_eq!(phase, Phase::Thinking);
        let phase = add_delta(&mut written, Delta::Content(", ещё".into()), phase);
        assert_eq!(phase, Phase::Writing);
        show_written(&mut shown, &written);
        assert_eq!(shown.content, "Saved text, ещё");
        assert_eq!(shown.reasoning.as_deref(), Some("Да"));
        show_written(&mut shown, &written);
        assert_eq!(shown, written);
    }

    #[test]
    fn only_balanced_follows_the_models_author() {
        assert_eq!(temperature_for(Style::Balanced, Some(0.3)), 0.3);
        assert_eq!(temperature_for(Style::Balanced, None), 0.7);
        assert_eq!(temperature_for(Style::Precise, Some(1.0)), 0.2);
    }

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
            documents: Vec::new(),
            starred: false,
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
        let read = Files {
            images: HashMap::from([(file('a'), Arc::<[u8]>::from(&b"jpeg"[..]))]),
            ..Files::default()
        };
        let sent = history(None, &[only_images.clone()], &read);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].images.len(), 1);
        // A model that does not read images gets none, and an empty message stays out.
        let sent = history(None, &[only_images], &Files::default());
        assert_eq!(sent.len(), 1);
        assert!(sent[0].images.is_empty());
    }

    #[test]
    fn documents_go_before_the_text_of_their_message() {
        let document = |id, name: &str, size| DocumentFile {
            id,
            name: name.into(),
            pages: None,
            size,
        };
        let mut ask = message(Role::User, "How much?", Status::Done);
        ask.documents = vec![document(1, "lease.pdf", 13), document(2, "a\nb.txt", 1)];
        assert_eq!(sent_len(&ask), 23);
        let files = Files {
            documents: HashMap::from([(1, "Rent is 900.\n".into()), (2, "x".into())]),
            ..Files::default()
        };
        assert_eq!(
            history(None, &[ask], &files)[0].content,
            "--- Start of lease.pdf ---\nRent is 900.\n--- End of lease.pdf ---\n\n\
             --- Start of a b.txt ---\nx\n--- End of a b.txt ---\n\nHow much?"
        );
        // A document is a question by itself.
        let mut only = message(Role::User, "", Status::Done);
        only.documents = vec![document(1, "lease.pdf", 13)];
        assert_eq!(history(None, &[only], &files).len(), 1);
    }

    #[test]
    fn a_longer_context_is_offered_only_when_it_has_room() {
        let off = ThinkingArg::Default;
        assert_eq!(context_with_room(5000, 4096, None, off), Some((8192, 8192)));
        assert_eq!(
            context_with_room(7000, 4096, None, off),
            Some((16_384, 16_384))
        );
        // A model trained for less than the choice gets all it was trained for.
        assert_eq!(
            context_with_room(34_000, 32_768, Some(40_960), off),
            Some((65_536, 40_960))
        );
        assert_eq!(context_with_room(40_000, 32_768, Some(40_960), off), None);
        assert_eq!(context_with_room(5000, 8192, Some(8192), off), None);
        assert_eq!(context_with_room(100_000, 8192, None, off), None);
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
            &Files::default(),
        );
        let text: Vec<&str> = sent.iter().map(|m| m.content.as_str()).collect();
        assert_eq!(text, ["Hi", "Again", "Half a rep"]);
    }

    #[test]
    fn the_answer_button_speaks_of_thinking_only_when_there_is_a_choice() {
        let mut settings = store::Settings::default();
        settings.effort = Effort::Low;
        assert_eq!(answer_label(None, &settings), "Balanced");
        assert_eq!(answer_label(Some(Thinking::None), &settings), "Balanced");
        assert_eq!(
            answer_label(Some(Thinking::Switch), &settings),
            "Balanced, low thinking"
        );
        settings.effort = Effort::Off;
        assert_eq!(
            answer_label(Some(Thinking::Switch), &settings),
            "Balanced, no thinking"
        );
        assert_eq!(
            answer_label(Some(Thinking::Levels), &settings),
            "Balanced, low thinking"
        );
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
            &Files::default(),
        );
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].role, runtime::Role::System);
        assert_eq!(sent[0].content, "Answer in one word.");
        assert_eq!(sent[1].role, runtime::Role::User);
    }

    #[test]
    fn a_title_is_the_first_line_cut_short() {
        let none = Attachments::default();
        assert_eq!(title_for("\n  Привет, мир  \nsecond", &none), "Привет, мир");
        let long = "x".repeat(100);
        assert_eq!(title_for(&long, &none).chars().count(), TITLE_CHARS + 1);
        assert_eq!(title_for("   ", &none), "New chat");
        // A file and no words: the chat is about the file.
        let lease = Attachments {
            documents: vec![NewDocument::Read {
                name: "lease.pdf".into(),
                pages: None,
                text: "Rent".into(),
            }],
            ..Attachments::default()
        };
        assert_eq!(title_for(" ", &lease), "lease.pdf");
        assert_eq!(title_for("How much?", &lease), "How much?");
    }
}
