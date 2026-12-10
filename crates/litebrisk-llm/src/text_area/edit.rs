//! Offsets in the text being edited: character and word boundaries, lines, and the UTF-16
//! offsets the system's input methods use. All offsets are UTF-8 byte offsets on character
//! boundaries unless named otherwise.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

pub(super) fn previous_grapheme(text: &str, offset: usize) -> usize {
    text.grapheme_indices(true)
        .rev()
        .find_map(|(i, _)| (i < offset).then_some(i))
        .unwrap_or(0)
}

pub(super) fn next_grapheme(text: &str, offset: usize) -> usize {
    text.grapheme_indices(true)
        .find_map(|(i, _)| (i > offset).then_some(i))
        .unwrap_or(text.len())
}

/// The start of the word before `offset`, skipping spaces and punctuation in between.
pub(super) fn previous_word(text: &str, offset: usize) -> usize {
    let mut start = 0;
    for (i, word) in text.split_word_bound_indices() {
        if i >= offset {
            break;
        }
        if is_word(word) {
            start = i;
        }
    }
    start
}

/// The end of the word after `offset`.
pub(super) fn next_word(text: &str, offset: usize) -> usize {
    text.split_word_bound_indices()
        .map(|(i, word)| (i + word.len(), word))
        .find(|(end, word)| *end > offset && is_word(word))
        .map_or(text.len(), |(end, _)| end)
}

fn is_word(segment: &str) -> bool {
    segment.chars().any(char::is_alphanumeric)
}

pub(super) fn line_start(text: &str, offset: usize) -> usize {
    text[..offset].rfind('\n').map_or(0, |i| i + 1)
}

pub(super) fn line_end(text: &str, offset: usize) -> usize {
    text[offset..].find('\n').map_or(text.len(), |i| offset + i)
}

/// Line breaks as the app stores them: `\n` only.
pub(super) fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// The longest prefix of `text` no longer than `max` bytes, cut at a character boundary.
pub(super) fn clip(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The UTF-8 offset of a UTF-16 offset, clamped to the text.
pub(super) fn from_utf16(text: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (i, c) in text.char_indices() {
        if units >= utf16 {
            return i;
        }
        units += c.len_utf16();
    }
    text.len()
}

pub(super) fn to_utf16(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())]
        .chars()
        .map(char::len_utf16)
        .sum()
}

pub(super) fn range_from_utf16(text: &str, range: &Range<usize>) -> Range<usize> {
    let start = from_utf16(text, range.start);
    start..from_utf16(text, range.end).max(start)
}

pub(super) fn range_to_utf16(text: &str, range: &Range<usize>) -> Range<usize> {
    to_utf16(text, range.start)..to_utf16(text, range.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphemes_keep_combined_characters_together() {
        let text = "e\u{301}x"; // é as e + combining accent
        assert_eq!(next_grapheme(text, 0), 3);
        assert_eq!(previous_grapheme(text, 3), 0);
        assert_eq!(next_grapheme(text, 4), 4);
        assert_eq!(previous_grapheme(text, 0), 0);
    }

    #[test]
    fn words_skip_spaces_and_punctuation() {
        let text = "Привет, мир!  next";
        assert_eq!(next_word(text, 0), "Привет".len());
        assert_eq!(next_word(text, "Привет".len()), "Привет, мир".len());
        assert_eq!(previous_word(text, text.len()), text.len() - 4);
        assert_eq!(previous_word(text, "Привет, ".len()), 0);
        assert_eq!(next_word(text, text.len()), text.len());
        assert_eq!(previous_word("   ", 3), 0);
    }

    #[test]
    fn lines_end_at_line_breaks() {
        let text = "one\ntwo\n";
        assert_eq!(line_start(text, 5), 4);
        assert_eq!(line_end(text, 5), 7);
        assert_eq!(line_start(text, 8), 8);
        assert_eq!(line_end(text, 8), 8);
        assert_eq!(line_start(text, 0), 0);
    }

    #[test]
    fn windows_line_breaks_become_plain() {
        assert_eq!(normalize("a\r\nb\rc\n"), "a\nb\nc\n");
    }

    #[test]
    fn clipping_never_splits_a_character() {
        assert_eq!(clip("Привет", 3), "П");
        assert_eq!(clip("abc", 10), "abc");
        assert_eq!(clip("😀", 2), "");
    }

    #[test]
    fn utf16_offsets_round_trip_and_clamp() {
        let text = "a😀Ж";
        assert_eq!(to_utf16(text, 0), 0);
        assert_eq!(to_utf16(text, 1), 1);
        assert_eq!(to_utf16(text, 5), 3);
        assert_eq!(to_utf16(text, text.len()), 4);
        assert_eq!(from_utf16(text, 3), 5);
        assert_eq!(from_utf16(text, 4), text.len());
        // Past the end, or inside a surrogate pair, from a misbehaving input method.
        assert_eq!(from_utf16(text, 99), text.len());
        assert!(text.is_char_boundary(from_utf16(text, 2)));
        let reversed = Range { start: 3, end: 1 };
        assert_eq!(range_from_utf16(text, &reversed), 5..5);
    }
}
