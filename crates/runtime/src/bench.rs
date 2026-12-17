//! Measuring how fast a loaded model reads and writes on this computer (ADR 0015).

use net::{Cancel, Net};
use serde_json::{Value, json};

use crate::Server;
use crate::chat::ChatError;
use crate::context::post_json;

/// Tokens each reply is cut at.
const WRITE: u32 = 128;

/// About 500 tokens with any tokenizer: plain prose, the same for every model, sent without
/// a chat template, to time reading.
const PROMPT: &str = "The river town woke slowly. Fishermen pulled their boats onto the \
    gravel, a baker opened the shutters of a narrow shop, and the first bus of the day \
    turned by the bridge with its lights still on. On the hill above the town the old \
    observatory kept its dome closed against the damp. Its last astronomer had left forty \
    years before, but a group of teachers still climbed the steps on clear winter nights \
    to show children the rings of Saturn and the craters along the edge of the Moon. ";

/// What the model is asked to write, in chat: code, an explanation and a story, because a
/// helper guesses each differently (ADR 0021).
const ASKS: [&str; 3] = [
    "Write a Python function that parses a CSV file of orders and returns the total \
     revenue per customer, with type hints and a docstring.",
    "Explain how a hash map works and when its lookups become slow.",
    "Write a short story of about 200 words about a lighthouse keeper.",
];

/// How fast a loaded model ran, as the runtime timed it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Speed {
    /// Tokens per second reading a 500-token message.
    pub read: f64,
    /// Tokens per second writing replies.
    pub write: f64,
    /// Milliseconds from a 500-token message to the first token of the reply.
    pub first_word_ms: u32,
    /// Tokens the helper guessed and how many of them were kept, when there is one.
    pub guesses: Option<(u32, u32)>,
}

/// Times reading a fixed message, then three chat replies of at most [`WRITE`] tokens,
/// after a short warm-up.
pub fn measure_speed(
    net: &Net,
    server: &Server,
    cancel: &Cancel,
) -> impl Future<Output = Result<Speed, ChatError>> + use<> {
    let net = net.clone();
    let (port, key) = (server.port(), server.key().to_owned());
    let cancel = cancel.clone();
    async move {
        let post = async |path, body| post_json(&net, port, &key, path, body, &cancel).await;
        post("/completion", read_body(8)).await?;
        let read = post("/completion", read_body(1)).await?;
        let mut replies = Vec::with_capacity(ASKS.len());
        for ask in ASKS {
            replies.push(post("/v1/chat/completions", chat_body(ask)).await?);
        }
        speed(&read, &replies)
            .ok_or_else(|| ChatError::Runtime("the runtime did not say how fast it ran".into()))
    }
}

fn read_body(tokens: u32) -> Vec<u8> {
    let request = json!({
        "prompt": PROMPT.repeat(5),
        "n_predict": tokens,
        "cache_prompt": false,
        "temperature": 0.0,
        "seed": 1,
        "stream": false,
    });
    // A `Value` built here always serializes.
    serde_json::to_vec(&request).unwrap_or_default()
}

fn chat_body(ask: &str) -> Vec<u8> {
    let request = json!({
        "messages": [{"role": "user", "content": ask}],
        "max_tokens": WRITE,
        "temperature": 0.7,
        "seed": 7,
        "cache_prompt": false,
        "chat_template_kwargs": {"enable_thinking": false},
        "stream": false,
    });
    serde_json::to_vec(&request).unwrap_or_default()
}

fn speed(read: &Value, replies: &[Value]) -> Option<Speed> {
    let rate = |t: &Value, key: &str| t[key].as_f64().filter(|r| r.is_finite() && *r > 0.0);
    let count = |t: &Value, key: &str| t[key].as_u64().and_then(|n| u32::try_from(n).ok());
    let timings = &read["timings"];
    let first = rate(timings, "prompt_ms")? + rate(timings, "predicted_ms")?;
    let (mut tokens, mut ms) = (0u64, 0f64);
    let (mut guessed, mut kept) = (0u32, 0u32);
    for reply in replies {
        let t = &reply["timings"];
        tokens += u64::from(count(t, "predicted_n").filter(|n| *n > 0)?);
        ms += rate(t, "predicted_ms")?;
        guessed = guessed.saturating_add(count(t, "draft_n").unwrap_or(0));
        kept = kept.saturating_add(count(t, "draft_n_accepted").unwrap_or(0));
    }
    Some(Speed {
        read: rate(timings, "prompt_per_second")?,
        write: tokens as f64 * 1000.0 / ms,
        first_word_ms: first.min(f64::from(u32::MAX)) as u32,
        guesses: (guessed > 0).then_some((guessed, kept.min(guessed))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timed(n: u64, ms: f64, drafts: Option<(u64, u64)>) -> Value {
        let mut t = json!({"predicted_n": n, "predicted_ms": ms});
        if let Some((guessed, kept)) = drafts {
            t["draft_n"] = json!(guessed);
            t["draft_n_accepted"] = json!(kept);
        }
        json!({ "timings": t })
    }

    fn read() -> Value {
        json!({"timings": {
            "prompt_n": 500, "prompt_ms": 800.0, "prompt_per_second": 625.0,
            "predicted_n": 1, "predicted_ms": 150.0, "predicted_per_second": 6.7,
        }})
    }

    #[test]
    fn the_runtime_timings_make_one_speed() {
        let replies = [
            timed(128, 10_000.0, None),
            timed(128, 20_000.0, None),
            timed(64, 10_000.0, None),
        ];
        assert_eq!(
            speed(&read(), &replies),
            Some(Speed {
                read: 625.0,
                write: 8.0,
                first_word_ms: 950,
                guesses: None,
            })
        );
        let helped = [
            timed(128, 10_000.0, Some((100, 70))),
            timed(128, 10_000.0, Some((50, 60))),
        ];
        assert_eq!(speed(&read(), &helped).unwrap().guesses, Some((150, 130)));
    }

    #[test]
    fn missing_or_odd_timings_are_no_speed() {
        let good = [timed(128, 10_000.0, None)];
        assert_eq!(speed(&json!({}), &good), None);
        for broken in [
            json!({}),
            json!({"timings": {"predicted_n": 0, "predicted_ms": 10.0}}),
            json!({"timings": {"predicted_n": 5, "predicted_ms": "slow"}}),
            json!({"timings": {"predicted_n": -1, "predicted_ms": 10.0}}),
            json!({"timings": {"predicted_n": 5, "predicted_ms": 0.0}}),
        ] {
            assert_eq!(
                speed(&read(), std::slice::from_ref(&broken)),
                None,
                "{broken}"
            );
        }
    }

    #[test]
    fn the_requests_are_fixed_and_uncached() {
        let request: Value = serde_json::from_slice(&read_body(1)).unwrap();
        assert_eq!(request["n_predict"], 1);
        assert_eq!(request["cache_prompt"], false);
        assert!(request["prompt"].as_str().unwrap().len() > 2000);
        let request: Value = serde_json::from_slice(&chat_body(ASKS[0])).unwrap();
        assert_eq!(request["max_tokens"], 128);
        assert_eq!(request["cache_prompt"], false);
        assert_eq!(request["chat_template_kwargs"]["enable_thinking"], false);
        assert_eq!(request["messages"][0]["role"], "user");
    }
}
