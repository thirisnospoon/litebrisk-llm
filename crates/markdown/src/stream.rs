//! Markdown that is still arriving. Blocks that end before a blank line outside a code fence
//! cannot change as more text comes, unless the line belongs to a list that goes on after it.
//! They are parsed once; only the text after them is parsed again on each update. A link whose
//! address comes at the end of the text (`[x][1]`) is only seen by a parse of the whole text.

use std::sync::Arc;

use crate::{Block, BlockKind, parse};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stream {
    /// The text seen so far.
    text: String,
    /// Where the settled part ends: just after a blank line outside a fence.
    settled_len: usize,
    settled_lines: usize,
    settled: Vec<Arc<Block>>,
    tail: Vec<Arc<Block>>,
}

impl Stream {
    /// Brings the parse up to `text`. Text that extends the last one costs a parse of the
    /// unfinished tail; any other text starts over.
    pub fn update(&mut self, text: &str) {
        if !text.starts_with(&self.text) || text.len() < self.text.len() {
            *self = Self::default();
        }
        if text.len() == self.text.len() && !self.text.is_empty() {
            return;
        }
        self.text.clear();
        self.text.push_str(text);
        if let Some(split) = settle_point(&self.text[self.settled_len..]) {
            let end = self.settled_len + split;
            let chunk = &self.text[self.settled_len..end];
            let lines = self.settled_lines;
            self.settled
                .extend(parse(chunk).blocks.into_iter().map(|b| shared(b, lines)));
            self.settled_lines += chunk.matches('\n').count();
            self.settled_len = end;
        }
        let lines = self.settled_lines;
        self.tail = parse(&self.text[self.settled_len..])
            .blocks
            .into_iter()
            .map(|b| shared(b, lines))
            .collect();
    }

    /// The blocks parsed so far, settled ones first.
    pub fn blocks(&self) -> impl Iterator<Item = &Arc<Block>> {
        self.settled.iter().chain(&self.tail)
    }
}

fn shared(block: Block, lines: usize) -> Arc<Block> {
    Arc::new(shifted(block, lines))
}

/// `block` as if its text started `lines` lines further down.
fn shifted(mut block: Block, lines: usize) -> Block {
    block.line += lines;
    block.kind = match block.kind {
        BlockKind::Quote(blocks) => {
            BlockKind::Quote(blocks.into_iter().map(|b| shifted(b, lines)).collect())
        }
        BlockKind::List { start, mut items } => {
            for item in &mut items {
                item.blocks = std::mem::take(&mut item.blocks)
                    .into_iter()
                    .map(|b| shifted(b, lines))
                    .collect();
            }
            BlockKind::List { start, items }
        }
        other => other,
    };
    block
}

/// The byte offset just after the last blank line in `text` that ends the blocks before it, if
/// any. A blank line in a code fence does not, and neither does one in a list until a line that
/// is no part of the list follows. A fence is a line starting with three backticks or tildes;
/// `text` starts outside one, and outside a list.
fn settle_point(text: &str) -> Option<usize> {
    let mut fence: Option<(u8, usize)> = None;
    let mut point = None;
    // Whether a list or an indented block is open, and the last blank line in it.
    let mut open = false;
    let mut pending = None;
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let end = start + line.len();
        start = end;
        if line.trim().is_empty() {
            if line.ends_with('\n') && fence.is_none() {
                if open {
                    pending = Some(end);
                } else {
                    point = Some(end);
                }
            }
            continue;
        }
        if fence.is_none() {
            let continues = line.starts_with([' ', '\t']) || may_be_item(line);
            if !continues && let Some(blank) = pending.take() {
                point = Some(blank);
                open = false;
            }
            open |= continues;
        }
        let trimmed = line.trim_start_matches(' ');
        if line.len() - trimmed.len() >= 4 {
            continue;
        }
        let Some(marker) = trimmed.bytes().next().filter(|b| matches!(b, b'`' | b'~')) else {
            continue;
        };
        let run = trimmed.bytes().take_while(|b| *b == marker).count();
        if run >= 3 {
            fence = match fence {
                None => Some((marker, run)),
                Some((opened, len))
                    if opened == marker && run >= len && trimmed[run..].trim().is_empty() =>
                {
                    None
                }
                other => other,
            };
        }
    }
    point
}

