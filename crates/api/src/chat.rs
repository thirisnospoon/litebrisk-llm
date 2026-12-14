//! Chat requests from callers, checked and rebuilt for the runtime, and the runtime's answer
//! rewritten for the caller.

use serde::Deserialize;
use serde_json::{Map, Value, json};

/// More messages than any context holds.
pub(crate) const MAX_MESSAGES: usize = 4096;
const MAX_STOPS: usize = 4;
const MAX_STOP_LEN: usize = 256;
/// The longest model id a caller may send.
const MAX_MODEL_ID: usize = 256;

/// Ids for models, in the order given, from their file paths: the file name without
/// `.gguf`, in lower case, with `-2`, `-3` and so on after a name already taken.
pub fn model_ids<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for path in paths {
        let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
        let lower = name.to_lowercase();
        let stem = lower.strip_suffix(".gguf").unwrap_or(&lower).trim();
        let stem = if stem.is_empty() { "model" } else { stem };
        let mut id = stem.to_owned();
        let mut n = 2;
        while ids.contains(&id) {
            id = format!("{stem}-{n}");
            n += 1;
        }
        ids.push(id);
    }
    ids
}

#[derive(Debug, Deserialize)]
struct Request {
    #[serde(default)]
    model: Option<String>,
    messages: Vec<InMessage>,
    #[serde(default)]
    stream: Option<bool>,
    #[serde(default)]
    stream_options: Option<StreamOptions>,
    temperature: Option<f64>,
    top_p: Option<f64>,
    max_tokens: Option<u32>,
    max_completion_tokens: Option<u32>,
    stop: Option<Stop>,
    seed: Option<i64>,
    presence_penalty: Option<f64>,
    frequency_penalty: Option<f64>,
    #[serde(default)]
    tools: Option<Value>,
    #[serde(default)]
    tool_choice: Option<Value>,
    #[serde(default)]
    parallel_tool_calls: Option<bool>,
    #[serde(default)]
    response_format: Option<Value>,
    #[serde(default)]
    functions: Option<Value>,
    #[serde(default)]
    function_call: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct StreamOptions {
    #[serde(default)]
    include_usage: bool,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Stop {
    One(String),
    Many(Vec<String>),
}

#[derive(Debug, Deserialize)]
struct InMessage {
    role: String,
    #[serde(default)]
    content: Option<Content>,
    #[serde(default)]
    tool_calls: Option<Value>,
    #[serde(default)]
    tool_call_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Content {
    Text(String),
    Parts(Vec<Part>),
}

#[derive(Debug, Deserialize)]
struct Part {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: Option<String>,
}

/// A request that passed the checks.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Chat {
    /// The model the caller named; `None` when it named none.
    pub(crate) model: Option<String>,
    pub(crate) stream: bool,
    /// The body for the runtime.
    pub(crate) upstream: Value,
}

/// Checks a caller's request and builds the one the runtime gets. The error is the message
/// for a 400 answer.
pub(crate) fn parse(body: &[u8]) -> Result<Chat, String> {
    let request: Request =
        serde_json::from_slice(body).map_err(|e| format!("the request is not valid: {e}"))?;
    if is_present(request.functions.as_ref()) || is_present(request.function_call.as_ref()) {
        return Err("functions and function_call are not supported; use tools".into());
    }
    let mut budget = crate::tools::Budget::default();
    let tools = match request.tools.as_ref().filter(|t| is_present(Some(t))) {
        Some(tools) => Some(crate::tools::tools(tools, &mut budget)?),
        None => None,
    };
    if request.messages.is_empty() {
        return Err("`messages` is empty".into());
    }
    if request.messages.len() > MAX_MESSAGES {
        return Err(format!("more than {MAX_MESSAGES} messages"));
    }
    let mut messages = Vec::with_capacity(request.messages.len());
    for (i, message) in request.messages.into_iter().enumerate() {
        let role = match message.role.as_str() {
            "system" | "developer" => "system",
            "user" => "user",
            "assistant" => "assistant",
            "tool" => "tool",
            "function" => return Err("function messages are not supported; use tools".into()),
            _ => return Err(format!("messages[{i}] has an unknown role")),
        };
        let calls = match message.tool_calls.as_ref().filter(|c| is_present(Some(c))) {
            Some(_) if role != "assistant" => {
                return Err(format!(
                    "messages[{i}] has tool calls but is not the assistant's"
                ));
            }
            Some(calls) => Some(crate::tools::openai_calls(calls)?),
            None => None,
        };
        let call_id = match role {
            "tool" => Some(crate::tools::call_id(message.tool_call_id.as_deref())?),
            _ => None,
        };
        let text = match message.content {
            None => String::new(),
            Some(Content::Text(text)) => text,
            Some(Content::Parts(parts)) => {
                let mut text = String::new();
                for part in parts {
                    match (part.kind.as_str(), part.text) {
                        ("text", Some(t)) => text.push_str(&t),
                        ("text", None) => {}
                        _ => {
                            return Err(format!(
                                "messages[{i}] has a {} part; only text is supported",
                                part.kind.chars().take(32).collect::<String>()
                            ));
                        }
                    }
                }
                text
            }
        };
        let mut out = json!({ "role": role, "content": text });
        if let Some(calls) = calls {
            out["tool_calls"] = calls;
        }
        if let Some(id) = call_id {
            out["tool_call_id"] = id.into();
        }
        messages.push(out);
    }

    let model = request
        .model
        .map(|m| m.trim().to_owned())
        .filter(|m| !m.is_empty());
    if model.as_ref().is_some_and(|m| m.len() > MAX_MODEL_ID) {
        return Err("`model` is too long".into());
    }
    let stream = request.stream.unwrap_or(false);
    let mut upstream = Map::new();
    upstream.insert("messages".into(), Value::Array(messages));
    upstream.insert("stream".into(), stream.into());
    if stream {
        let usage = request.stream_options.is_some_and(|o| o.include_usage);
        upstream.insert("stream_options".into(), json!({ "include_usage": usage }));
    }
    let ranged = |name: &str, value: Option<f64>, min: f64, max: f64| match value {
        Some(v) if !(min..=max).contains(&v) => {
            Err(format!("`{name}` must be between {min} and {max}"))
        }
        v => Ok(v),
    };
    let numbers = [
        (
            "temperature",
            ranged("temperature", request.temperature, 0.0, 2.0)?,
        ),
        ("top_p", ranged("top_p", request.top_p, 0.0, 1.0)?),
        (
            "presence_penalty",
            ranged("presence_penalty", request.presence_penalty, -2.0, 2.0)?,
        ),
        (
            "frequency_penalty",
            ranged("frequency_penalty", request.frequency_penalty, -2.0, 2.0)?,
        ),
    ];
    for (name, value) in numbers {
        if let Some(v) = value {
            upstream.insert(name.into(), v.into());
        }
    }
    match request.max_completion_tokens.or(request.max_tokens) {
        Some(0) => return Err("`max_tokens` must be at least 1".into()),
        Some(n) => {
            upstream.insert("max_tokens".into(), n.into());
        }
        None => {}
    }
    if let Some(stop) = request.stop {
        let stops = match stop {
            Stop::One(s) => vec![s],
            Stop::Many(v) => v,
        };
        if stops.len() > MAX_STOPS || stops.iter().any(|s| s.len() > MAX_STOP_LEN) {
            return Err(format!(
                "`stop` takes at most {MAX_STOPS} strings of at most {MAX_STOP_LEN} bytes"
            ));
        }
        upstream.insert("stop".into(), stops.into());
    }
    if let Some(seed) = request.seed {
        upstream.insert("seed".into(), seed.into());
    }
    if tools.is_none() && request.tool_choice.as_ref().is_some_and(|c| !c.is_null()) {
        return Err("tool_choice needs tools".into());
    }
    if let Some((tools, names)) = tools {
        if let Some(choice) = request.tool_choice.as_ref().filter(|c| !c.is_null()) {
            upstream.insert(
                "tool_choice".into(),
                crate::tools::tool_choice(choice, &names)?,
            );
        }
        upstream.insert("tools".into(), tools);
        if let Some(parallel) = request.parallel_tool_calls {
            upstream.insert("parallel_tool_calls".into(), parallel.into());
        }
    }
    if let Some(format) = request.response_format.as_ref().filter(|f| !f.is_null())
        && let Some(format) = crate::tools::response_format(format, &mut budget)?
    {
        upstream.insert("response_format".into(), format);
    }
    // What the runtime already read of the conversation is read again only where it changed.
    upstream.insert("cache_prompt".into(), true.into());
    Ok(Chat {
        model,
        stream,
        upstream: Value::Object(upstream),
    })
}

/// `null`, an empty list and an empty object count as absent: some clients always send the
/// field.
fn is_present(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        Some(_) => true,
    }
}

/// One line of the runtime's streamed answer, as the caller gets it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Line {
    /// Write this, then go on.
    Event(String),
    /// The answer is complete: write this and stop.
    Done(String),
    /// Nothing to write.
    Skip,
    /// The runtime sent something that is not an answer.
    Broken,
}

