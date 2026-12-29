//! F1: what the app can do and the keys for it, to search and to run.

use std::rc::Rc;

use gpui::{
    Action, AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, Keymap,
    ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Window, deferred, div, prelude::FluentBuilder, px,
};

use crate::chat_page::{FindInChat, FindNext, FindPrevious};
use crate::shell::{SettingsSection, Shell, secondary};
use crate::text::tr;
use crate::text_area::{Copy, Down, Edited, Newline, Paste, Redo, Submitted, TextArea, Undo, Up};
use crate::theme::Theme;
use crate::widgets::{floating, heading};
use crate::{
    FindChats, FocusNext, FocusPrevious, NewChat, OpenSettings, Rename, ShowChats, ShowCommands,
    ShowDiscover, ShowModels,
};

const ROW: f32 = 30.;

/// The list while it is open.
pub(crate) struct Commands {
    field: Entity<TextArea>,
    /// The row Enter runs, among those that match.
    chosen: usize,
    scroll: ScrollHandle,
    _field: [Subscription; 2],
}

type Run = Rc<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>)>;

struct Command {
    name: SharedString,
    keys: SharedString,
    /// `None` for keys that mean something only where they are pressed.
    run: Option<Run>,
}

impl Command {
    fn new(
        name: &str,
        keys: impl Into<SharedString>,
        run: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> Self {
        Self {
            name: name.to_owned().into(),
            keys: keys.into(),
            run: Some(Rc::new(run)),
        }
    }

    fn only_keys(name: &str, keys: impl Into<SharedString>) -> Self {
        Self {
            name: name.to_owned().into(),
            keys: keys.into(),
            run: None,
        }
    }
}

/// The keys bound to `action`, as they are written on them.
fn keys_of(action: &dyn Action, keymap: &Keymap) -> SharedString {
    let Some(binding) = keymap.bindings_for_action(action).next() else {
        return SharedString::default();
    };
    let strokes = binding.keystrokes().iter().map(|k| {
        let m = k.modifiers();
        written(m.control, m.alt, m.shift, k.key())
    });
    strokes.collect::<Vec<_>>().join(" ").into()
}

fn written(control: bool, alt: bool, shift: bool, key: &str) -> String {
    let held = [(control, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+")];
    let mut out: String = held.iter().filter(|h| h.0).map(|h| h.1).collect();
    let mut letters = key.chars();
    out.extend(letters.next().map(|c| c.to_ascii_uppercase()));
    out.push_str(letters.as_str());
    out
}

/// Whether every word of `query` is in the command's name or keys.
fn matches(command: &Command, query: &str) -> bool {
    let text = format!("{} {}", command.name, command.keys).to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| text.contains(word))
}

/// The next row that can be run from `chosen`, down or up; the same one at the end.
fn step(rows: &[Command], chosen: usize, down: bool) -> usize {
    let can_run = |ix: &usize| rows[*ix].run.is_some();
    let next = if down {
        (chosen + 1..rows.len()).find(can_run)
    } else {
        (0..chosen.min(rows.len())).rev().find(can_run)
    };
    next.unwrap_or(chosen)
}

impl Shell {
    pub(crate) fn toggle_commands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The window shows only the move while the data folder is moved.
        if self.close_commands(cx) || self.moving.running() {
            return;
        }
        self.close_chat_menu(cx);
        self.close_queue(cx);
        let theme = self.theme;
        let field = cx.new(|cx| TextArea::new("Search commands".into(), theme, cx));
        let edited = cx.subscribe(&field, |this, _, _: &Edited, cx| {
            if let Some(commands) = &mut this.commands {
                commands.chosen = 0;
                commands.scroll.scroll_to_item(0);
                cx.notify();
            }
        });
        let window_handle = window.window_handle();
        let entered = cx.subscribe(&field, move |_, _, _: &Submitted, cx| {
            let this = cx.entity();
            // Running a command needs the window, which is busy with the key press now.
            cx.defer(move |cx| {
                let _ = window_handle.update(cx, |_, window, cx| {
                    this.update(cx, |this, cx| this.run_chosen_command(window, cx));
                });
            });
        });
        window.focus(field.read(cx).focus_handle());
        self.commands = Some(Commands {
            field,
            chosen: 0,
            scroll: ScrollHandle::new(),
            _field: [edited, entered],
        });
        cx.notify();
    }

    /// Returns whether the list was open.
    pub(crate) fn close_commands(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.commands.take().is_some();
        if open {
            self.chats.focus_composer = true;
            cx.notify();
        }
        open
    }

    pub(crate) fn set_commands_theme(&self, theme: Theme, cx: &mut Context<Self>) {
        if let Some(commands) = &self.commands {
            commands.field.update(cx, |f, cx| f.set_theme(theme, cx));
        }
    }

    /// Everything that can be done now, then the keys that work only in their place.
    fn all_commands(&self, cx: &App) -> Vec<Command> {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        let bound = |action: &dyn Action| keys_of(action, &keymap);
        let chat = self.showing_chats() && self.chats_current().is_some();
        let project = self.showing_chats() && self.open_project_id().is_some();
        let mut all = vec![Command::new(
            tr("New chat"),
            bound(&NewChat),
            |this, window, cx| {
                this.start_new_chat(window, cx);
            },
        )];
        if self.replying() {
            all.push(Command::new(tr("Stop the reply"), "Esc", |this, _, _| {
                this.stop_reply();
            }));
        }
        if self.can_undo_delete() {
            all.push(Command::new(
                tr("Bring back the deleted chat"),
                "",
                |this, _, cx| {
                    this.undo_delete(cx);
                },
            ));
        }
        if !self.chats_listed().is_empty() {
            all.push(Command::new(
                tr("Search chats"),
                bound(&FindChats),
                |this, window, cx| this.focus_chat_search(window, cx),
            ));
        }
        if project {
            all.push(Command::new(
                tr("Rename project"),
                bound(&Rename),
                |this, window, cx| this.start_project_rename(window, cx),
            ));
        } else if chat {
            all.push(Command::new(
                tr("Rename chat"),
                bound(&Rename),
                |this, window, cx| this.rename_chat(window, cx),
            ));
            if self.can_find_in_chat() {
                all.push(Command::new(
                    tr("Find in this chat"),
                    bound(&FindInChat),
                    |this, window, cx| this.find_in_chat(window, cx),
                ));
            }
            all.push(Command::new(tr("Delete chat"), "", |this, _, cx| {
                if let Some(id) = this.chats_current() {
                    this.delete_chats(&[id], cx);
                }
            }));
        }
        all.push(Command::new(tr("New project"), "", |this, window, cx| {
            this.new_project(window, cx);
        }));
        all.push(Command::new(tr("Add a model file"), "", |this, _, cx| {
            this.show_models(cx);
            this.pick_models(cx);
        }));
        if self.queue_shown() {
            all.push(Command::new(tr("Downloads"), "", |this, window, cx| {
                this.open_queue(window, cx);
            }));
        }
        all.push(Command::new(
            tr("Chats"),
            bound(&ShowChats),
            |this, _, cx| {
                this.show_chats(cx);
            },
        ));
        all.push(Command::new(
            tr("My models"),
            bound(&ShowModels),
            |this, _, cx| {
                this.show_models(cx);
            },
        ));
        all.push(Command::new(
            tr("Discover"),
            bound(&ShowDiscover),
            |this, _, cx| {
                this.show_discover(cx);
            },
        ));
        for section in SettingsSection::all() {
            all.push(Command::new(
                &format!("{} > {}", tr("Settings"), section.name()),
                if section == SettingsSection::General {
                    bound(&OpenSettings)
                } else {
                    SharedString::default()
                },
                move |this, _, cx| this.open_settings(section, cx),
            ));
        }
        all.extend([
            Command::only_keys(tr("Send the message"), "Enter"),
            Command::only_keys(tr("Start a new line"), bound(&Newline)),
            Command::only_keys(tr("Undo typing"), bound(&Undo)),
            Command::only_keys(tr("Redo typing"), bound(&Redo)),
            Command::only_keys(tr("Copy"), bound(&Copy)),
            Command::only_keys(tr("Paste text or a picture"), bound(&Paste)),
            Command::only_keys(tr("Next match"), bound(&FindNext)),
            Command::only_keys(tr("Previous match"), bound(&FindPrevious)),
            Command::only_keys(tr("Choose several chats"), "Ctrl, Shift"),
            Command::only_keys(tr("Delete the chosen chats"), "Delete"),
            Command::only_keys(tr("Next control"), bound(&FocusNext)),
            Command::only_keys(tr("Previous control"), bound(&FocusPrevious)),
            Command::only_keys(tr("Close what is open, or stop the reply"), "Esc"),
            Command::only_keys(tr("This list"), bound(&ShowCommands)),
        ]);
        if let Some(keys) = self.shortcut_written() {
            all.push(Command::only_keys(
                tr("Bring this window up from any program"),
                keys,
            ));
        }
        all
    }

    fn matching_commands(&self, cx: &App) -> Vec<Command> {
        let Some(commands) = &self.commands else {
            return Vec::new();
        };
        let query = commands.field.read(cx).text();
        let mut all = self.all_commands(cx);
        all.retain(|c| matches(c, query));
        all
    }

    fn move_command_choice(&mut self, down: bool, cx: &mut Context<Self>) {
        let rows = self.matching_commands(cx);
        if let Some(commands) = &mut self.commands {
            commands.chosen = step(&rows, commands.chosen, down);
            commands.scroll.scroll_to_item(commands.chosen);
            cx.notify();
        }
    }

    fn run_chosen_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.commands.as_ref().map_or(0, |c| c.chosen);
        let run = self
            .matching_commands(cx)
            .get(chosen)
            .and_then(|c| c.run.clone());
        if let Some(run) = run {
            self.run_command(&run, window, cx);
        }
    }

