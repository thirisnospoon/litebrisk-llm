//! A multi-line text field: it wraps to its width, grows up to a few lines, then scrolls.
//! Typing goes through the system's input method, so composed scripts work as well as plain
//! keys.

mod edit;
mod history;

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, Font, GlobalElementId, Hsla,
    InteractiveElement, IntoElement, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Style, Styled, TextAlign, TextRun, UTF16Selection, UnderlineStyle,
    Window, WrappedLine, actions, div, fill, point, px, relative, size,
};

use self::history::{By, History};
use crate::motion::Caret;
use crate::text::tr;
use crate::theme::Theme;

actions!(
    text_area,
    [
        Backspace,
        DeleteWordLeft,
        Delete,
        Left,
        Right,
        Up,
        Down,
        WordLeft,
        WordRight,
        Home,
        End,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectWordLeft,
        SelectWordRight,
        SelectHome,
        SelectEnd,
        SelectAll,
        Newline,
        Submit,
        Paste,
        Cut,
        Copy,
        Undo,
        Redo,
    ]
);

const CONTEXT: &str = "TextArea";
/// Far more than any context window holds; the bound keeps a stray paste from stalling the
/// window while it is laid out.
const MAX_TEXT: usize = 256 * 1024;
const VISIBLE_LINES: f32 = 8.;

pub(crate) fn bindings() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    vec![
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("shift-backspace", Backspace, c),
        KeyBinding::new("ctrl-backspace", DeleteWordLeft, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("down", Down, c),
        KeyBinding::new("ctrl-left", WordLeft, c),
        KeyBinding::new("ctrl-right", WordRight, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("shift-up", SelectUp, c),
        KeyBinding::new("shift-down", SelectDown, c),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, c),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, c),
        KeyBinding::new("shift-home", SelectHome, c),
        KeyBinding::new("shift-end", SelectEnd, c),
        KeyBinding::new("ctrl-a", SelectAll, c),
        KeyBinding::new("shift-enter", Newline, c),
        KeyBinding::new("enter", Submit, c),
        KeyBinding::new("ctrl-v", Paste, c),
        KeyBinding::new("shift-insert", Paste, c),
        KeyBinding::new("ctrl-x", Cut, c),
        KeyBinding::new("ctrl-c", Copy, c),
        KeyBinding::new("ctrl-insert", Copy, c),
        KeyBinding::new("ctrl-z", Undo, c),
        KeyBinding::new("ctrl-y", Redo, c),
        KeyBinding::new("ctrl-shift-z", Redo, c),
    ]
}

/// Enter was pressed with no composition in progress.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Submitted;

/// The text changed by typing, pasting, cutting or a finished composition.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Edited;

/// Paste found an image and no text on the clipboard: its bytes, PNG, JPEG or GIF.
#[derive(Debug, Clone)]
pub(crate) struct PastedImage(pub(crate) Vec<u8>);

pub(crate) struct TextArea {
    focus: FocusHandle,
    text: String,
    placeholder: SharedString,
    selection: Range<usize>,
    /// The cursor is at the start of the selection.
    reversed: bool,
    /// Text the input method is still composing.
    marked: Option<Range<usize>>,
    history: History,
    selecting: bool,
    /// The column kept across consecutive up and down moves.
    goal_x: Option<Pixels>,
    /// The last layout painted, for the mouse and the input method.
    painted: Option<(Shaped, Bounds<Pixels>)>,
    scroll: ScrollHandle,
    /// Scroll the cursor into view at the next paint.
    reveal: bool,
    caret: Caret,
    theme: Theme,
}

impl EventEmitter<Submitted> for TextArea {}
impl EventEmitter<Edited> for TextArea {}
impl EventEmitter<PastedImage> for TextArea {}

impl TextArea {
    pub(crate) fn new(placeholder: SharedString, theme: Theme, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: String::new(),
            placeholder,
            selection: 0..0,
            reversed: false,
            marked: None,
            history: History::default(),
            selecting: false,
            goal_x: None,
            painted: None,
            scroll: ScrollHandle::new(),
            reveal: false,
            caret: Caret::default(),
            theme,
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// Selects the whole text, so that typing replaces it.
    pub(crate) fn select_everything(&mut self, cx: &mut Context<Self>) {
        self.select_all(&SelectAll, cx);
    }

    pub(crate) fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text = edit::clip(&edit::normalize(text), MAX_TEXT).to_owned();
        // What was sent, or a key that was saved, does not come back with Ctrl+Z.
        self.history.clear();
        self.selection = self.text.len()..self.text.len();
        self.reversed = false;
        self.marked = None;
        self.goal_x = None;
        self.reveal = true;
        cx.notify();
    }

