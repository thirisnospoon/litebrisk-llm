//! Chats: the list of chats, the conversation, and the runtime that answers it
//! (docs/adr/0002-inference-runtime.md).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use gpui::{
    AnyElement, AppContext, Context, Corner, Entity, FontWeight, InteractiveElement, IntoElement,
    ListAlignment, ListState, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window, anchored, deferred, div, list, prelude::FluentBuilder, px, relative,
    uniform_list,
};
use net::{Cancel, LocalError};
use runtime::{
    ChatError, Delta, Exited, Launch, Sampling, Server, StartError, Target, ThinkingArg,
};
use store::{Chat, Effort, Message, MessageUpdate, Model, Role, Status, Style, Thinking};

use crate::format;
use crate::icons::icon;
use crate::markdown_view;
use crate::models_page::FALLBACK_CONTEXT;
use crate::runtime_page::RuntimeState;
use crate::shell::{SettingsSection, Shell, secondary};
use crate::text_area::{Submitted, TextArea};
use crate::theme::Theme;
use crate::widgets::{
    ButtonKind, button, heading, icon_button, menu, menu_item, nav_item, text_button, tooltip,
};

/// The runtime holds the model in memory; after this long without a message it stops and
/// gives the memory back.
const IDLE_STOP: Duration = Duration::from_secs(30 * 60);
/// While a reply streams, it is saved this often, so a crash loses at most this much.
const SAVE_EVERY: Duration = Duration::from_secs(2);
const CHAT_ROW: f32 = 30.;
const TITLE_CHARS: usize = 60;
const PARSED_CAP: usize = 512;

pub(crate) struct Chats {
    list: Vec<Chat>,
    loaded: bool,
    current: Option<i64>,
    messages: Vec<Message>,
    view: ListState,
    /// Bumped when another chat is shown, so a late load of the previous one is dropped.
    shown: u64,
    /// The model a new chat runs on.
    model_for_new: Option<i64>,
    pub(crate) composer: Entity<TextArea>,
    reply: Option<Reply>,
    server: ServerState,
    /// Bumped whenever the server is replaced or stopped on purpose: the exit report of the
    /// old one then no longer applies.
    server_generation: u64,
    /// Bumped by every reply, so only the last one's idle timer stops the server.
    idle_generation: u64,
    picking_model: bool,
    answer_menu_open: bool,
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
    _composer: [Subscription; 3],
}