    fn run_command(&mut self, run: &Run, window: &mut Window, cx: &mut Context<Self>) {
        self.close_commands(cx);
        // A command that opens a field gives it the keyboard; otherwise the message box has it.
        self.chats.focus_composer = false;
        window.focus(self.window_focus());
        run(self, window, cx);
        if self.window_focus().is_focused(window) {
            self.chats.focus_composer = true;
        }
        cx.notify();
    }

    /// The list over the window, while it is open.
    pub(crate) fn commands_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let open = self.commands.as_ref()?;
        let rows = self.matching_commands(cx);
        let first_keys = rows.iter().position(|c| c.run.is_none());
        let list = if rows.is_empty() {
            div()
                .px(px(8.))
                .py(px(6.))
                .child(secondary(&t, tr("No command matches.")))
                .into_any_element()
        } else {
            div()
                .id("command-rows")
                .max_h(px(ROW * 13.))
                .overflow_y_scroll()
                .track_scroll(&open.scroll)
                .flex()
                .flex_col()
                .children(rows.into_iter().enumerate().map(|(ix, command)| {
                    let row = self.command_row(ix, command, ix == open.chosen, &t, cx);
                    div()
                        .when(first_keys == Some(ix), |d| {
                            d.child(heading(&t, tr("Other keys")).px(px(8.)))
                        })
                        .child(row)
                }))
                .into_any_element()
        };
        let panel = floating(
            div()
                .w(px(520.))
                .max_w_full()
                .p(px(6.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .bg(t.panel)
                .border_1()
                .border_color(t.divider)
                .occlude()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.close_commands(cx);
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .px(px(8.))
                        .py(px(6.))
                        .line_height(px(22.))
                        .border_b_1()
                        .border_color(t.divider)
                        .capture_action(cx.listener(|this, _: &Up, _, cx| {
                            this.move_command_choice(false, cx);
                            cx.stop_propagation();
                        }))
                        .capture_action(cx.listener(|this, _: &Down, _, cx| {
                            this.move_command_choice(true, cx);
                            cx.stop_propagation();
                        }))
                        .child(open.field.clone()),
                )
                .child(list),
            &t,
        );
        Some(
            deferred(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .flex()
                    .flex_col()
                    .items_center()
                    .pt(px(72.))
                    .px(px(16.))
                    .child(crate::motion::menu_in(panel)),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    fn command_row(
        &self,
        ix: usize,
        command: Command,
        chosen: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hover = t.hover;
        let row = div()
            .id(("command", ix))
            .min_h(px(ROW))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(px(6.))
            .text_size(px(13.))
            .child(div().flex_1().min_w_0().child(command.name))
            .child(
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(t.text_muted)
                    .child(command.keys),
            );
        match command.run {
            Some(run) => row
                .cursor_pointer()
                .map(|d| {
                    if chosen {
                        d.bg(t.selected)
                    } else {
                        d.hover(move |s| s.bg(hover))
                    }
                })
                .on_click(
                    cx.listener(move |this, _, window, cx| this.run_command(&run, window, cx)),
                )
                .into_any_element(),
            None => row.text_color(t.text_muted).into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(name: &'static str, keys: &'static str, runs: bool) -> Command {
        if runs {
            Command::new(name, keys, |_, _, _| {})
        } else {
            Command::only_keys(name, keys)
        }
    }

    #[test]
    fn every_word_must_match_in_any_case_and_order() {
        let c = command("Удалить чат", "Ctrl+Shift+D", true);
        for query in ["", "  ", "чат уда", "УДАЛИТЬ", "ctrl+shift", "чат ctrl"] {
            assert!(matches(&c, query), "{query}");
        }
        assert!(!matches(&c, "чат новый"));
    }

    #[test]
    fn the_choice_skips_what_cannot_be_run_and_stops_at_the_ends() {
        let rows = [
            command("a", "", true),
            command("keys", "", false),
            command("b", "", true),
            command("more keys", "", false),
        ];
        assert_eq!(step(&rows, 0, true), 2);
        assert_eq!(step(&rows, 2, true), 2);
        assert_eq!(step(&rows, 2, false), 0);
        assert_eq!(step(&rows, 0, false), 0);
        // The list may have shrunk under the choice.
        assert_eq!(step(&rows[..1], 5, false), 0);
        assert_eq!(step(&[], 0, true), 0);
    }

    #[test]
    fn keys_are_written_as_on_the_keyboard() {
        assert_eq!(written(true, false, false, "n"), "Ctrl+N");
        assert_eq!(written(false, false, true, "enter"), "Shift+Enter");
        assert_eq!(written(true, true, false, "f12"), "Ctrl+Alt+F12");
        assert_eq!(written(true, false, false, ","), "Ctrl+,");
    }

    #[test]
    fn the_keys_shown_are_the_ones_bound() {
        let keymap = Keymap::new(crate::bindings());
        let shown: [(&dyn Action, &str); 8] = [
            (&NewChat, "Ctrl+N"),
            (&FindChats, "Ctrl+K"),
            (&Rename, "F2"),
            (&ShowCommands, "F1"),
            (&OpenSettings, "Ctrl+,"),
            (&Newline, "Shift+Enter"),
            (&Undo, "Ctrl+Z"),
            (&FocusPrevious, "Shift+Tab"),
        ];
        for (action, keys) in shown {
            assert_eq!(keys_of(action, &keymap), keys);
        }
    }
}
