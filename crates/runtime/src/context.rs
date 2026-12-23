//! Keeping a conversation within the model's context: counting it the way the server will,
//! choosing where to start it when the older part no longer fits, and noticing a reply that
//! repeats itself.
//!
//! The server's context shift is off, so a conversation that does not fit is refused
//! instead of losing its first messages, the instructions among them. The app trims before
//! it sends, and drops many turns at once: the server reuses the work it did on the start of
//! the last prompt, and every change to that start makes it read the whole conversation
//! again.

use std::time::Duration;

use net::{Cancel, LocalPost, Net};
use serde_json::Value;

use crate::Server;
use crate::chat::{ChatError, Message, Role, ThinkingArg};

/// Rendering and counting a conversation is quick, but the server answers one request at a
/// time and may still be finishing the last one.
const IDLE: Duration = Duration::from_secs(60);
/// The token list of a full context is a few hundred kilobytes.
const MAX_ANSWER: usize = 16 * 1024 * 1024;
/// After a trim the conversation takes this share of the room it has, so the next trim is
/// many turns away.
const TRIM_TO_PERCENT: u64 = 60;

/// How many tokens `messages` take once the model's chat template has laid them out, as
/// the server counts them.
pub fn count_tokens(
    net: &Net,
    server: &Server,
    messages: &[Message],
    cancel: &Cancel,
) -> impl Future<Output = Result<u32, ChatError>> + use<> {
    // Text only: the template turns an image into a marker, and what an image costs is
    // known only once the runtime reads it (ADR 0014).
    let text: Vec<Message> = messages
        .iter()
        .map(|m| Message::text(m.role, m.content.clone()))
        .collect();
    let template = serde_json::to_vec(&serde_json::json!({ "messages": text }));
    let net = net.clone();
    let (port, key) = (server.port(), server.key().to_owned());
    let cancel = cancel.clone();
    async move {
        let template = template.map_err(|e| ChatError::Runtime(e.to_string()))?;
        let rendered = post_json(&net, port, &key, "/apply-template", template, &cancel).await?;
        let Some(prompt) = rendered["prompt"].as_str() else {
            return Err(ChatError::Runtime(
                "llama.cpp could not lay out the conversation".into(),
            ));
        };
        let body = serde_json::to_vec(&serde_json::json!({ "content": prompt }))
            .map_err(|e| ChatError::Runtime(e.to_string()))?;
        let tokens = post_json(&net, port, &key, "/tokenize", body, &cancel).await?;
        tokens["tokens"]
            .as_array()
            .map(|t| u32::try_from(t.len()).unwrap_or(u32::MAX))
            .ok_or_else(|| ChatError::Runtime("llama.cpp could not count the conversation".into()))
    }
}

pub(crate) async fn post_json(
    net: &Net,
    port: u16,
    key: &str,
    path: &'static str,
    body: Vec<u8>,
    cancel: &Cancel,
) -> Result<Value, ChatError> {
    let post = LocalPost {
        port,
        path,
        bearer: key.to_owned(),
        body,
        idle: IDLE,
    };
    let answer = net.local_answer(post, MAX_ANSWER, cancel).await?;
    serde_json::from_slice(&answer)
        .map_err(|_| ChatError::Runtime("llama.cpp sent an answer that could not be read".into()))
}

/// The room a context of `context` tokens keeps free for the reply, thinking included.
/// Not a limit on the reply: one that runs past it still stops only when the context is
/// full, and says so.
pub fn reply_room(context: u32, thinking: ThinkingArg) -> u32 {
    let wanted = match thinking {
        ThinkingArg::Enabled {
            on: true,
            budget: Some(budget),
        } => budget.saturating_add(2048),
        ThinkingArg::Enabled { on: true, .. } | ThinkingArg::Effort(_) => 8192,
        ThinkingArg::Default | ThinkingArg::Enabled { on: false, .. } => 2048,
    };
    wanted.min(context / 2)
}

/// Whether a reply that filled the context can go on once the messages before it are left out:
/// it has to leave room itself. `written` tokens made `written_len` bytes of text, thinking
/// included, and the reply that is sent back is `reply_len` bytes.
pub fn room_to_go_on(context: u32, written: u32, written_len: usize, reply_len: usize) -> bool {
    let tokens = u64::from(written) * reply_len as u64 / written_len.max(1) as u64;
    let room = context.saturating_sub(reply_room(context, ThinkingArg::Default));
    tokens < u64::from(room)
}

/// One message of the conversation, as [`trim_point`] sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn {
    pub role: Role,
    /// Its length in bytes, which the token count is spread over.
    pub len: usize,
}