/// What the request says about thinking, in the terms the model's template reads.
fn thinking_arg(thinking: Option<Thinking>, effort: Effort) -> ThinkingArg {
    match thinking {
        Some(Thinking::Switch) => ThinkingArg::Enabled(effort != Effort::Off),
        Some(Thinking::Levels) => ThinkingArg::Effort(match effort {
            Effort::Off => "low",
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
        (Some(Thinking::Switch), _) => Some("thinking"),
        (Some(Thinking::Levels), Effort::Off) => Some("low thinking"),
        (Some(Thinking::Levels), Effort::Normal) => Some("medium thinking"),
        (Some(Thinking::Levels), Effort::Deep) => Some("high thinking"),
        _ => None,
    };
    match think {
        Some(think) => format!("{style}, {think}").into(),
        None => style.into(),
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

/// What a reply answers.
enum Ask {
    /// A new message.
    Send(String),
    /// The conversation again, without the reply at `from_seq`.
    Again { from_seq: i64 },
    /// The message at `from_seq` rewritten: it and the messages after it are replaced.
    Edit { from_seq: i64, text: String },
}

struct Reply {
    chat_id: Option<i64>,
    model_id: i64,
    message_id: Option<i64>,
    cancel: Cancel,
    phase: Phase,
    last_save: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Saving,
    Loading,
    Thinking,
    Writing,
}

enum ServerState {
    Stopped,
    Starting {
        model_id: i64,
    },
    Ready {
        model_id: i64,
        server: Server,
        /// The context it was started with, in tokens.
        context: u32,
        /// It was meant for the graphics card, which could not load the model.
        fell_back: bool,
        /// Physical memory the runtime uses, sampled after it starts and after each reply.
        memory: Option<u64>,
    },
    /// It stopped on its own. The next message starts it again; nothing restarts it
    /// unasked.
    Crashed {
        exited: Exited,
        /// It stopped before the model finished loading.
        loading: bool,
    },
}

impl Chats {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Shell>) -> Self {
        let composer = cx.new(|cx| TextArea::new("Ask anything".into(), theme, cx));
        let submitted = cx.subscribe(&composer, |this, _, _: &Submitted, cx| this.send(cx));
        // The Send button follows whether there is text.
        let edited = cx.observe(&composer, |_, _, cx| cx.notify());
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
        Self {
            list: Vec::new(),
            loaded: false,
            current: None,
            messages: Vec::new(),
            view: ListState::new(0, ListAlignment::Bottom, px(400.)),
            shown: 0,
            model_for_new: None,
            composer,
            reply: None,
            server: ServerState::Stopped,
            server_generation: 0,
            idle_generation: 0,
            picking_model: false,
            answer_menu_open: false,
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
            _composer: [submitted, edited, saved],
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
/// replies that produced nothing and without the model's thinking.
fn history(instructions: Option<&str>, messages: &[Message]) -> Vec<runtime::Message> {
    let instructions = instructions.map(|text| runtime::Message {
        role: runtime::Role::System,
        content: text.to_owned(),
    });
    instructions
        .into_iter()
        .chain(
            messages
                .iter()
                .filter(|m| !m.content.trim().is_empty())
                .map(|m| runtime::Message {
                    role: match m.role {
                        Role::System => runtime::Role::System,
                        Role::User => runtime::Role::User,
                        Role::Assistant => runtime::Role::Assistant,
                    },
                    content: m.content.clone(),
                }),
        )
        .collect()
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

    fn open_chat(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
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
        let shown = chats.shown;
        let messages = self.db.messages(id);
        cx.spawn(async move |this, cx| {
            let result = messages.await;
            let _ = this.update(cx, |this, cx| {
                if this.chats.shown != shown {
                    return;
                }
                match result {
                    Ok(messages) => {
                        this.chats.view.reset(messages.len());
                        this.chats.messages = messages;
                    }
                    Err(error) => {
                        this.chats.problem =
                            Some(format!("The chat could not be read: {error}.").into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chats = &mut self.chats;
        if let Some(id) = chats.current.take() {
            // A new chat starts on the model the last one used.
            chats.model_for_new = chats
                .list
                .iter()
                .find(|c| c.id == id)
                .and_then(|c| c.model_id)
                .or(chats.model_for_new);
        }
        chats.shown += 1;
        chats.messages.clear();
        chats.view.reset(0);
        chats.confirm_delete = false;
        chats.chat_menu_open = false;
        chats.picking_model = false;
        chats.instructions_new = None;
        window.focus(chats.composer.read(cx).focus_handle());
        self.leave_chat(cx);
        cx.notify();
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
    /// deleted.
    fn drop_messages_from(&mut self, chat_id: i64, seq: i64, cx: &mut Context<Self>) {
        if self.chats.current != Some(chat_id) {
            return;
        }
        let len = self.chats.messages.len();
        let Some(at) = self.chats.messages.iter().position(|m| m.seq >= seq) else {
            return;
        };
        // SQLite gives the next message the id of the last one deleted, so nothing kept by
        // id may outlive the message.
        for gone in self.chats.messages.drain(at..) {
            self.chats.parsed.borrow_mut().remove(&gone.id);
            self.chats.thinking_open.remove(&gone.id);
        }
        self.chats.view.splice(at..len, 0);
        cx.notify();
    }

    /// The model the shown chat runs on, if it is still listed and its file is there.
    fn chat_model(&self) -> Option<&Model> {
        let id = match self.chats.current {
            Some(current) => self.chats.list.iter().find(|c| c.id == current)?.model_id?,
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

    fn pick_model(&mut self, model_id: i64, cx: &mut Context<Self>) {
        self.chats.picking_model = false;
        if self.chats.reply.is_some() {
            return;
        }
        match self.chats.current {
            None => self.chats.model_for_new = Some(model_id),
            Some(chat_id) => {
                if let Some(chat) = self.chats.list.iter_mut().find(|c| c.id == chat_id) {
                    chat.model_id = Some(model_id);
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
        if let Some(reply) = &self.chats.reply
            && reply.model_id == id
        {
            reply.cancel.cancel();
        }
        let runs_it = match &self.chats.server {
            ServerState::Starting { model_id } | ServerState::Ready { model_id, .. } => {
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
        for chat in &mut self.chats.list {
            if chat.model_id == Some(id) {
                chat.model_id = None;
            }
        }
    }

    /// Stops any reply on model `id` and takes it out of memory, so its file can be deleted.
    pub(crate) fn unload_model(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(reply) = &self.chats.reply
            && reply.model_id == id
        {
            reply.cancel.cancel();
        }
        let runs_it = match &self.chats.server {
            ServerState::Starting { model_id } | ServerState::Ready { model_id, .. } => {
                *model_id == id
            }
            _ => false,
        };
        if runs_it {
            self.stop_server(cx);
        }
    }

    fn stop_server(&mut self, cx: &mut Context<Self>) {
        self.chats.server_generation += 1;
        if let ServerState::Ready { server, .. } =
            std::mem::replace(&mut self.chats.server, ServerState::Stopped)
        {
            server.stop();
        }
        cx.notify();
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
        if text.is_empty() {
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
            },
            None => Ask::Send(text),
        };
        self.start_reply(ask, cx);
    }

    fn start_reply(&mut self, ask: Ask, cx: &mut Context<Self>) {
        let Some(model) = self.chat_model().cloned() else {
            self.chats.problem = Some("Choose a model for this chat first.".into());
            cx.notify();
            return;
        };
        let RuntimeState::Installed(runtime_dir) = &self.runtime else {
            return;
        };
        let runtime_dir = runtime_dir.clone();
        if !matches!(ask, Ask::Again { .. }) {
            self.chats
                .composer
                .update(cx, |composer, cx| composer.set_text("", cx));
        }
        self.chats.editing = None;
        self.chats.problem = None;
        self.chats.confirm_delete = false;
        let cancel = Cancel::new();
        self.chats.reply = Some(Reply {
            chat_id: self.chats.current,
            model_id: model.id,
            message_id: None,
            cancel: cancel.clone(),
            phase: Phase::Saving,
            last_save: Instant::now(),
        });
        cx.notify();
        let planned = self.planned_context(model.id);
        // My models has not planned this model yet: plan it before it loads.
        let target = match planned {
            Some(_) => None,
            None => self.model_memory().map(|m| self.plan_target(&model, m)),
        };
        let launch = Launch {
            runtime: runtime_dir,
            model: PathBuf::from(&model.new.path),
            model_size: model.new.size_bytes,
            context: planned.unwrap_or(FALLBACK_CONTEXT),
            cpu_only: self.cpu_only(),
            key_dir: self.folder_root().to_path_buf(),
        };
        let sampling = self.sampling(&model);
        cx.spawn(async move |this, cx| {
            let outcome =
                run_reply(&this, cx, ask, model.id, sampling, (launch, target), cancel).await;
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
        let (status, tokens_per_second, problem) = match outcome {
            Outcome::Done(finished) => (
                Status::Done,
                finished.tokens_per_second,
                finished.cut_short.then(|| {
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
            }
            let saved = self.db.update_message(
                id,
                MessageUpdate {
                    content,
                    reasoning,
                    status,
                    tokens_per_second,
                },
            );
            cx.spawn(async move |this, cx| {
                if let Err(error) = saved.await {
                    let _ = this.update(cx, |this, cx| {
                        this.chats.problem =
                            Some(format!("The reply could not be saved: {error}.").into());
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        self.sample_runtime_memory();
        self.stop_when_idle(cx);
        cx.notify();
    }

    fn sample_runtime_memory(&mut self) {
        if let ServerState::Ready { server, memory, .. } = &mut self.chats.server {
            *memory = platform::process::memory(server.pid())
                .ok()
                .map(|m| m.working_set);
        }
    }

    fn stop_when_idle(&mut self, cx: &mut Context<Self>) {
        self.chats.idle_generation += 1;
        let generation = self.chats.idle_generation;
        let timer = cx.background_executor().timer(IDLE_STOP);
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |this, cx| {
                if this.chats.idle_generation == generation && this.chats.reply.is_none() {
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
        self.chats.view.splice(ix..ix + 1, 1);
        if reply.last_save.elapsed() >= SAVE_EVERY {
            reply.last_save = Instant::now();
            let saved = self.db.update_message(
                id,
                MessageUpdate {
                    content: message.content.clone(),
                    reasoning: message.reasoning.clone(),
                    status: Status::Streaming,
                    tokens_per_second: None,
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
                    Ok(()) => this.chats.list.retain(|c| c.id != id),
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

    pub(crate) fn chats_listed(&self) -> &[Chat] {
        &self.chats.list
    }

    /// Starts a new chat on `id` and shows it, ready to type.
    pub(crate) fn use_model_for_new_chat(&mut self, id: i64, cx: &mut Context<Self>) {
        let chats = &mut self.chats;
        chats.current = None;
        chats.shown += 1;
        chats.messages.clear();
        chats.view.reset(0);
        chats.confirm_delete = false;
        chats.picking_model = false;
        chats.model_for_new = Some(id);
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
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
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
        uniform_list(
            "chats",
            self.chats.list.len(),
            cx.processor(|this: &mut Shell, range: std::ops::Range<usize>, _, cx| {
                let t = this.theme;
                let here = this.showing_chats();
                range
                    .filter_map(|i| {
                        let chat = this.chats.list.get(i)?;
                        let id = chat.id;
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
                            .h(px(CHAT_ROW)),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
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
        let items: Vec<AnyElement> = std::iter::once(instructions_item)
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
                .flex()
                .items_center()
                .gap(px(4.))
                .children(badge)
                .child(icon_button(
                    "chat-menu",
                    "ellipsis",
                    "Chat options",
                    &t,
                    cx.listener(|this, _, _, cx| {
                        this.chats.chat_menu_open = !this.chats.chat_menu_open;
                        cx.notify();
                    }),
                ))
                .when(chats.chat_menu_open, |d| {
                    d.child(
                        deferred(
                            anchored()
                                .anchor(Corner::TopRight)
                                .child(div().mt(px(4.)).child(menu(&t, 200., items))),
                        )
                        .with_priority(1),
                    )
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
        let current = self.chat_model().map(|m| m.id);
        let mut items: Vec<AnyElement> = self
            .usable_models()
            .map(|m| {
                let id = m.id;
                let fit = self.fit_label(id);
                menu_item(
                    ("model", id as u64),
                    Some(if current == Some(id) { "check" } else { "box" }),
                    div()
                        .flex()
                        .flex_col()
                        .child(SharedString::from(m.new.name.clone()))
                        .when_some(fit, |d, (label, color)| {
                            d.child(div().text_size(px(12.)).text_color(color).child(label))
                        }),
                    &t,
                    cx.listener(move |this, _, _, cx| this.pick_model(id, cx)),
                )
                .py(px(4.))
                .into_any_element()
            })
            .collect();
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
        deferred(
            anchored()
                .anchor(Corner::BottomLeft)
                .child(div().mb(px(4.)).child(menu(&t, 300., items))),
        )
        .with_priority(1)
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

    fn answer_menu(&self, thinking: Option<Thinking>, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let (effort, style) = (self.settings.effort, self.settings.style);
        let row = |id: &'static str,
                   on: bool,
                   label: &'static str,
                   note: &'static str,
                   cx: &mut Context<Self>,
                   pick: (Option<Effort>, Option<Style>)| {
            // The check is the cue, not color; a blank keeps the labels in line.
            let mark = if on {
                icon("check", 16., t.text).into_any_element()
            } else {
                div().size(px(16.)).flex_none().into_any_element()
            };
            menu_item(
                id,
                None,
                div().flex().items_center().gap(px(8.)).child(mark).child(
                    div().flex().flex_col().child(label).child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.text_muted)
                            .child(note),
                    ),
                ),
                &t,
                cx.listener(move |this, _, _, cx| this.set_answer(pick.0, pick.1, cx)),
            )
            .py(px(4.))
            .into_any_element()
        };
        let mut items: Vec<AnyElement> = Vec::new();
        match thinking {
            Some(Thinking::Switch) => {
                items.push(heading(&t, "Thinking").into_any_element());
                let thinks = effort != Effort::Off;
                items.push(row(
                    "think-on",
                    thinks,
                    "On",
                    "Works it out before answering: better on hard questions, slower",
                    cx,
                    (Some(Effort::Normal), None),
                ));
                items.push(row(
                    "think-off",
                    !thinks,
                    "Off",
                    "Answers at once",
                    cx,
                    (Some(Effort::Off), None),
                ));
            }
            Some(Thinking::Levels) => {
                items.push(heading(&t, "Thinking").into_any_element());
                items.push(row(
                    "think-low",
                    effort == Effort::Off,
                    "Low",
                    "A short look before answering: the fastest",
                    cx,
                    (Some(Effort::Off), None),
                ));
                items.push(row(
                    "think-medium",
                    effort == Effort::Normal,
                    "Medium",
                    "For most questions",
                    cx,
                    (Some(Effort::Normal), None),
                ));
                items.push(row(
                    "think-high",
                    effort == Effort::Deep,
                    "High",
                    "For hard problems: can think for minutes",
                    cx,
                    (Some(Effort::Deep), None),
                ));
            }
            Some(Thinking::None) | None => {}
        }
        items.push(heading(&t, "Style").into_any_element());
        items.push(row(
            "style-precise",
            style == Style::Precise,
            "Precise",
            "Facts and code: keeps to the likeliest answer",
            cx,
            (None, Some(Style::Precise)),
        ));
        items.push(row(
            "style-balanced",
            style == Style::Balanced,
            "Balanced",
            "For most chats",
            cx,
            (None, Some(Style::Balanced)),
        ));
        items.push(row(
            "style-creative",
            style == Style::Creative,
            "Creative",
            "Ideas and stories: more varied",
            cx,
            (None, Some(Style::Creative)),
        ));
        deferred(
            anchored()
                .anchor(Corner::BottomLeft)
                .child(div().mb(px(4.)).child(menu(&t, 320., items))),
        )
        .with_priority(1)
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
        if let ServerState::Crashed { exited, loading } = &self.chats.server {
            let code = exited
                .code
                .map_or_else(|| "unknown".to_owned(), |c| c.to_string());
            let message = if *loading {
                format!(
                    "The model could not be loaded (exit code {code}). The file may be damaged, \
                     or the model may need more memory than is free."
                )
            } else {
                format!(
                    "The runtime stopped unexpectedly (exit code {code}). Your next message \
                     starts it again."
                )
            };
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
                        banner(&t, t.error, t.error_bg, message.into()).child(text_button(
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
            let (head, line): (SharedString, SharedString) = match self.chat_model() {
                Some(m) => (
                    "What can I help with?".into(),
                    format!(
                        "{} runs on this computer. Nothing you type here leaves it.",
                        m.new.name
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
        let footer =
            (note.is_some() || copy.is_some() || again.is_some() || edit.is_some()).then(|| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .children(copy)
                    .children(again)
                    .children(note.map(|(text, color)| {
                        div().text_size(px(12.)).text_color(color).child(text)
                    }))
                    .children(edit)
            });
        let column = div().w_full().max_w(px(COLUMN)).flex().flex_col();
        let column = if user {
            column.items_end().child(
                div()
                    .max_w(relative(0.8))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .bg(t.panel)
                    .border_1()
                    .border_color(if editing { t.focus_ring } else { t.divider })
                    .child(body),
            )
        } else {
            column.gap(px(6.)).child(body)
        };
        div()
            .w_full()
            .flex()
            .justify_center()
            .px(px(24.))
            .py(px(10.))
            .child(column.children(footer))
            .into_any_element()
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
        match &self.runtime {
            RuntimeState::Installed(_) => {}
            RuntimeState::Checking => return div().into_any_element(),
            RuntimeState::Installing { .. } => {
                return centered_note(&t, "Installing the runtime that runs models\u{2026}", None);
            }
            RuntimeState::Missing { .. } => {
                return centered_note(
                    &t,
                    "Chats need the runtime that runs models, about 26 MB to download.",
                    Some(
                        button(
                            "go-runtime",
                            "Install the runtime",
                            ButtonKind::Primary,
                            &t,
                            cx.listener(|this, _, _, cx| {
                                this.open_settings(SettingsSection::Runtime, cx)
                            }),
                        )
                        .into_any_element(),
                    ),
                );
            }
        }
        let busy = self.chats.reply.is_some();
        let empty = self.chats.composer.read(cx).text().trim().is_empty();
        let ready = !busy && !empty && self.chat_model().is_some();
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
        let model_name: SharedString = self
            .chat_model()
            .map_or("Choose a model".into(), |m| m.new.name.clone().into());
        let picker = div()
            .child(
                text_button(
                    "pick-model",
                    Some("box"),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(model_name)
                        .child(icon("chevron-down", 12., t.text_muted)),
                    &t,
                    cx.listener(|this, _, _, cx| {
                        if this.chats.reply.is_none() {
                            this.chats.picking_model = !this.chats.picking_model;
                            this.chats.answer_menu_open = false;
                            cx.notify();
                        }
                    }),
                )
                .text_color(t.text)
                .when(busy, |b| b.opacity(0.6)),
            )
            .when(self.chats.picking_model, |d| d.child(self.model_menu(cx)));
        let thinking = self.chat_model().and_then(|m| m.new.thinking);
        let answer = div()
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
                    cx.listener(|this, _, _, cx| {
                        this.chats.answer_menu_open = !this.chats.answer_menu_open;
                        this.chats.picking_model = false;
                        cx.notify();
                    }),
                )
                .text_color(t.text),
            )
            .when(self.chats.answer_menu_open, |d| {
                d.child(self.answer_menu(thinking, cx))
            });
        let hint = if busy {
            "Esc stops the reply"
        } else {
            "Enter sends, Shift+Enter adds a line"
        };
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
                            .child(picker)
                            .child(answer)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.))
                                    .text_color(t.text_muted)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(hint),
                            )
                            .child(action),
                    ),
            )
            .into_any_element()
    }

    fn server_exited(&mut self, generation: u64, exited: Exited, cx: &mut Context<Self>) {
        if self.chats.server_generation != generation {
            return;
        }
        self.chats.server = ServerState::Crashed {
            exited,
            loading: false,
        };
        self.chats.show_log = false;
        cx.notify();
    }

    /// What the runtime is doing, for the status bar; `None` while it is not running.
    pub(crate) fn runtime_status(&self) -> Option<SharedString> {
        let name = |id: i64| {
            self.usable_models()
                .find(|m| m.id == id)
                .map_or_else(|| "The model".to_owned(), |m| m.new.name.clone())
        };
        match &self.chats.server {
            ServerState::Starting { model_id } => {
                Some(format!("Loading {}\u{2026}", name(*model_id)).into())
            }
            ServerState::Ready {
                model_id,
                memory,
                context,
                fell_back,
                ..
            } => {
                let mut line = format!(
                    "{} loaded, {}-token context",
                    name(*model_id),
                    format::tokens(*context)
                );
                if let Some(bytes) = memory {
                    line.push_str(&format!(", {} of memory", format::bytes(*bytes)));
                }
                if *fell_back {
                    line.push_str(". Runs on the processor: the graphics card could not load it");
                }
                if self.chats.reply.is_none() {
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

fn centered_note(t: &Theme, text: &'static str, action: Option<AnyElement>) -> AnyElement {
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
                        .child(text),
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

enum Outcome {
    Done(runtime::Finished),
    Cancelled,
    /// The reason, unless a banner already shows it.
    Failed(Option<SharedString>),
}

type Weak = gpui::WeakEntity<Shell>;

/// Saves the message, starts the runtime if needed and streams the reply into the chat.
async fn run_reply(
    this: &Weak,
    cx: &mut gpui::AsyncApp,
    ask: Ask,
    model_id: i64,
    sampling: Sampling,
    launch: (Launch, Option<Target>),
    cancel: Cancel,
) -> Outcome {
    let failed = |what: &str, error: &dyn std::fmt::Display| {
        Outcome::Failed(Some(format!("{what}: {error}.").into()))
    };
    let Ok((db, chat_id, instructions)) = this.update(cx, |this, _| {
        (
            this.db.clone(),
            this.chats.current,
            this.chats.instructions_new.clone(),
        )
    }) else {
        return Outcome::Cancelled;
    };

    let (from_seq, text) = match ask {
        Ask::Send(text) => (None, Some(text)),
        Ask::Again { from_seq } => (Some(from_seq), None),
        Ask::Edit { from_seq, text } => (Some(from_seq), Some(text)),
    };
    let chat_id = match chat_id {
        Some(id) => id,
        None => match db
            .create_chat(
                title_for(text.as_deref().unwrap_or_default()),
                Some(model_id),
                instructions.as_deref(),
            )
            .await
        {
            Ok(chat) => {
                let id = chat.id;
                let _ = this.update(cx, |this, cx| {
                    this.chats.instructions_new = None;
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
        if let Err(error) = db.delete_messages_from(chat_id, seq).await {
            return failed("The chat could not be saved", &error);
        }
        let _ = this.update(cx, |this, cx| this.drop_messages_from(chat_id, seq, cx));
    }
    if let Some(text) = text {
        let question = match db
            .add_message(chat_id, Role::User, text, Status::Done)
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
            reply.phase = Phase::Loading;
        }
        this.show_message(answer, cx);
    });
    let instructions = this
        .update(cx, |this, _| {
            this.chats
                .list
                .iter()
                .find(|c| c.id == chat_id)
                .and_then(|c| c.instructions.clone())
        })
        .ok()
        .flatten();
    let history = match db.messages(chat_id).await {
        Ok(messages) => history(instructions.as_deref(), &messages),
        Err(error) => return failed("The chat could not be read", &error),
    };

    if let Err(outcome) = ensure_server(this, cx, model_id, launch, &cancel).await {
        return outcome;
    }
    if cancel.is_cancelled() {
        return Outcome::Cancelled;
    }

    let (sender, mut deltas) = futures::channel::mpsc::unbounded();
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
        Err(ChatError::Local(LocalError::Cancelled)) => Outcome::Cancelled,
        Err(error) => Outcome::Failed(Some(
            format!("{}.", format::sentence(&error.to_string())).into(),
        )),
    }
}

/// Starts the runtime with `model_id` unless it already runs it.
async fn ensure_server(
    this: &Weak,
    cx: &mut gpui::AsyncApp,
    model_id: i64,
    (mut launch, target): (Launch, Option<Target>),
    cancel: &Cancel,
) -> Result<(), Outcome> {
    let running = this
        .update(cx, |this, cx| {
            if let ServerState::Ready {
                model_id: running, ..
            } = &this.chats.server
                && *running == model_id
            {
                return true;
            }
            // Another model, a crashed runtime or none: start afresh.
            this.stop_server(cx);
            this.chats.server = ServerState::Starting { model_id };
            cx.notify();
            false
        })
        .map_err(|_| Outcome::Cancelled)?;
    if running {
        return Ok(());
    }
    if let Some(target) = target {
        let (runtime_dir, model) = (launch.runtime.clone(), launch.model.clone());
        let planned = cx
            .background_executor()
            .spawn(async move { runtime::plan(&runtime_dir, &model, target) })
            .await;
        // Without a plan the model still gets a short context that nearly always fits.
        if let Ok(plan) = planned {
            launch.context = plan.estimate.context;
        }
        if cancel.is_cancelled() {
            let _ = this.update(cx, |this, _| {
                if matches!(this.chats.server, ServerState::Starting { .. }) {
                    this.chats.server = ServerState::Stopped;
                }
            });
            return Err(Outcome::Cancelled);
        }
    }
    let (context, cpu_only) = (launch.context, launch.cpu_only);
    let (generation, start) = this
        .update(cx, |this, _| {
            (
                this.chats.server_generation,
                runtime::start(&this.net, launch, cancel),
            )
        })
        .map_err(|_| Outcome::Cancelled)?;
    let result = start.await;
    let mut exited_watch = None;
    let outcome = this
        .update(cx, |this, cx| {
            let current = this.chats.server_generation == generation;
            let outcome = match result {
                Ok((server, exited)) if current => {
                    this.chats.server = ServerState::Ready {
                        model_id,
                        fell_back: server.on_processor() && !cpu_only,
                        server,
                        context,
                        memory: None,
                    };
                    this.sample_runtime_memory();
                    exited_watch = Some(exited);
                    Ok(())
                }
                Ok((server, _)) => {
                    server.stop();
                    Err(Outcome::Cancelled)
                }
                Err(StartError::Cancelled) => Err(Outcome::Cancelled),
                Err(StartError::Exited(exited)) => {
                    if current {
                        this.chats.server = ServerState::Crashed {
                            exited,
                            loading: true,
                        };
                    }
                    // The banner for the stopped runtime says what happened.
                    Err(Outcome::Failed(None))
                }
                Err(error) => Err(Outcome::Failed(Some(
                    format!("{}.", format::sentence(&error.to_string())).into(),
                ))),
            };
            if current
                && !matches!(
                    this.chats.server,
                    ServerState::Ready { .. } | ServerState::Crashed { .. }
                )
            {
                this.chats.server = ServerState::Stopped;
            }
            cx.notify();
            outcome
        })
        .map_err(|_| Outcome::Cancelled)?;
    if let Some(exited) = exited_watch {
        let this = this.clone();
        cx.spawn(async move |cx| {
            if let Ok(exited) = exited.await {
                let _ = this.update(cx, |this, cx| this.server_exited(generation, exited, cx));
            }
        })
        .detach();
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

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
        }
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
        );
        let text: Vec<&str> = sent.iter().map(|m| m.content.as_str()).collect();
        assert_eq!(text, ["Hi", "Again", "Half a rep"]);
    }

    #[test]
    fn thinking_is_asked_for_in_the_terms_each_template_reads() {
        assert_eq!(
            thinking_arg(Some(Thinking::Switch), Effort::Off),
            ThinkingArg::Enabled(false)
        );
        assert_eq!(
            thinking_arg(Some(Thinking::Switch), Effort::Deep),
            ThinkingArg::Enabled(true)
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
