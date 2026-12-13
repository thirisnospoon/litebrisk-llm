//! Drawing a reply's Markdown. The text comes from the model, so nothing in it acts: links
//! are shown, not followed, and images are shown by their description, not fetched.

use std::ops::Range;

use gpui::{
    AnyElement, App, ClickEvent, Div, FontStyle, FontWeight, HighlightStyle, IntoElement,
    ParentElement, SharedString, StrikethroughStyle, Styled, StyledText, UnderlineStyle, Window,
    div, prelude::FluentBuilder, px,
};
use markdown::{Align, Block, BlockKind, Piece, Rich, Style};

use crate::theme::Theme;
use crate::widgets::text_button;

pub(crate) const MONO_FONT: &str = "Cascadia Mono";

/// The blocks of one message, drawn top to bottom. `id` keeps element ids apart between
/// messages.
pub(crate) fn blocks<'a>(id: u64, blocks: impl Iterator<Item = &'a Block>, t: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .children(blocks.enumerate().map(|(i, b)| block(id, i, b, t, 0)))
}

fn block(id: u64, ix: usize, b: &Block, t: &Theme, depth: usize) -> AnyElement {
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
                        .child(SharedString::from(format!(
                            "[image: {}]",
                            if image.alt.is_empty() {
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
            .children(items.iter().enumerate().map(|(n, item)| {
                let marker: SharedString = match (item.task, start) {
                    (Some(true), _) => "\u{2611}".into(),
                    (Some(false), _) => "\u{2610}".into(),
                    (None, Some(first)) => format!("{}.", first.saturating_add(n as u64)).into(),
                    (None, None) => "\u{2022}".into(),
                };
                div()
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
                            .children(
                                item.blocks
                                    .iter()
                                    .enumerate()
                                    .map(|(i, b)| block(id, ix * 1000 + i, b, t, depth + 1)),
                            ),
                    )
            }))
            .into_any_element(),
        BlockKind::Quote(inner) => div()
            .pl(px(12.))
            .border_l_2()
            .border_color(t.divider)
            .text_color(t.text_muted)
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(
                inner
                    .iter()
                    .enumerate()
                    .map(|(i, b)| block(id, ix * 1000 + i, b, t, depth + 1)),
            )
            .into_any_element(),
        BlockKind::Code { lang, text, tokens } => code_block(id, ix, depth, lang, text, tokens, t),
        BlockKind::Table { aligns, head, rows } => table(aligns, head, rows, t),
        BlockKind::Rule => div().my(px(4.)).h(px(1.)).bg(t.divider).into_any_element(),
    }
}

fn code_block(
    id: u64,
    ix: usize,
    depth: usize,
    lang: &str,
    text: &str,
    tokens: &[markdown::Token],
    t: &Theme,
) -> AnyElement {
    let copied = text.to_owned();
    let label: SharedString = if lang.is_empty() {
        "Code".into()
    } else {
        lang.to_owned().into()
    };
    div()
        .rounded(px(8.))
        .border_1()
        .border_color(t.divider)
        .bg(t.panel)
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .pl(px(12.))
                .pr(px(4.))
                .py(px(2.))
                .border_b_1()
                .border_color(t.divider)
                .text_size(px(12.))
                .text_color(t.text_muted)
                .child(label)
                .child(text_button(
                    ("code-copy", (id << 20) ^ ((depth as u64) << 16) ^ ix as u64),
                    Some("copy"),
                    "Copy",
                    t,
                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(copied.clone()))
                    },
                )),
        )
        .child(
            div()
                .px(px(12.))
                .py(px(10.))
                .font_family(MONO_FONT)
                .text_size(px(13.))
                .line_height(px(20.))
                .child(
                    StyledText::new(SharedString::from(text.to_owned())).with_highlights(
                        tokens.iter().filter_map(|token| {
                            let (color, italic) = match token.kind {
                                markdown::TokenKind::Keyword => (t.code_keyword, false),
                                markdown::TokenKind::String => (t.code_string, false),
                                markdown::TokenKind::Comment => (t.code_comment, true),
                                markdown::TokenKind::Number => (t.code_number, false),
                            };
                            // The lexer keeps to character boundaries; checked so a slip cannot
                            // take the drawing down.
                            (token.range.end <= text.len()
                                && text.is_char_boundary(token.range.start)
                                && text.is_char_boundary(token.range.end))
                            .then(|| {
                                (
                                    token.range.clone(),
                                    HighlightStyle {
                                        color: Some(color),
                                        font_style: italic.then_some(FontStyle::Italic),
                                        ..HighlightStyle::default()
                                    },
                                )
                            })
                        }),
                    ),
                ),
        )
        .into_any_element()
}

fn table(aligns: &[Align], head: &[Rich], rows: &[Vec<Rich>], t: &Theme) -> AnyElement {
    let row = |cells: &[Rich], header: bool| {
        div()
            .flex()
            .border_b_1()
            .border_color(t.divider)
            .when(header, |d| d.font_weight(FontWeight::SEMIBOLD).bg(t.panel))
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
    };
    div()
        .rounded(px(8.))
        .border_1()
        .border_color(t.divider)
        .overflow_hidden()
        .child(row(head, true))
        .children(rows.iter().map(|r| row(r, false)))
        .into_any_element()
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
