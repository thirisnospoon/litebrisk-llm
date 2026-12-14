//! Chats on a server the user added (ADR 0016): its model list and its replies.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use net::{Cancel, Net, Url};
use serde_json::{Value, json};

use crate::chat::{ChatError, Delta, Finished, Message, State, read_line};

/// A server may take a while to load a model before its first word.
const IDLE: Duration = Duration::from_secs(120);
/// The most models kept from a server's list, and the longest id.
pub const MAX_REMOTE_MODELS: usize = 200;
const MAX_MODEL_ID: usize = 200;
/// A model list larger than this is not one.
const MAX_LIST: usize = 4 * 1024 * 1024;

/// A model on a server, and how to reach it.
#[derive(Debug, Clone)]
pub struct RemoteModel {
    pub base: Url,
    pub key: Option<String>,
    pub model: String,
}

/// The ids of the models the server at `base` lists, in its order.
pub fn remote_models(
    net: &Net,
    base: &Url,
    key: Option<String>,
) -> impl Future<Output = Result<Vec<String>, ChatError>> + use<> {
    let list = net.remote_get(base, "models", key, MAX_LIST, Duration::from_secs(20));
    async move {
        let body = list.await?;
        parse_models(&body)
            .ok_or_else(|| ChatError::Runtime("the server's model list could not be read".into()))
    }
}

fn parse_models(body: &[u8]) -> Option<Vec<String>> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let data = value["data"].as_array()?;
    let mut ids: Vec<String> = Vec::new();
    for entry in data {
        let Some(id) = entry["id"].as_str() else {
            continue;
        };
        // Bidirectional overrides could make one id read as another in the model list.
        let printable = !id.is_empty()
            && id.chars().count() <= MAX_MODEL_ID
            && !id
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'));
        if printable && !ids.iter().any(|known| known == id) {
            ids.push(id.to_owned());
            if ids.len() == MAX_REMOTE_MODELS {
                break;
            }
        }
    }
    Some(ids)
}

/// Asks the server for a reply to `messages`, text only. `on_delta` gets each piece on the
/// network thread. Cancelling closes the connection.
pub fn remote_reply<D>(
    net: &Net,
    remote: &RemoteModel,
    messages: &[Message],
    temperature: f64,
    on_delta: D,
    cancel: &Cancel,
) -> impl Future<Output = Result<Finished, ChatError>> + use<D>
where
    D: Fn(Delta) + Send + 'static,
{
    let body = serde_json::to_vec(&request(&remote.model, messages, temperature));
    let state = Arc::new(Mutex::new(State::default()));
    let seen = state.clone();
    let mut received = 0usize;
    let stream = body.map(|body| {
        net.remote_stream(
            &remote.base,
            "chat/completions",
            remote.key.clone(),
            body,
            IDLE,
            move |line| {
                let mut state = seen.lock().unwrap_or_else(|e| e.into_inner());
                // A server that never stops would fill memory and the chat.
                received = received.saturating_add(line.len());
                if received > MAX_STREAM {
                    state.error = Some("the server's reply grew past 16 MB and was stopped".into());
                    return false;
                }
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
        // Some servers end the stream without `[DONE]`; the finish reason is enough.
        state.finish.ok_or(ChatError::Incomplete)
    }
}

/// The most a remote reply's stream may carry, events included.
const MAX_STREAM: usize = 16 << 20;

/// Only what every OpenAI-compatible server reads: others refuse fields they do not know.
fn request(model: &str, messages: &[Message], temperature: f64) -> Value {
    let messages: Vec<Message> = messages
        .iter()
        .map(|m| Message::text(m.role, m.content.clone()))
        .collect();
    json!({
        "model": model,
        "messages": messages,
        "stream": true,
        "temperature": temperature.clamp(0.0, 2.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::Role;

    #[test]
    fn the_model_list_is_bounded_and_clean() {
        let body = br#"{"object":"list","data":[{"id":"qwen3"},{"id":"qwen3"},
            {"id":""},{"id":"bad\u0007id"},{"id":"gpt\u202ednuoy"},{"name":"no id"},{"id":"llama-3.1-8b"}]}"#;
        assert_eq!(parse_models(body).unwrap(), ["qwen3", "llama-3.1-8b"]);
        let many = format!(
            r#"{{"data":[{}]}}"#,
            (0..300)
                .map(|i| format!(r#"{{"id":"m{i}"}}"#))
                .collect::<Vec<_>>()
                .join(",")
        );
        assert_eq!(
            parse_models(many.as_bytes()).unwrap().len(),
            MAX_REMOTE_MODELS
        );
        assert!(parse_models(b"<html>").is_none());
        assert!(parse_models(br#"{"data":"x"}"#).is_none());
    }

    #[test]
    fn requests_carry_only_standard_fields_and_no_images() {
        let mut message = Message::text(Role::User, "Hi".into());
        message.images.push(Arc::from(&b"jpeg"[..]));
        let body = request("m", &[message], 7.0);
        assert_eq!(body["model"], "m");
        assert_eq!(body["temperature"], 2.0);
        assert_eq!(body["messages"][0]["content"], "Hi");
        let keys: Vec<&String> = body.as_object().unwrap().keys().collect();
        assert_eq!(keys.len(), 4);
    }
}