/// Where to start a conversation of `turns` that takes `counted` tokens, `fixed` bytes of
/// which (the instructions) are always sent, so that it takes about
/// [`TRIM_TO_PERCENT`] of `room` tokens. It starts at a message of the user, and never
/// after the last one. `None` when even the last message of the user does not fit `room`.
pub fn trim_point(turns: &[Turn], fixed: usize, counted: u32, room: u32) -> Option<usize> {
    let last_ask = turns.iter().rposition(|t| t.role == Role::User)?;
    let bytes: usize = fixed + turns.iter().map(|t| t.len).sum::<usize>();
    // Tokens per byte of this conversation in this model's vocabulary, template included.
    let tokens =
        |len: usize| -> u64 { (len as u64 * u64::from(counted)).div_ceil(bytes.max(1) as u64) };
    let aim = u64::from(room) * TRIM_TO_PERCENT / 100;
    let mut kept: usize = fixed + turns[last_ask..].iter().map(|t| t.len).sum::<usize>();
    if tokens(kept) > u64::from(room) {
        return None;
    }
    let mut start = last_ask;
    for (ix, turn) in turns[..last_ask].iter().enumerate().rev() {
        kept += turn.len;
        if tokens(kept) > aim {
            break;
        }
        if turn.role == Role::User {
            start = ix;
        }
    }
    Some(start)
}

/// The bytes [`earlier_asks`] may take: a tenth of `context` tokens, at what ordinary text
/// takes in the scripts the vocabularies cover well.
pub fn asks_room(context: u32) -> usize {
    (context / 10) as usize * 4
}

/// What the model is told of the part of a conversation that no longer fits its context
/// (docs/adr/0023-long-chats.md): `asks`, the user's messages of that part in order, in at
/// most `room` bytes. The longest are cut first. `None` when there is nothing to tell.
pub fn earlier_asks(asks: &[&str], room: usize) -> Option<String> {
    const HEADING: &str = "Earlier in this conversation, in messages that are no longer shown, \
                           the user wrote:";
    const BULLET: &str = "\n- ";
    const CUT_MARK: &str = "\u{2026}";
    /// Shorter pieces say too little to be worth sending.
    const SHORTEST_CUT: usize = 80;
    let room = room.checked_sub(HEADING.len())?;
    let asks: Vec<&str> = asks
        .iter()
        .map(|a| a.trim())
        .filter(|a| !a.is_empty())
        .collect();
    let taken = |asks: &[&str], cut: usize| {
        asks.iter()
            .map(|a| BULLET.len() + a.len().min(cut) + CUT_MARK.len())
            .sum::<usize>()
    };
    let first = (0..asks.len()).find(|&ix| taken(&asks[ix..], SHORTEST_CUT) <= room)?;
    let asks = &asks[first..];
    let (mut cut, mut too_long) = (SHORTEST_CUT, room + 1);
    while cut + 1 < too_long {
        let middle = usize::midpoint(cut, too_long);
        if taken(asks, middle) <= room {
            cut = middle;
        } else {
            too_long = middle;
        }
    }
    let mut told = HEADING.to_owned();
    for ask in asks {
        told.push_str(BULLET);
        told.push_str(&ask[..ask.floor_char_boundary(cut)]);
        if ask.len() > cut {
            told.push_str(CUT_MARK);
        }
    }
    Some(told)
}