    pub(crate) fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    fn cursor(&self) -> usize {
        if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selection = offset..offset;
        self.reversed = false;
        self.goal_x = None;
        self.reveal = true;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.reversed {
            self.selection.start = offset;
        } else {
            self.selection.end = offset;
        }
        if self.selection.end < self.selection.start {
            self.reversed = !self.reversed;
            self.selection = self.selection.end..self.selection.start;
        }
        self.goal_x = None;
        self.reveal = true;
        cx.notify();
    }

    /// The offset one visual line above or below the cursor, keeping the column.
    fn vertical(&mut self, down: bool) -> usize {
        let cursor = self.cursor();
        let Some((shaped, _)) = &self.painted else {
            return if down { self.text.len() } else { 0 };
        };
        let at = shaped.position(cursor);
        let x = *self.goal_x.get_or_insert(at.x);
        let y = if down {
            at.y + shaped.line_height * 1.5
        } else {
            at.y - shaped.line_height * 0.5
        };
        if y < px(0.) {
            0
        } else if y >= shaped.height {
            self.text.len()
        } else {
            shaped.index_at(point(x, y))
        }
    }

    fn vertical_move(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
        let goal = self.goal_x;
        let target = self.vertical(down);
        let kept = self.goal_x;
        if extend {
            self.select_to(target, cx);
        } else if !down && !self.selection.is_empty() {
            self.move_to(self.selection.start, cx);
            return;
        } else if down && !self.selection.is_empty() {
            self.move_to(self.selection.end, cx);
            return;
        } else {
            self.move_to(target, cx);
        }
        self.goal_x = kept.or(goal);
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            self.move_to(edit::previous_grapheme(&self.text, self.cursor()), cx);
        } else {
            self.move_to(self.selection.start, cx);
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            self.move_to(edit::next_grapheme(&self.text, self.cursor()), cx);
        } else {
            self.move_to(self.selection.end, cx);
        }
    }

    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical_move(false, false, cx);
    }

    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical_move(true, false, cx);
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(edit::previous_word(&self.text, self.cursor()), cx);
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(edit::next_word(&self.text, self.cursor()), cx);
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(edit::line_start(&self.text, self.cursor()), cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(edit::line_end(&self.text, self.cursor()), cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(edit::previous_grapheme(&self.text, self.cursor()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(edit::next_grapheme(&self.text, self.cursor()), cx);
    }

    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical_move(false, true, cx);
    }

    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical_move(true, true, cx);
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(edit::previous_word(&self.text, self.cursor()), cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(edit::next_word(&self.text, self.cursor()), cx);
    }

    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(edit::line_start(&self.text, self.cursor()), cx);
    }

    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(edit::line_end(&self.text, self.cursor()), cx);
    }

    fn select_all_action(&mut self, action: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.select_all(action, cx);
    }

    fn select_all(&mut self, _: &SelectAll, cx: &mut Context<Self>) {
        self.selection = 0..self.text.len();
        self.reversed = false;
        cx.notify();
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            self.select_to(edit::previous_grapheme(&self.text, self.cursor()), cx);
        }
        self.insert("", window, cx);
    }

    fn delete_word_left(
        &mut self,
        _: &DeleteWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selection.is_empty() {
            self.select_to(edit::previous_word(&self.text, self.cursor()), cx);
        }
        self.insert("", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            self.select_to(edit::next_grapheme(&self.text, self.cursor()), cx);
        }
        self.insert("", window, cx);
    }

    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        self.insert("\n", window, cx);
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_none() {
            cx.emit(Submitted);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        if let Some(text) = item.text() {
            self.insert(&text, window, cx);
        } else if let Some(image) = item.entries().iter().find_map(|entry| match entry {
            gpui::ClipboardEntry::Image(image) => Some(image.bytes().to_vec()),
            gpui::ClipboardEntry::String(_) => None,
        }) {
            cx.emit(PastedImage(image));
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.text[self.selection.clone()].to_owned(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            self.copy(&Copy, window, cx);
            self.insert("", window, cx);
        }
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.step(History::undo, cx);
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        self.step(History::redo, cx);
    }

    fn step(
        &mut self,
        step: fn(&mut History, &mut String) -> Option<usize>,
        cx: &mut Context<Self>,
    ) {
        // The input method still holds the text it is composing.
        if self.marked.is_some() {
            return;
        }
        if let Some(cursor) = step(&mut self.history, &mut self.text) {
            self.move_to(cursor, cx);
            cx.emit(Edited);
        }
    }

    fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_text_in_range(None, text, window, cx);
    }

    /// Replaces `range` with `new`, within the length limit; returns where the new text is.
    fn splice(&mut self, range: Range<usize>, new: &str, by: By) -> Range<usize> {
        let new = edit::normalize(new);
        let room = MAX_TEXT.saturating_sub(self.text.len() - range.len());
        let new = edit::clip(&new, room);
        self.history
            .record(range.start, &self.text[range.clone()], new, by);
        self.text.replace_range(range.clone(), new);
        self.goal_x = None;
        self.reveal = true;
        range.start..range.start + new.len()
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus);
        self.selecting = true;
        let at = self.index_for_mouse(event.position);
        if event.modifiers.shift {
            self.select_to(at, cx);
        } else if event.click_count == 2 {
            let start = edit::previous_word(&self.text, edit::next_grapheme(&self.text, at));
            self.selection = start..edit::next_word(&self.text, start);
            self.reversed = false;
            cx.notify();
        } else {
            self.move_to(at, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && event.dragging() {
            self.select_to(self.index_for_mouse(event.position), cx);
        }
    }

    fn index_for_mouse(&self, position: Point<Pixels>) -> usize {
        match &self.painted {
            Some((shaped, bounds)) => shaped
                .index_at(position - bounds.origin)
                .min(self.text.len()),
            None => self.text.len(),
        }
    }
}

