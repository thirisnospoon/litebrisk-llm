//! Drawing a reply's Markdown. The text comes from the model, so nothing in it acts: links
//! are shown, not followed, and images are shown by their description, not fetched.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ClickEvent, Div, Element, ElementId, FontStyle,
    FontWeight, GlobalElementId, HighlightStyle, InteractiveElement, IntoElement, LayoutId,
    ParentElement, Pixels, SharedString, StrikethroughStyle, Styled, StyledText, UnderlineStyle,
    Window, div, point, prelude::FluentBuilder, px, size,
};
use markdown::{Align, Block, BlockKind, Item, Piece, Rich, Style};

use crate::text::tr;
use crate::theme::Theme;
use crate::widgets::text_button;

pub(crate) const MONO_FONT: &str = "Cascadia Mono";

/// Lines of code drawn as one strip.
const CODE_STRIP: usize = 32;

/// Heights kept at most; past it they are measured again.
const HEIGHTS_CAP: usize = 20_000;

/// Which part of a block a strip draws.
#[derive(Clone, Debug, PartialEq, Hash)]
enum Part {
    Whole,
    ListItem(usize),
    CodeHead,
    /// Whole lines of the code, by byte range, and whether they are its first and last.
    CodeLines(Range<usize>, bool, bool),
    TableHead {
        last: bool,
    },
    TableRow {
        row: usize,
        last: bool,
    },
}

/// A piece of a reply that is measured and drawn on its own, so a long reply costs only what
/// is on screen: a list item, a table row, some lines of code, or a whole short block.
#[derive(Clone, Debug)]
pub(crate) struct Strip {
    block: Arc<Block>,
    part: Part,
    /// The space above it.
    gap: Pixels,
    /// What decides its height, at a given width.
    hash: u64,
}

impl Strip {
    fn new(block: &Arc<Block>, part: Part, gap: f32) -> Self {
        let mut hasher = DefaultHasher::new();
        part.hash(&mut hasher);
        match (&block.kind, &part) {
            (BlockKind::List { start, items }, Part::ListItem(n)) => {
                (start, items.get(*n)).hash(&mut hasher);
            }
            (BlockKind::Code { lang, .. }, Part::CodeHead) => lang.hash(&mut hasher),
            (BlockKind::Code { text, .. }, Part::CodeLines(range, ..)) => {
                text.get(range.clone()).hash(&mut hasher);
            }
            (BlockKind::Table { head, .. }, Part::TableHead { .. }) => head.hash(&mut hasher),
            (BlockKind::Table { rows, .. }, Part::TableRow { row, .. }) => {
                rows.get(*row).hash(&mut hasher);
            }
            (kind, _) => kind.hash(&mut hasher),
        }
        Strip {
            block: block.clone(),
            part,
            gap: px(gap),
            hash: hasher.finish(),
        }
    }

    fn draw(&self, t: &Theme) -> AnyElement {
        match (&self.block.kind, &self.part) {
            (BlockKind::List { start, items }, Part::ListItem(n)) => items
                .get(*n)
                .map(|item| list_item(*start, *n, item, t, 0).into_any_element()),
            (BlockKind::Code { lang, text, .. }, Part::CodeHead) => {
                Some(code_head(lang, text, t).into_any_element())
            }
            (BlockKind::Code { text, tokens, .. }, Part::CodeLines(range, first, last)) => {
                Some(code_lines(text, tokens, range.clone(), *first, *last, t).into_any_element())
            }
            (BlockKind::Table { aligns, head, .. }, Part::TableHead { last }) => {
                Some(table_row(aligns, head, true, *last, t).into_any_element())
            }
            (BlockKind::Table { aligns, rows, .. }, Part::TableRow { row, last }) => rows
                .get(*row)
                .map(|cells| table_row(aligns, cells, false, *last, t).into_any_element()),
            _ => None,
        }
        .unwrap_or_else(|| block(&self.block, t, 0))
    }
}

