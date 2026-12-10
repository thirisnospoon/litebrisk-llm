//! Markdown that is still arriving. Blocks that end before the last blank line outside a code
//! fence cannot change as more text comes, so they are parsed once; only the text after that
//! line is parsed again on each update.

use crate::{Block, BlockKind, parse};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stream {
    /// The text seen so far.
    text: String,
    /// Where the settled part ends: just after a blank line outside a fence.
    settled_len: usize,
    settled_lines: usize,
    settled: Vec<Block>,
    tail: Vec<Block>,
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
                .extend(parse(chunk).blocks.into_iter().map(|b| shifted(b, lines)));
            self.settled_lines += chunk.matches('\n').count();
            self.settled_len = end;
        }
        let lines = self.settled_lines;
        self.tail = parse(&self.text[self.settled_len..])
            .blocks
            .into_iter()
            .map(|b| shifted(b, lines))
            .collect();
    }

    /// The blocks parsed so far, settled ones first.
    pub fn blocks(&self) -> impl Iterator<Item = &Block> {
        self.settled.iter().chain(&self.tail)
    }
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

/// The byte offset just after the last blank line in `text` that is outside a code fence,
/// if any. A fence is a line starting with three backticks or tildes; `text` starts outside
/// one.
fn settle_point(text: &str) -> Option<usize> {
    let mut fence: Option<(u8, usize)> = None;
    let mut point = None;
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let end = start + line.len();
        let complete = line.ends_with('\n');
        let trimmed = line.trim_start_matches(' ');
        let indent = line.len() - trimmed.len();
        if indent < 4 {
            let marker = trimmed.bytes().next().filter(|b| *b == b'`' || *b == b'~');
            if let Some(m) = marker {
                let run = trimmed.bytes().take_while(|b| *b == m).count();
                if run >= 3 {
                    fence = match fence {
                        None => Some((m, run)),
                        Some((open, len))
                            if open == m && run >= len && trimmed[run..].trim().is_empty() =>
                        {
                            None
                        }
                        other => other,
                    };
                }
            }
        }
        if complete && fence.is_none() && line.trim().is_empty() {
            point = Some(end);
        }
        start = end;
    }
    point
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
        assert_eq!(stream.blocks().cloned().collect::<Vec<_>>(), whole.blocks);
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
            stream.blocks().cloned().collect::<Vec<_>>(),
            parse(text).blocks
        );
    }
}
