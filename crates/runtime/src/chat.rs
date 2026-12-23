//! A streamed chat reply from the server's OpenAI-compatible endpoint.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use net::{Cancel, LocalError, LocalPost, Net};
use serde::Serialize;
use serde_json::Value;

use crate::Server;

/// The server sends a token every few milliseconds while it generates, but reading a long
/// prompt on a slow processor can take minutes before the first one.
const IDLE: Duration = Duration::from_secs(300);
/// Thinking at a low temperature goes round in circles: Qwen3 and others ask for at least
/// this while the model thinks, whatever style the answer is in.
const THINKING_TEMPERATURE: f64 = 0.6;

/// How the model is asked to answer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sampling {
    pub temperature: f64,
    pub thinking: ThinkingArg,
}

/// What the request says about thinking, in the terms the model's chat template reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThinkingArg {
    /// Nothing: the template's own default.
    Default,
    /// `enable_thinking` (Qwen3), with at most `budget` tokens of thinking when on; the
    /// server ends the thinking there and the model answers.
    Enabled { on: bool, budget: Option<u32> },
    /// `reasoning_effort` (gpt-oss): "low", "medium" or "high".
    Effort(&'static str),
}

impl ThinkingArg {
    fn kwargs(self) -> Option<Value> {
        match self {
            ThinkingArg::Default => None,
            ThinkingArg::Enabled { on, .. } => Some(serde_json::json!({ "enable_thinking": on })),
            ThinkingArg::Effort(level) => Some(serde_json::json!({ "reasoning_effort": level })),
        }
    }

    /// Whether the model is asked to think. With the template's default it may, but the
    /// app cannot tell.
    fn thinks(self) -> bool {
        matches!(
            self,
            ThinkingArg::Enabled { on: true, .. } | ThinkingArg::Effort(_)
        )
    }