/// `blocks` cut into the strips they are drawn as, top to bottom.
pub(crate) fn strips<'a>(blocks: impl Iterator<Item = &'a Arc<Block>>) -> Rc<[Strip]> {
    let mut out: Vec<Strip> = Vec::new();
    for block in blocks {
        let above = if out.is_empty() { 0. } else { 10. };
        match &block.kind {
            BlockKind::List { items, .. } => {
                out.extend((0..items.len()).map(|n| {
                    Strip::new(block, Part::ListItem(n), if n == 0 { above } else { 4. })
                }));
            }
            BlockKind::Code { text, .. } => {
                out.push(Strip::new(block, Part::CodeHead, above));
                let ranges = line_ranges(text, CODE_STRIP);
                let count = ranges.len();
                out.extend(ranges.into_iter().enumerate().map(|(i, range)| {
                    Strip::new(block, Part::CodeLines(range, i == 0, i + 1 == count), 0.)
                }));
            }
            BlockKind::Table { rows, .. } => {
                let last = rows.is_empty();
                out.push(Strip::new(block, Part::TableHead { last }, above));
                out.extend((0..rows.len()).map(|row| {
                    let last = row + 1 == rows.len();
                    Strip::new(block, Part::TableRow { row, last }, 0.)
                }));
            }
            _ => out.push(Strip::new(block, Part::Whole, above)),
        }
    }
    out.into()
}

/// `text` in runs of `lines` lines, each without the line break that ends it. At least one.
fn line_ranges(text: &str, lines: usize) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for (n, (at, _)) in text.match_indices('\n').enumerate() {
        if (n + 1) % lines == 0 {
            out.push(start..at);
            start = at + 1;
        }
    }
    out.push(start..text.len());
    out
}

/// The heights of strips already measured, at one width and scale.
#[derive(Debug, Default)]
pub(crate) struct Heights {
    width: Pixels,
    scale: f32,
    known: HashMap<u64, Pixels>,
}

/// One reply, `width` wide. Its height comes from the heights of its strips, each measured
/// once; only the strips inside the visible area are laid out and drawn. `id` keeps element
/// ids apart between replies.
pub(crate) struct ReplyText {
    pub(crate) id: u64,
    pub(crate) strips: Rc<[Strip]>,
    pub(crate) width: Pixels,
    pub(crate) heights: Rc<RefCell<Heights>>,
    pub(crate) theme: Theme,
}

impl ReplyText {
    fn strip(&self, ix: usize) -> AnyElement {
        div()
            .id(ix)
            .w_full()
            .child(self.strips[ix].draw(&self.theme))
            .into_any_element()
    }

    fn space(&self) -> gpui::Size<AvailableSpace> {
        size(
            AvailableSpace::Definite(self.width),
            AvailableSpace::MinContent,
        )
    }

    fn height(&self, ix: usize, window: &mut Window, cx: &mut App) -> Pixels {
        let hash = self.strips[ix].hash;
        if let Some(height) = self.heights.borrow().known.get(&hash) {
            return *height;
        }
        let height = self
            .strip(ix)
            .layout_as_root(self.space(), window, cx)
            .height;
        self.heights.borrow_mut().known.insert(hash, height);
        height
    }
}

impl IntoElement for ReplyText {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for ReplyText {
    /// The height of each strip.
    type RequestLayoutState = Vec<Pixels>;
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        Some(("reply", self.id).into())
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
        {
            let mut heights = self.heights.borrow_mut();
            let scale = window.scale_factor();
            if heights.width != self.width
                || heights.scale != scale
                || heights.known.len() > HEIGHTS_CAP
            {
                *heights = Heights {
                    width: self.width,
                    scale,
                    known: HashMap::new(),
                };
            }
        }
        let heights: Vec<Pixels> = (0..self.strips.len())
            .map(|ix| self.height(ix, window, cx))
            .collect();
        let total = self
            .strips
            .iter()
            .zip(&heights)
            .fold(px(0.), |sum, (strip, height)| sum + strip.gap + *height);
        let mut style = gpui::Style {
            flex_shrink: 0.,
            ..Default::default()
        };
        style.size.width = self.width.into();
        style.size.height = total.into();
        (window.request_layout(style, None, cx), heights)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        heights: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let visible = window.content_mask().bounds;
        let mut shown = Vec::new();
        let mut top = bounds.top();
        for (ix, height) in heights.iter().enumerate() {
            top += self.strips[ix].gap;
            let bottom = top + *height;
            if top >= visible.bottom() {
                break;
            }
            if bottom > visible.top() {
                let mut strip = self.strip(ix);
                strip.prepaint_as_root(point(bounds.left(), top), self.space(), window, cx);
                shown.push(strip);
            }
            top = bottom;
        }
        shown
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        shown: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for strip in shown {
            strip.paint(window, cx);
        }
    }
}

