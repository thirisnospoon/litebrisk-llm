//! Measuring how fast a loaded model reads and writes on this computer (ADR 0015).

use net::{Cancel, Net};
use serde_json::{Value, json};

use crate::Server;
use crate::chat::ChatError;
use crate::context::post_json;

/// Tokens written in the measurement.
const WRITE: u32 = 128;

/// About 500 tokens with any tokenizer. Plain prose, the same for every model, sent without
/// a chat template so that every model gets the same work.
const PROMPT: &str = "The river town woke slowly. Fishermen pulled their boats onto the \
    gravel, a baker opened the shutters of a narrow shop, and the first bus of the day \
    turned by the bridge with its lights still on. On the hill above the town the old \
    observatory kept its dome closed against the damp. Its last astronomer had left forty \
    years before, but a group of teachers still climbed the steps on clear winter nights \
    to show children the rings of Saturn and the craters along the edge of the Moon. ";

/// How fast the model read the prompt and wrote its reply, in tokens per second, as the
/// runtime timed them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Speed {
    pub read: f64,
    pub write: f64,
}

/// Has the server read the fixed prompt and write [`WRITE`] tokens, after a short warm-up.
pub fn measure_speed(
    net: &Net,
    server: &Server,
    cancel: &Cancel,
) -> impl Future<Output = Result<Speed, ChatError>> + use<> {
    let net = net.clone();
    let (port, key) = (server.port(), server.key().to_owned());
    let cancel = cancel.clone();
    async move {
        post_json(&net, port, &key, "/completion", body(8), &cancel).await?;
        let answer = post_json(&net, port, &key, "/completion", body(WRITE), &cancel).await?;
        speed(&answer)
            .ok_or_else(|| ChatError::Runtime("the runtime did not say how fast it ran".into()))
    }
}

fn body(tokens: u32) -> Vec<u8> {
    let prompt = PROMPT.repeat(5);
    let request = json!({
        "prompt": prompt,
        "n_predict": tokens,
        "ignore_eos": true,
        "cache_prompt": false,
        "temperature": 0.0,
        "seed": 1,
        "stream": false,
    });
    // A `Value` built here always serializes.
    serde_json::to_vec(&request).unwrap_or_default()
}

fn speed(answer: &Value) -> Option<Speed> {
    let timings = &answer["timings"];
    let rate = |key: &str| timings[key].as_f64().filter(|r| r.is_finite() && *r > 0.0);
    Some(Speed {
        read: rate("prompt_per_second")?,
        write: rate("predicted_per_second")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_come_from_the_runtimes_timings() {
        let answer = json!({"content": "...", "timings": {
            "prompt_n": 512, "prompt_per_second": 622.8,
            "predicted_n": 128, "predicted_per_second": 175.1,
        }});
        assert_eq!(
            speed(&answer),
            Some(Speed {
                read: 622.8,
                write: 175.1
            })
        );
        for broken in [
            json!({}),
            json!({"timings": {"prompt_per_second": 10.0}}),
            json!({"timings": {"prompt_per_second": "fast", "predicted_per_second": 1.0}}),
            json!({"timings": {"prompt_per_second": 0.0, "predicted_per_second": 1.0}}),
        ] {
            assert_eq!(speed(&broken), None, "{broken}");
        }
    }

    #[test]
    fn the_request_writes_a_fixed_amount_without_the_cache() {
        let request: Value = serde_json::from_slice(&body(WRITE)).unwrap();
        assert_eq!(request["n_predict"], 128);
        assert_eq!(request["ignore_eos"], true);
        assert_eq!(request["cache_prompt"], false);
        assert!(request["prompt"].as_str().unwrap().len() > 2000);
    }
}