/// Whether `line`, which is not indented, starts a list item, or could once the rest of it is
/// here.
fn may_be_item(line: &str) -> bool {
    let rest = match line.strip_prefix(['-', '*', '+']) {
        Some(rest) => rest,
        None => {
            let after = line.trim_start_matches(|c: char| c.is_ascii_digit());
            if after.len() == line.len() {
                return false;
            }
            match after.strip_prefix(['.', ')']) {
                Some(rest) => rest,
                None => return after.is_empty(),
            }
        }
    };
    rest.is_empty() || rest.starts_with(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaming_ends_where_a_whole_parse_does() {
        let text = "# Plan\n\nFirst **bold** line.\n\n```rust\nfn main() {\n\n    let x = 1;\n}\n```\n\n- one\n- two\n\nLast `code`.";
        let mut stream = Stream::default();
        for end in (0..=text.len()).filter(|i| text.is_char_boundary(*i)) {
            stream.update(&text[..end]);
        }
        let whole = parse(text);
        assert_eq!(
            stream.blocks().map(|b| (**b).clone()).collect::<Vec<_>>(),
            whole.blocks
        );
    }

    #[test]
    fn every_step_shows_what_a_whole_parse_does() {
        for text in [
            "- a\n\n    - b\n\nend",
            "1. Step\n\n    text\n\n   more\n\nend\n\n2. b",
            "1. a\n\n2. b\n\n10 apples\n\n- c\n\n**d**\n\ne",
            "Do:\n\n1. a\n\n   ```sh\n   ls\n\n   cd\n   ```\n\n2. b\n\n---\n\nend",
            "    code\n\n    more\n\nend",
            "> q\n\n> r\n\n| a |\n|---|\n| b |\n\nend",
        ] {
            let mut stream = Stream::default();
            for end in 0..=text.len() {
                stream.update(&text[..end]);
                assert_eq!(
                    stream.blocks().map(|b| (**b).clone()).collect::<Vec<_>>(),
                    parse(&text[..end]).blocks,
                    "{:?}",
                    &text[..end]
                );
            }
        }
    }

    #[test]
    fn a_list_settles_once_other_text_follows() {
        assert_eq!(settle_point("- a\n\n"), None);
        assert_eq!(settle_point("- a\n\n1"), None);
        assert_eq!(settle_point("- a\n\n1 b"), Some(5));
        assert_eq!(settle_point("- a\n\nb"), Some(5));
    }

    #[test]
    fn a_blank_line_inside_a_fence_does_not_settle() {
        assert_eq!(settle_point("```\na\n\nb\n"), None);
        assert_eq!(settle_point("```\na\n\n```\n\nc"), Some(12));
        assert_eq!(settle_point("~~~~\n```\n\n~~~~\n\n"), Some(16));
        assert_eq!(settle_point("a\n\nb"), Some(3));
        assert_eq!(settle_point("a\n"), None);
    }

    #[test]
    fn settled_blocks_are_not_parsed_again() {
        let mut stream = Stream::default();
        stream.update("Para one.\n\nPara two");
        assert_eq!(stream.settled.len(), 1);
        assert_eq!(stream.tail.len(), 1);
        stream.update("Para one.\n\nPara two grows");
        assert_eq!(stream.settled_len, "Para one.\n\n".len());
        assert_eq!(stream.blocks().nth(1).map(|b| b.line), Some(2));
    }

    #[test]
    fn other_text_starts_over() {
        let mut stream = Stream::default();
        stream.update("# Old\n\ntext");
        stream.update("New");
        let blocks: Vec<_> = stream.blocks().collect();
        assert_eq!(blocks.len(), 1);
        assert!(matches!(blocks[0].kind, BlockKind::Paragraph(_)));
    }

    #[test]
    fn non_ascii_text_streams_by_any_char_boundary() {
        let text = "Привет, **мир** 模型.\n\nДа.";
        let mut stream = Stream::default();
        for end in (0..=text.len()).filter(|i| text.is_char_boundary(*i)) {
            stream.update(&text[..end]);
        }
        assert_eq!(
            stream.blocks().map(|b| (**b).clone()).collect::<Vec<_>>(),
            parse(text).blocks
        );
    }
}