/// Blocks inside another one, each under its own id.
fn nested(blocks: &[Block], t: &Theme, depth: usize) -> impl Iterator<Item = AnyElement> {
    blocks.iter().enumerate().map(move |(i, b)| {
        div()
            .id(i)
            .w_full()
            .child(block(b, t, depth + 1))
            .into_any_element()
    })
}

fn block(b: &Block, t: &Theme, depth: usize) -> AnyElement {
    match &b.kind {
        BlockKind::Heading { level, text, .. } => {
            let size = match level {
                1 => 20.,
                2 => 18.,
                3 => 16.,
                _ => 14.,
            };
            div()
                .pt(px(4.))
                .text_size(px(size))
                .font_weight(FontWeight::SEMIBOLD)
                .child(rich(text, t))
                .into_any_element()
        }
        BlockKind::Paragraph(pieces) => div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .children(pieces.iter().map(|p| {
                match p {
                    Piece::Text(r) => rich(r, t).into_any_element(),
                    Piece::Image(image) => div()
                        .text_color(t.text_muted)
                        .child(SharedString::from(tr!(
                            "[image: {name}]",
                            name = if image.alt.is_empty() {
                                &image.src
                            } else {
                                &image.alt
                            }
                        )))
                        .into_any_element(),
                }
            }))
            .into_any_element(),
        BlockKind::List { start, items } => div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .children(
                items
                    .iter()
                    .enumerate()
                    .map(|(n, item)| list_item(*start, n, item, t, depth)),
            )
            .into_any_element(),
        BlockKind::Quote(inner) => div()
            .pl(px(12.))
            .border_l_2()
            .border_color(t.divider)
            .text_color(t.text_muted)
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(nested(inner, t, depth))
            .into_any_element(),
        BlockKind::Code { lang, text, tokens } => div()
            .child(code_head(lang, text, t))
            .child(code_lines(text, tokens, 0..text.len(), true, true, t))
            .into_any_element(),
        BlockKind::Table { aligns, head, rows } => div()
            .child(table_row(aligns, head, true, rows.is_empty(), t))
            .children(
                rows.iter()
                    .enumerate()
                    .map(|(i, row)| table_row(aligns, row, false, i + 1 == rows.len(), t)),
            )
            .into_any_element(),
        BlockKind::Rule => div().my(px(4.)).h(px(1.)).bg(t.divider).into_any_element(),
    }
}

fn list_item(
    start: Option<u64>,
    n: usize,
    item: &Item,
    t: &Theme,
    depth: usize,
) -> impl IntoElement {
    let marker: SharedString = match (item.task, start) {
        (Some(true), _) => "\u{2611}".into(),
        (Some(false), _) => "\u{2610}".into(),
        (None, Some(first)) => format!("{}.", first.saturating_add(n as u64)).into(),
        (None, None) => "\u{2022}".into(),
    };
    div()
        .id(n)
        .flex()
        .gap(px(8.))
        .child(
            div()
                .flex_none()
                .min_w(px(16.))
                .text_color(t.text_muted)
                .child(marker),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(nested(&item.blocks, t, depth)),
        )
}