/// Whether the end of `text` is one piece repeated over and over: a model that lost its way
/// and would write the same lines until the context is full.
pub fn repeating(text: &str) -> bool {
    /// A loop is at least this long, so a ruler of dashes or a short table row does not
    /// count.
    const SPAN: usize = 1200;
    const LONGEST: usize = 400;
    const TIMES: usize = 3;
    let bytes = text.as_bytes();
    (1..=LONGEST).any(|period| {
        let span = (period * TIMES).max(SPAN.div_ceil(period) * period);
        if span > bytes.len() {
            return false;
        }
        let tail = &bytes[bytes.len() - span..];
        tail[period..] == tail[..span - period]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turns(roles_and_lens: &[(Role, usize)]) -> Vec<Turn> {
        roles_and_lens
            .iter()
            .map(|&(role, len)| Turn { role, len })
            .collect()
    }

    #[test]
    fn a_trim_drops_many_turns_and_starts_at_a_question() {
        use Role::{Assistant as A, User as U};
        // Ten turns of 1000 bytes, one token per 4 bytes: 2500 tokens with no instructions.
        let t = turns(&[
            (U, 1000),
            (A, 1000),
            (U, 1000),
            (A, 1000),
            (U, 1000),
            (A, 1000),
            (U, 1000),
            (A, 1000),
            (U, 1000),
            (A, 1000),
        ]);
        // Room for 2000: the aim is 1200 tokens, about 4800 bytes.
        let start = trim_point(&t, 0, 2500, 2000).unwrap();
        assert_eq!(t[start].role, U);
        assert_eq!(start, 6);
        // The instructions count against the room too.
        assert_eq!(trim_point(&t, 2000, 3000, 2000), Some(8));
    }

    #[test]
    fn a_question_too_long_for_the_context_cannot_be_trimmed() {
        use Role::{Assistant as A, User as U};
        let t = turns(&[(U, 100), (A, 100), (U, 10_000)]);
        assert_eq!(trim_point(&t, 0, 2550, 2000), None);
        assert_eq!(trim_point(&turns(&[(A, 10)]), 0, 3, 2000), None);
        // The last question alone fits: everything before it goes.
        assert_eq!(trim_point(&t, 0, 2550, 2600), Some(2));
    }

    #[test]
    fn earlier_asks_are_kept_whole_until_they_do_not_fit() {
        let room = asks_room(4096);
        assert_eq!(room, 1636);
        assert_eq!(earlier_asks(&[], room), None);
        assert_eq!(earlier_asks(&[" \n"], room), None);
        let told = earlier_asks(&[" I am Marina.\n", "My son is Lev."], room).unwrap();
        assert!(told.ends_with("the user wrote:\n- I am Marina.\n- My son is Lev."));

        // The paste is cut, the short ones stay whole.
        let paste = "\u{457}".repeat(5000);
        let told = earlier_asks(&["I am Marina.", &paste, "My son is Lev."], room).unwrap();
        assert!(told.contains("- I am Marina.\n- \u{457}"));
        assert!(told.ends_with("\u{457}\u{2026}\n- My son is Lev."));
        assert!((room - 20..=room).contains(&told.len()), "{}", told.len());

        // More of them than there is room for: the oldest go.
        let many: Vec<String> = (0..100)
            .map(|i| format!("{i:03} {}", "x".repeat(200)))
            .collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let told = earlier_asks(&many, room).unwrap();
        assert!(!told.contains("- 080 ") && told.contains("- 090 ") && told.contains("- 099 "));
        assert!(told.len() <= room);
        let told = earlier_asks(&["ok"; 1000], room).unwrap();
        assert!(told.len() <= room);
        for room in [0, 90, 120] {
            assert_eq!(earlier_asks(&[&paste], room), None);
        }
    }

    #[test]
    fn the_reply_keeps_room_for_its_thinking() {
        let off = ThinkingArg::Enabled {
            on: false,
            budget: None,
        };
        let low = ThinkingArg::Enabled {
            on: true,
            budget: Some(1024),
        };
        let high = ThinkingArg::Enabled {
            on: true,
            budget: None,
        };
        assert_eq!(reply_room(32_768, off), 2048);
        assert_eq!(reply_room(32_768, low), 3072);
        assert_eq!(reply_room(32_768, high), 8192);
        assert_eq!(reply_room(4096, high), 2048);
        assert_eq!(reply_room(32_768, ThinkingArg::Effort("low")), 8192);
    }

    #[test]
    fn a_reply_goes_on_only_when_it_leaves_room_itself() {
        assert!(room_to_go_on(4096, 1000, 4000, 4000));
        assert!(!room_to_go_on(4096, 3500, 14_000, 14_000));
        // A short answer after long thinking, which is not sent back.
        assert!(room_to_go_on(4096, 3500, 14_000, 1000));
        // The end of a long reply that went on once already.
        assert!(!room_to_go_on(4096, 500, 2000, 14_000));
        assert!(!room_to_go_on(4096, 10, 0, 2_000_000));
    }

    #[test]
    fn a_loop_is_noticed_and_ordinary_text_is_not() {
        let mut text = "A long and varied answer about rivers, ".repeat(2);
        text.push_str("Привет, мир. ");
        assert!(!repeating(&text));
        text.push_str(&"The answer is 42.\n".repeat(100));
        assert!(repeating(&text));
        let paragraph = "This paragraph is three hundred bytes long or so, and a model stuck \
                         in a loop writes it again and again, word for word, until the \
                         context is full and the reply stops. It is long enough that four \
                         copies make more than twelve hundred bytes in all, past the span. ";
        assert!(repeating(&paragraph.repeat(5)));
        assert!(!repeating(paragraph));
        // A Markdown table row or a ruler is short, even when it repeats.
        assert!(!repeating(&format!("intro\n{}", "|---|---|\n".repeat(20))));
        assert!(!repeating(&"-".repeat(100)));
    }
}