/// Rewrites a line of a streamed answer: each `data:` event is parsed and its `model` set to
/// the caller's id.
pub(crate) fn stream_line(line: &[u8], model: &str) -> Line {
    let Ok(text) = std::str::from_utf8(line) else {
        return Line::Broken;
    };
    let text = text.trim_end();
    if text.is_empty() || text.starts_with(':') {
        return Line::Skip;
    }
    // The runtime reports a failure during a stream as an `error:` event; callers expect
    // it as data.
    if let Some(error) = text.strip_prefix("error:") {
        return match rewrite(error.trim_start().as_bytes(), model) {
            Some(json) => Line::Done(format!("data: {json}\n\n")),
            None => Line::Broken,
        };
    }
    let Some(data) = text.strip_prefix("data:") else {
        return Line::Skip;
    };
    let data = data.trim_start();
    if data == "[DONE]" {
        return Line::Done("data: [DONE]\n\n".into());
    }
    match rewrite(data.as_bytes(), model) {
        Some(json) => Line::Event(format!("data: {json}\n\n")),
        None => Line::Broken,
    }
}

/// A complete JSON answer with its `model` set to the caller's id; `None` if it is not a
/// JSON object.
pub(crate) fn rewrite(json: &[u8], model: &str) -> Option<String> {
    let mut value: Value = serde_json::from_slice(json).ok()?;
    let object = value.as_object_mut()?;
    if object.contains_key("model") {
        object.insert("model".into(), model.into());
    }
    serde_json::to_string(&value).ok()
}

/// The message of an error answer from the runtime, made safe to pass on: one line, no
/// control characters, at most 300 characters.
pub(crate) fn runtime_message(body: &str) -> String {
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.pointer("/error/message")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| body.to_owned());
    let clean: String = message
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(300)
        .collect();
    clean.trim().to_owned()
}

/// An OpenAI-style error body.
pub(crate) fn error_body(kind: &str, message: &str) -> String {
    json!({ "error": { "message": message, "type": kind, "param": null, "code": kind } })
        .to_string()
}
