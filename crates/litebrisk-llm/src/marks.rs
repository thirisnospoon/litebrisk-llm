//! Find in a chat marks the words looked for in the texts on screen.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, HighlightStyle, InspectorElementId,
    IntoElement, LayoutId, Pixels, StyledText, UnderlineStyle, Window, point, px, size,
};

use crate::theme::Theme;

/// Longer text to look for is cut: a page pasted into the field is not a search.
const MAX_NEEDLE: usize = 500;
/// The room kept above and below the current match when the list scrolls to it. The room above
/// is no more than the space every message starts with.
const ABOVE: f32 = 8.;
const BELOW: f32 = 48.;

/// Words to look for, whatever their case and whatever space is between them.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Needle(Vec<char>);

/// `c` as it is compared.
fn folded(c: char) -> impl Iterator<Item = char> {
    c.to_lowercase()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
}

impl Needle {
    /// `None` when `text` is blank.
    pub(crate) fn new(text: &str) -> Option<Self> {
        let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let chars: Vec<char> = words.chars().take(MAX_NEEDLE).flat_map(folded).collect();
        (!chars.is_empty()).then_some(Self(chars))
    }

    /// Where `text` has it, in bytes, from the start and without overlaps.
    pub(crate) fn ranges<'a>(&'a self, text: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
        let mut from = 0;
        std::iter::from_fn(move || {
            while let Some(c) = text.get(from..)?.chars().next() {
                let start = from;
                if let Some(len) = self.length_at(&text[start..]) {
                    from = start + len;
                    return Some(start..from);
                }
                from = start + c.len_utf8();
            }
            None
        })
    }

    /// How many bytes at the start of `text` match.
    fn length_at(&self, text: &str) -> Option<usize> {
        let mut wanted = self.0.iter();
        let mut next = wanted.next()?;
        for (at, c) in text.char_indices() {
            for c in folded(c) {
                if c != *next {
                    return None;
                }
                match wanted.next() {
                    Some(c) => next = c,
                    None => return Some(at + text[at..].chars().next()?.len_utf8()),
                }
            }
        }
        None
    }
}

/// How far the list is with bringing the current match into view.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Reveal {
    #[default]
    Done,
    /// The next frame that draws the match scrolls to it.
    Asked,
    /// Its message was not on screen; the list has been sent there.
    Sent,
}

/// What is marked in a message.
#[derive(Debug, Clone)]
pub(crate) struct Marks {
    pub(crate) needle: Arc<Needle>,
    /// The current match: its strip, and which of the strip's matches it is.
    pub(crate) current: Option<(usize, usize)>,
    pub(crate) reveal: Rc<Cell<Reveal>>,
}

/// `runs`, which do not overlap, with the matches at `found` marked over them.
pub(crate) fn over(
    runs: &[(Range<usize>, HighlightStyle)],
    found: &[Range<usize>],
    current: Option<usize>,
    t: &Theme,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let ends = |r: &Range<usize>| [r.start, r.end];
    let mut cuts: Vec<usize> = runs
        .iter()
        .flat_map(|(r, _)| ends(r))
        .chain(found.iter().flat_map(ends))
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .filter_map(|cut| {
            let (start, end) = (cut[0], cut[1]);
            let run = runs.partition_point(|(r, _)| r.end <= start);
            let style = runs.get(run).filter(|(r, _)| r.start <= start);
            let hit = found.partition_point(|r| r.end <= start);
            let marked = found.get(hit).is_some_and(|r| r.start <= start);
            if !marked {
                return style.map(|(_, style)| (start..end, *style));
            }
            let here = current == Some(hit);
            let mut style = style.map_or_else(HighlightStyle::default, |(_, style)| *style);
            style.color = Some(t.text);
            style.background_color = Some(if here { t.mark_current } else { t.mark });
            // The current match differs by more than its color.
            style.underline = here.then_some(UnderlineStyle {
                thickness: px(2.),
                color: Some(t.text),
                wavy: false,
            });
            Some((start..end, style))
        })
        .collect()
}

/// The text with the current match, which the list scrolls to when it is asked to.
pub(crate) struct Current {
    pub(crate) text: StyledText,
    /// Where the match starts, in bytes.
    pub(crate) at: usize,
    pub(crate) reveal: Rc<Cell<Reveal>>,
}

impl IntoElement for Current {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Current {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        self.text.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text.prepaint(id, inspector, bounds, state, window, cx);
        if self.reveal.get() == Reveal::Done {
            return;
        }
        let layout = self.text.layout();
        if let Some(at) = layout.position_for_index(self.at) {
            self.reveal.set(Reveal::Done);
            window.request_autoscroll(Bounds::new(
                at - point(px(0.), px(ABOVE)),
                size(px(1.), layout.line_height() + px(ABOVE + BELOW)),
            ));
        }
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text
            .paint(id, inspector, bounds, state, prepaint, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(text: &'a str, needle: &str) -> Vec<&'a str> {
        let needle = Needle::new(needle).unwrap();
        needle.ranges(text).map(|r| &text[r]).collect()
    }

    #[test]
    fn case_and_spacing_do_not_matter() {
        assert_eq!(found("Мир, МИР и мирный", "мир"), ["Мир", "МИР", "мир"]);
        assert_eq!(
            found("one\u{a0}Two, one\ntwo", " one  two "),
            ["one\u{a0}Two", "one\ntwo"]
        );
        assert!(Needle::new(" \n\t").is_none());
        assert!(found("", "a").is_empty());
        assert!(found("ab", "abc").is_empty());
    }

    #[test]
    fn matches_do_not_overlap_and_keep_to_characters() {
        assert_eq!(found("aaaaa", "aa").len(), 2);
        assert_eq!(found("aab", "ab"), ["ab"]);
        // Letters that change length in the other case.
        assert_eq!(found("İstanbul, ISTANBUL", "istanbul"), ["ISTANBUL"]);
        assert_eq!(found("İ", "i"), ["İ"]);
        assert_eq!(found("ẞ and ß", "ß"), ["ẞ", "ß"]);
        assert_eq!(found("👍🏽 да", "🏽 Д"), ["🏽 д"]);
    }

    #[test]
    fn text_to_find_is_cut() {
        let long = Needle::new(&"я".repeat(MAX_NEEDLE * 3)).unwrap();
        assert_eq!(long.0.len(), MAX_NEEDLE);
    }

    #[test]
    fn marks_go_over_the_styles_and_leave_the_rest_of_them() {
        let t = Theme::light();
        let bold = HighlightStyle {
            font_weight: Some(gpui::FontWeight::BOLD),
            background_color: Some(t.press),
            ..HighlightStyle::default()
        };
        let marked = over(&[(2..6, bold)], &[0..4, 8..9], Some(1), &t);
        let ranges: Vec<_> = marked.iter().map(|(r, _)| r.clone()).collect();
        assert_eq!(ranges, [0..2, 2..4, 4..6, 8..9]);
        let background = |ix: usize| marked[ix].1.background_color;
        assert_eq!(background(1), Some(t.mark));
        assert_eq!(background(2), Some(t.press));
        assert_eq!(background(3), Some(t.mark_current));
        assert_eq!(marked[1].1.font_weight, bold.font_weight);
        assert!(marked[3].1.underline.is_some() && marked[0].1.underline.is_none());
        assert!(over(&[], &[], None, &t).is_empty());
    }
}