/// The bar above a code block: its language and the Copy button.
fn code_head(lang: &str, text: &str, t: &Theme) -> Div {
    let copied = SharedString::from(text.to_owned());
    let label: SharedString = if lang.is_empty() {
        tr("Code").into()
    } else {
        lang.to_owned().into()
    };
    div()
        .rounded_t(px(8.))
        .border_1()
        .border_color(t.divider)
        .bg(t.panel)
        .flex()
        .items_center()
        .justify_between()
        .pl(px(12.))
        .pr(px(4.))
        .py(px(2.))
        .text_size(px(12.))
        .text_color(t.text_muted)
        .child(label)
        .child(text_button(
            "code-copy",
            Some("copy"),
            tr("Copy"),
            t,
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(copied.to_string()))
            },
        ))
}

/// The lines of code in `range`, under the bar or under the lines before them.
fn code_lines(
    text: &str,
    tokens: &[markdown::Token],
    range: Range<usize>,
    first: bool,
    last: bool,
    t: &Theme,
) -> Div {
    let shown = text.get(range.clone()).unwrap_or_default();
    let from = tokens.partition_point(|token| token.range.end <= range.start);
    let colors = tokens[from..]
        .iter()
        .take_while(|token| token.range.start < range.end)
        .filter_map(|token| {
            let (color, italic) = match token.kind {
                markdown::TokenKind::Keyword => (t.code_keyword, false),
                markdown::TokenKind::String => (t.code_string, false),
                markdown::TokenKind::Comment => (t.code_comment, true),
                markdown::TokenKind::Number => (t.code_number, false),
            };
            // A comment may span strips: each colors its own part.
            let start = token.range.start.max(range.start) - range.start;
            let end = token.range.end.min(range.end) - range.start;
            // The lexer keeps to character boundaries; checked so a slip cannot take the
            // drawing down.
            (start < end && shown.is_char_boundary(start) && shown.is_char_boundary(end)).then(
                || {
                    (
                        start..end,
                        HighlightStyle {
                            color: Some(color),
                            font_style: italic.then_some(FontStyle::Italic),
                            ..HighlightStyle::default()
                        },
                    )
                },
            )
        });
    div()
        .border_l_1()
        .border_r_1()
        .border_color(t.divider)
        .bg(t.panel)
        .px(px(12.))
        .when(first, |d| d.pt(px(10.)))
        .when(last, |d| d.pb(px(10.)).border_b_1().rounded_b(px(8.)))
        .font_family(MONO_FONT)
        .text_size(px(13.))
        .line_height(px(20.))
        .child(StyledText::new(SharedString::from(shown.to_owned())).with_highlights(colors))
}

fn table_row(aligns: &[Align], cells: &[Rich], header: bool, last: bool, t: &Theme) -> Div {
    div()
        .flex()
        .border_l_1()
        .border_r_1()
        .border_b_1()
        .border_color(t.divider)
        .when(header, |d| {
            d.font_weight(FontWeight::SEMIBOLD)
                .bg(t.panel)
                .border_t_1()
                .rounded_t(px(8.))
        })
        .when(last, |d| d.rounded_b(px(8.)))
        .children(cells.iter().enumerate().map(|(i, cell)| {
            let cell_div = div()
                .flex_1()
                .min_w_0()
                .px(px(10.))
                .py(px(6.))
                .child(rich(cell, t));
            match aligns.get(i) {
                Some(Align::Right) => cell_div.flex().justify_end(),
                Some(Align::Center) => cell_div.flex().justify_center(),
                _ => cell_div,
            }
        }))
}

fn rich(r: &Rich, t: &Theme) -> StyledText {
    StyledText::new(SharedString::from(r.text.clone())).with_highlights(runs(r, t))
}