impl EntityInputHandler for TextArea {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = edit::range_from_utf16(&self.text, &range);
        actual.replace(edit::range_to_utf16(&self.text, &range));
        Some(self.text[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: edit::range_to_utf16(&self.text, &self.selection),
            reversed: self.reversed,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked
            .as_ref()
            .map(|r| edit::range_to_utf16(&self.text, r))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|r| edit::range_from_utf16(&self.text, &r))
            .or(self.marked.clone())
            .unwrap_or(self.selection.clone());
        let by = if self.marked.is_some() {
            By::Recomposing
        } else {
            By::Hand
        };
        let inserted = self.splice(range, new, by);
        self.selection = inserted.end..inserted.end;
        self.reversed = false;
        self.marked = None;
        cx.emit(Edited);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|r| edit::range_from_utf16(&self.text, &r))
            .or(self.marked.clone())
            .unwrap_or(self.selection.clone());
        let by = if self.marked.is_some() {
            By::Recomposing
        } else {
            By::Composing
        };
        let inserted = self.splice(range, new, by);
        self.marked = (!inserted.is_empty()).then(|| inserted.clone());
        // The selection the input method gives is within the new text.
        let marked_text = &self.text[inserted.clone()];
        self.selection = match selected {
            Some(r) => {
                let r = edit::range_from_utf16(marked_text, &r);
                inserted.start + r.start..inserted.start + r.end
            }
            None => inserted.end..inserted.end,
        };
        self.reversed = false;
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (shaped, bounds) = self.painted.as_ref()?;
        let range = edit::range_from_utf16(&self.text, &range);
        let start = shaped.position(range.start);
        let end = shaped.position(range.end);
        Some(Bounds::from_corners(
            bounds.origin + start,
            bounds.origin + point(end.x.max(start.x + px(1.)), end.y + shaped.line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (shaped, bounds) = self.painted.as_ref()?;
        let index = shaped.index_at(at - bounds.origin).min(self.text.len());
        Some(edit::to_utf16(&self.text, index))
    }
}

impl Render for TextArea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line_height = window.line_height();
        div()
            .id("text-area")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .tab_index(0)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::select_all_action))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .w_full()
            // Not a block, and neither is what holds a field: taffy lays out the inside of a
            // block again when it only measures it, and the text keeps the width of that try,
            // one long line.
            .flex()
            .flex_col()
            .max_h(line_height * VISIBLE_LINES)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(TextAreaElement { area: cx.entity() })
    }
}