    fn budget(self) -> Option<u32> {
        match self {
            ThinkingArg::Enabled { on: true, budget } => budget,
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub role: Role,
    pub content: String,
    /// JPEG images, sent after the text when the model reads images (ADR 0014).
    pub images: Vec<Arc<[u8]>>,
}

impl Message {
    pub fn text(role: Role, content: String) -> Self {
        Self {
            role,
            content,
            images: Vec::new(),
        }
    }
}

/// Plain text as a string; with images, the OpenAI form: a list of parts, the text first,
/// then each image as a `data:` URL, so the runtime reads bytes and never a path or address.
impl Serialize for Message {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use base64::Engine;
        use serde::ser::SerializeMap;

        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry("role", &self.role)?;
        if self.images.is_empty() {
            map.serialize_entry("content", &self.content)?;
        } else {
            let mut parts = Vec::with_capacity(self.images.len() + 1);
            if !self.content.is_empty() {
                parts.push(serde_json::json!({ "type": "text", "text": self.content }));
            }
            for image in &self.images {
                let data = base64::engine::general_purpose::STANDARD.encode(image);
                parts.push(serde_json::json!({
                    "type": "image_url",
                    "image_url": { "url": format!("data:image/jpeg;base64,{data}") },
                }));
            }
            map.serialize_entry("content", &parts)?;
        }
        map.end()
    }
}

/// A piece of the reply as it arrives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delta {
    /// Text the model marked as its thinking, kept apart by the runtime.
    Reasoning(String),
    Content(String),
    /// How far the server has read the conversation before it starts the reply: `done` of
    /// `total` tokens, `cached` of which it had read before.
    Reading {
        done: u32,
        total: u32,
        cached: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Finished {
    /// The context filled up before the model finished.
    pub cut_short: bool,
    pub tokens_per_second: Option<f64>,
    /// Tokens of the context the conversation and the reply take.
    pub context_used: Option<u32>,
    /// The tokens written, thinking included.
    pub written: Option<u32>,
}

#[derive(Debug, thiserror::Error)]
pub enum ChatError {
    #[error("{0}")]
    Runtime(String),
    #[error("the reply ended without its last part")]
    Incomplete,
    #[error(transparent)]
    Local(#[from] LocalError),
    #[error(transparent)]
    Remote(#[from] net::RemoteError),
}

#[derive(Debug, Default)]
pub(crate) struct State {
    pub(crate) finish: Option<Finished>,
    done: bool,
    pub(crate) error: Option<String>,
}

/// Asks the server for a reply to `messages`. `on_delta` gets each piece on the network
/// thread. Cancelling closes the connection, and the server stops generating.
pub fn reply<D>(
    net: &Net,
    server: &Server,
    messages: &[Message],
    sampling: Sampling,
    on_delta: D,
    cancel: &Cancel,
) -> impl Future<Output = Result<Finished, ChatError>> + use<D>
where
    D: Fn(Delta) + Send + 'static,
{
    let body = serde_json::to_vec(&request(messages, sampling));
    let state = Arc::new(Mutex::new(State::default()));
    let seen = state.clone();
    let stream = body.map(|body| {
        let post = LocalPost {
            port: server.port(),
            path: "/v1/chat/completions",
            bearer: server.key().to_owned(),
            body,
            idle: IDLE,
        };
        net.local_stream(
            post,
            move |line| {
                let mut state = seen.lock().unwrap_or_else(|e| e.into_inner());
                read_line(line, &mut state, &on_delta)
            },
            cancel,
        )
    });
    async move {
        let stream = stream.map_err(|e| ChatError::Runtime(e.to_string()))?;
        let result = stream.await;
        let state = std::mem::take(&mut *state.lock().unwrap_or_else(|e| e.into_inner()));
        if let Some(message) = state.error {
            return Err(ChatError::Runtime(message));
        }
        result?;
        match state.finish {
            Some(finish) if state.done => Ok(finish),
            _ => Err(ChatError::Incomplete),
        }
    }
}

#[derive(Serialize)]
struct Request<'a> {
    messages: &'a [Message],
    stream: bool,
    temperature: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    chat_template_kwargs: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking_budget_tokens: Option<u32>,
    return_progress: bool,
}

/// The other sampling settings are left to the server, which takes the ones the model's
/// author wrote in the file (`general.sampling.*`) and its own defaults for the rest.
fn request(messages: &[Message], sampling: Sampling) -> Request<'_> {
    Request {
        messages,
        stream: true,
        // Out-of-range values come only from a bug; the server would refuse them.
        temperature: if sampling.thinking.thinks() {
            sampling.temperature.clamp(THINKING_TEMPERATURE, 2.0)
        } else {
            sampling.temperature.clamp(0.0, 2.0)
        },
        chat_template_kwargs: sampling.thinking.kwargs(),
        thinking_budget_tokens: sampling.thinking.budget(),
        return_progress: true,
    }
}

/// One line of the event stream. Returns `false` once the stream is over.
pub(crate) fn read_line(line: &[u8], state: &mut State, on_delta: &impl Fn(Delta)) -> bool {
    // `data:` may or may not be followed by a space.
    let Some(data) = line.strip_prefix(b"data:") else {
        // Blank separators and comments.
        return true;
    };
    let data = data.trim_ascii();
    if data == b"[DONE]" {
        state.done = true;
        return false;
    }
    let Ok(event) = serde_json::from_slice::<Value>(data) else {
        state.error = Some("the server sent a reply that could not be read".into());
        return false;
    };
    if let Some(error) = event.get("error").filter(|e| !e.is_null()) {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("the server reported an error");
        state.error = Some(message.chars().take(500).collect());
        return false;
    }
    let progress = &event["prompt_progress"];
    let count = |key: &str| progress[key].as_u64().and_then(|n| u32::try_from(n).ok());
    if let (Some(done), Some(total)) = (count("processed"), count("total")) {
        on_delta(Delta::Reading {
            done: done.min(total),
            total,
            cached: count("cache").unwrap_or(0).min(total),
        });
    }
    let choice = &event["choices"][0];
    let delta = &choice["delta"];
    if let Some(text) = delta["reasoning_content"]
        .as_str()
        .filter(|t| !t.is_empty())
    {
        on_delta(Delta::Reasoning(text.to_owned()));
    }
    if let Some(text) = delta["content"].as_str().filter(|t| !t.is_empty()) {
        on_delta(Delta::Content(text.to_owned()));
    }
    if let Some(reason) = choice["finish_reason"].as_str() {
        state.finish = Some(Finished {
            cut_short: reason == "length",
            tokens_per_second: event["timings"]["predicted_per_second"]
                .as_f64()
                .filter(|t| t.is_finite() && *t >= 0.),
            context_used: ["prompt_n", "cache_n", "predicted_n"]
                .iter()
                .map(|key| event["timings"][key].as_u64())
                .sum::<Option<u64>>()
                .and_then(|n| u32::try_from(n).ok()),
            written: event["timings"]["predicted_n"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok()),
        });
    }
    true
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn thinking_goes_to_the_template_and_nothing_is_sent_by_default() {
        let messages = [Message::text(Role::User, "Hi".into())];
        let at = |temperature, thinking| {
            let r = request(
                &messages,
                Sampling {
                    temperature,
                    thinking,
                },
            );
            serde_json::to_value(r).unwrap()
        };
        let body = |thinking| at(9.0, thinking);
        let off = body(ThinkingArg::Enabled {
            on: false,
            budget: Some(5),
        });
        assert_eq!(off["chat_template_kwargs"]["enable_thinking"], false);
        assert_eq!(off["temperature"], 2.0);
        assert!(off.get("thinking_budget_tokens").is_none());
        let short = body(ThinkingArg::Enabled {
            on: true,
            budget: Some(1024),
        });
        assert_eq!(short["chat_template_kwargs"]["enable_thinking"], true);
        assert_eq!(short["thinking_budget_tokens"], 1024);
        // A precise answer still thinks warm enough not to loop.
        assert_eq!(at(0.2, ThinkingArg::Effort("low"))["temperature"], 0.6);
        assert_eq!(
            at(
                0.2,
                ThinkingArg::Enabled {
                    on: false,
                    budget: None
                }
            )["temperature"],
            0.2
        );
        let high = body(ThinkingArg::Effort("high"));
        assert_eq!(high["chat_template_kwargs"]["reasoning_effort"], "high");
        assert!(
            body(ThinkingArg::Default)
                .get("chat_template_kwargs")
                .is_none()
        );
    }

    fn run(lines: &[&str]) -> (State, Vec<Delta>) {
        let deltas = RefCell::new(Vec::new());
        let mut state = State::default();
        for line in lines {
            if !read_line(line.as_bytes(), &mut state, &|d| {
                deltas.borrow_mut().push(d)
            }) {
                break;
            }
        }
        (state, deltas.into_inner())
    }

    #[test]
    fn reads_thinking_text_and_the_end() {
        let (state, deltas) = run(&[
            r#"data: {"choices":[{"finish_reason":null,"index":0,"delta":{"role":"assistant","content":null}}]}"#,
            "",
            r#"data: {"choices":[{"finish_reason":null,"index":0,"delta":{"reasoning_content":"Okay"}}]}"#,
            r#"data: {"choices":[{"finish_reason":null,"index":0,"delta":{"content":"Hi"}}]}"#,
            r#"data: {"choices":[{"finish_reason":"stop","index":0,"delta":{}}],"timings":{"cache_n":0,"prompt_n":616,"predicted_n":15,"predicted_per_second":48.29}}"#,
            "data: [DONE]",
            r#"data: {"choices":[{"delta":{"content":"after the end"}}]}"#,
        ]);
        assert_eq!(
            deltas,
            [Delta::Reasoning("Okay".into()), Delta::Content("Hi".into())]
        );
        assert!(state.done);
        assert_eq!(
            state.finish,
            Some(Finished {
                cut_short: false,
                tokens_per_second: Some(48.29),
                context_used: Some(631),
                written: Some(15),
            })
        );
    }

    #[test]
    fn reading_progress_comes_before_the_reply() {
        let (_, deltas) = run(&[
            r#"data: {"choices":[{"finish_reason":null,"index":0,"delta":{"role":"assistant","content":null}}],"prompt_progress":{"total":616,"cache":100,"processed":300,"time_ms":0}}"#,
            r#"data: {"choices":[],"prompt_progress":{"total":616,"cache":0,"processed":9999}}"#,
        ]);
        assert_eq!(
            deltas,
            [
                Delta::Reading {
                    done: 300,
                    total: 616,
                    cached: 100
                },
                Delta::Reading {
                    done: 616,
                    total: 616,
                    cached: 0
                },
            ]
        );
    }

    #[test]
    fn a_full_context_is_reported() {
        let (state, _) = run(&[
            r#"data: {"choices":[{"finish_reason":"length","delta":{}}]}"#,
            "data: [DONE]",
        ]);
        assert!(state.finish.unwrap().cut_short);
    }

    #[test]
    fn an_error_in_the_stream_stops_it() {
        let (state, deltas) = run(&[
            r#"data: {"error":{"code":400,"message":"the request exceeds the available context size"}}"#,
            r#"data: {"choices":[{"delta":{"content":"x"}}]}"#,
        ]);
        assert!(deltas.is_empty());
        assert_eq!(
            state.error.as_deref(),
            Some("the request exceeds the available context size")
        );
    }

    #[test]
    fn junk_is_an_error_not_a_panic() {
        for line in ["data: {", "data: \u{ff}", "data: []", "data: 42"] {
            let (state, deltas) = run(&[line]);
            assert!(deltas.is_empty());
            assert!(state.error.is_some() || !state.done, "{line}");
        }
    }

    #[test]
    fn messages_serialize_as_the_api_expects() {
        let json = serde_json::to_string(&Message::text(Role::User, "Привет".into())).unwrap();
        assert_eq!(json, r#"{"role":"user","content":"Привет"}"#);
        let with_image = Message {
            role: Role::User,
            content: "What is it?".into(),
            images: vec![Arc::from(&b"\xff\xd8jpeg"[..])],
        };
        let value = serde_json::to_value(&with_image).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "role": "user",
                "content": [
                    { "type": "text", "text": "What is it?" },
                    { "type": "image_url", "image_url": { "url": "data:image/jpeg;base64,/9hqcGVn" } },
                ],
            })
        );
    }
}