/// The spans of `r` as runs that do not overlap, each with every style that covers it, in
/// order: what GPUI needs, while Markdown nests styles (bold inside a link).
fn runs(r: &Rich, t: &Theme) -> Vec<(Range<usize>, HighlightStyle)> {
    let len = r.text.len();
    let mut cuts: Vec<usize> = r
        .spans
        .iter()
        .flat_map(|(range, _)| [range.start.min(len), range.end.min(len)])
        .filter(|i| r.text.is_char_boundary(*i))
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut out = Vec::new();
    for pair in cuts.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let mut style = HighlightStyle::default();
        let mut any = false;
        for (range, s) in &r.spans {
            if range.start <= start && end <= range.end {
                any = true;
                match s {
                    Style::Bold => style.font_weight = Some(FontWeight::SEMIBOLD),
                    Style::Italic => style.font_style = Some(FontStyle::Italic),
                    Style::Code => style.background_color = Some(t.press),
                    Style::Strike => {
                        style.strikethrough = Some(StrikethroughStyle {
                            thickness: px(1.),
                            color: None,
                        })
                    }
                    Style::Link(_) => {
                        style.color = Some(t.focus_ring);
                        style.underline = Some(UnderlineStyle {
                            thickness: px(1.),
                            color: None,
                            wavy: false,
                        });
                    }
                }
            }
        }
        if any {
            out.push((start..end, style));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(text: &str) -> Rc<[Strip]> {
        let blocks: Vec<_> = markdown::parse(text)
            .blocks
            .into_iter()
            .map(Arc::new)
            .collect();
        strips(blocks.iter())
    }

    #[test]
    fn code_is_cut_at_line_ends_and_loses_nothing() {
        assert_eq!(line_ranges("", 2), vec![0..0]);
        assert_eq!(line_ranges("a\nb", 2), vec![0..3]);
        let text = "a\nb\n\nмир\ne";
        let ranges = line_ranges(text, 2);
        let parts: Vec<_> = ranges.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(parts, vec!["a\nb", "\nмир", "e"]);
        assert_eq!(parts.join("\n"), text);
    }

    #[test]
    fn long_blocks_become_many_strips() {
        assert_eq!(cut("one\n\ntwo").len(), 2);
        assert_eq!(cut("- a\n- b\n- c").len(), 3);
        assert_eq!(cut("| a |\n|---|\n| 1 |\n| 2 |").len(), 3);
        let code = format!("```\n{}```", "x\n".repeat(CODE_STRIP * 2 + 1));
        assert_eq!(cut(&code).len(), 1 + 3);
        assert!(cut("").is_empty());
    }

    #[test]
    fn strips_already_written_keep_their_height_as_a_reply_grows() {
        let hashes = |text: &str| cut(text).iter().map(|s| s.hash).collect::<Vec<_>>();
        let table = "| a |\n|---|\n| 1 |\n| 2 |\n";
        let (before, after) = (hashes(table), hashes(&format!("{table}| 3 |\n")));
        // The last row gives up its rounded corners; the rest stays.
        assert_eq!(before[..2], after[..2]);
        assert_ne!(before[2], hashes("| a |\n|---|\n| 1 |\n| 9 |\n")[2]);
    }

    #[test]
    fn nested_styles_become_runs_that_do_not_overlap() {
        let t = Theme::dark();
        let r = Rich {
            text: "see the bold link here".into(),
            spans: vec![
                (4..17, Style::Link("https://example.com".into())),
                (8..12, Style::Bold),
            ],
        };
        let runs = runs(&r, &t);
        let ranges: Vec<_> = runs.iter().map(|(r, _)| r.clone()).collect();
        assert_eq!(ranges, vec![4..8, 8..12, 12..17]);
        assert!(runs[1].1.font_weight.is_some() && runs[1].1.underline.is_some());
        assert!(runs[0].1.font_weight.is_none());
    }

    #[test]
    fn spans_past_the_text_or_inside_a_character_are_dropped() {
        let t = Theme::dark();
        let r = Rich {
            text: "мир".into(),
            spans: vec![(1..40, Style::Bold), (0..2, Style::Italic)],
        };
        for (range, _) in runs(&r, &t) {
            assert!(r.text.is_char_boundary(range.start) && r.text.is_char_boundary(range.end));
            assert!(range.end <= r.text.len());
        }
    }
}