/// The text laid out for one width.
#[derive(Debug)]
struct Shaped {
    /// One per paragraph (text between line breaks), each wrapped to the width.
    lines: Vec<WrappedLine>,
    /// Where each paragraph starts in the text.
    starts: Vec<usize>,
    /// Where each paragraph starts on screen.
    tops: Vec<Pixels>,
    height: Pixels,
    line_height: Pixels,
    /// The placeholder is shown; every position is the start of the empty text.
    placeholder: bool,
}

impl Shaped {
    fn shape(
        text: &str,
        placeholder: &SharedString,
        colors: (Hsla, Hsla),
        marked: Option<Range<usize>>,
        width: Option<Pixels>,
        look: &(Font, Pixels, Pixels),
        window: &mut Window,
    ) -> Self {
        let (font, font_size, line_height) = look.clone();
        let is_placeholder = text.is_empty();
        let shown: SharedString = if is_placeholder {
            placeholder.clone()
        } else {
            SharedString::from(text.to_owned())
        };
        let run = TextRun {
            len: shown.len(),
            font,
            color: if is_placeholder { colors.1 } else { colors.0 },
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match marked.filter(|m| !is_placeholder && m.end <= shown.len()) {
            Some(m) => vec![
                TextRun {
                    len: m.start,
                    ..run.clone()
                },
                TextRun {
                    len: m.len(),
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: shown.len() - m.end,
                    ..run
                },
            ],
            None => vec![run],
        };
        let lines: Vec<WrappedLine> = window
            .text_system()
            .shape_text(shown, font_size, &runs, width, None)
            .map(|lines| lines.into_iter().collect())
            .unwrap_or_default();
        let (mut starts, mut tops) = (
            Vec::with_capacity(lines.len()),
            Vec::with_capacity(lines.len()),
        );
        let (mut start, mut top) = (0, px(0.));
        for line in &lines {
            starts.push(start);
            tops.push(top);
            start += line.len() + 1;
            top += line.size(line_height).height;
        }
        if lines.is_empty() {
            starts.push(0);
            tops.push(px(0.));
        }
        Self {
            height: top.max(line_height),
            lines,
            starts,
            tops,
            line_height,
            placeholder: is_placeholder,
        }
    }

    fn paragraph(&self, offset: usize) -> usize {
        self.starts
            .partition_point(|s| *s <= offset)
            .saturating_sub(1)
    }

    fn position(&self, offset: usize) -> Point<Pixels> {
        if self.placeholder || self.lines.is_empty() {
            return point(px(0.), px(0.));
        }
        let i = self.paragraph(offset);
        let local = offset - self.starts[i];
        let at = self.lines[i]
            .position_for_index(local, self.line_height)
            .unwrap_or_default();
        point(at.x, self.tops[i] + at.y)
    }

    fn index_at(&self, at: Point<Pixels>) -> usize {
        if self.placeholder || self.lines.is_empty() {
            return 0;
        }
        let i = self.tops.partition_point(|t| *t <= at.y).saturating_sub(1);
        let line = &self.lines[i];
        let rows = line.wrap_boundaries().len() + 1;
        // Below the last row of a paragraph counts as its last row.
        let y = (at.y - self.tops[i])
            .max(px(0.))
            .min(self.line_height * (rows as f32 - 0.5));
        let local =
            match line.closest_index_for_position(point(at.x.max(px(0.)), y), self.line_height) {
                Ok(i) | Err(i) => i,
            };
        self.starts[i] + local.min(line.len())
    }

    fn row(&self, y: Pixels) -> usize {
        (y / self.line_height).round() as usize
    }
}

struct TextAreaElement {
    area: Entity<TextArea>,
}

impl IntoElement for TextAreaElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for TextAreaElement {
    type RequestLayoutState = Rc<RefCell<Option<Shaped>>>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let area = self.area.read(cx);
        let text = area.text.clone();
        // The language may have changed since the field was made.
        let placeholder = SharedString::from(tr(&area.placeholder).to_owned());
        let colors = (area.theme.text, area.theme.text_muted);
        let marked = area.marked.clone();
        // The measuring below runs outside the field, where the text has the window's style.
        let style = window.text_style();
        let look = (
            style.font(),
            style.font_size.to_pixels(window.rem_size()),
            window.line_height(),
        );
        let shaped = Rc::new(RefCell::new(None));
        let kept = shaped.clone();
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.flex_shrink = 0.;
        let layout = window.request_measured_layout(style, move |known, available, window, _| {
            let mut kept = kept.borrow_mut();
            let width = known.width.or(match available.width {
                gpui::AvailableSpace::Definite(w) => Some(w),
                _ => None,
            });
            let laid = Shaped::shape(
                &text,
                &placeholder,
                colors,
                marked.clone(),
                width,
                &look,
                window,
            );
            // Asked for its natural size, the text gives its widest line.
            let natural = laid
                .lines
                .iter()
                .map(|l| l.width())
                .fold(px(0.), Pixels::max);
            let size = size(width.unwrap_or(natural), laid.height);
            // The layout tries sizes, and the last one it asks about is not always the one it
            // takes: a try without a width does not replace one with a width.
            if width.is_some() || kept.is_none() {
                *kept = Some(laid);
            }
            size
        });
        (layout, shaped)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        shaped: &mut Self::RequestLayoutState,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(shaped) = shaped.borrow_mut().take() else {
            return;
        };
        let area = self.area.read(cx);
        let focus = area.focus.clone();
        let (selection, cursor, theme) = (area.selection.clone(), area.cursor(), area.theme);
        let (scroll, reveal) = (area.scroll.clone(), area.reveal);
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.area.clone()),
            cx,
        );
        let lh = shaped.line_height;

        if !selection.is_empty() && !shaped.placeholder {
            for (i, line) in shaped.lines.iter().enumerate() {
                let start = shaped.starts[i];
                let end = start + line.len();
                if selection.end < start || selection.start > end {
                    continue;
                }
                let a = shaped.position(selection.start.max(start));
                let b = shaped.position(selection.end.min(end));
                // The line break itself is selected: show a sliver past the text.
                let past_end = if selection.end > end { px(6.) } else { px(0.) };
                for row in shaped.row(a.y)..=shaped.row(b.y) {
                    let y = lh * row as f32;
                    let x0 = if row == shaped.row(a.y) { a.x } else { px(0.) };
                    let x1 = if row == shaped.row(b.y) {
                        b.x + past_end
                    } else {
                        bounds.size.width
                    };
                    if x1 > x0 {
                        window.paint_quad(fill(
                            Bounds::from_corners(
                                bounds.origin + point(x0, y),
                                bounds.origin + point(x1, y + lh),
                            ),
                            theme.selected,
                        ));
                    }
                }
            }
        }
        for (line, top) in shaped.lines.iter().zip(&shaped.tops) {
            let _ = line.paint(
                bounds.origin + point(px(0.), *top),
                lh,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        let at = shaped.position(cursor);
        // As everywhere in Windows, only the window in front has a cursor.
        if focus.is_focused(window) && window.is_window_active() {
            let (at, alpha) = self.area.update(cx, |area, cx| {
                let key = (cursor, area.text.len());
                area.caret.look(key, at, window, cx)
            });
            window.paint_quad(fill(
                Bounds::new(bounds.origin + at, size(px(1.5), lh)),
                theme.text.opacity(alpha),
            ));
        } else {
            self.area.update(cx, |area, _| area.caret.hide());
        }

        if reveal {
            let view = scroll.bounds();
            let (top, bottom) = (bounds.top() + at.y, bounds.top() + at.y + lh);
            let mut offset = scroll.offset();
            if top < view.top() {
                offset.y += view.top() - top;
            } else if bottom > view.bottom() {
                offset.y -= bottom - view.bottom();
            }
            if offset != scroll.offset() {
                scroll.set_offset(offset);
                window.refresh();
            }
        }
        self.area.update(cx, |area, _| {
            area.reveal = false;
            area.painted = Some((shaped, bounds));
        });
    }
}
