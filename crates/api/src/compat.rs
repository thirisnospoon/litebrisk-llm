//! The keyless compatible style (docs/adr/0017-compatible-api.md): its requests rebuilt as
//! the runtime's chat requests, and the runtime's event stream rewritten as its lines.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::chat::MAX_MESSAGES;

const MAX_STOPS: usize = 4;
const MAX_STOP_LEN: usize = 256;
const MAX_MODEL_ID: usize = 256;
/// The release of the style this follows; programs read it to decide what to send.
pub(crate) const VERSION: &str = "0.9.0";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Chat,
    Generate,
}

#[derive(Debug, Deserialize)]
struct Request {
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    messages: Option<Vec<InMessage>>,
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    system: Option<String>,
    #[serde(default)]
    stream: Option<bool>,
    #[serde(default)]
    think: Option<Value>,
    #[serde(default)]
    options: Option<Options>,
    #[serde(default)]
    format: Option<Value>,
    #[serde(default)]
    tools: Option<Value>,
    #[serde(default)]
    images: Option<Value>,
    #[serde(default)]
    raw: Option<bool>,
    #[serde(default)]
    template: Option<String>,
    #[serde(default)]
    suffix: Option<String>,
}

#[derive(Debug, Deserialize)]
struct InMessage {
    role: String,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    images: Option<Value>,
    #[serde(default)]
    tool_calls: Option<Value>,
    #[serde(default)]
    tool_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Options {
    temperature: Option<f64>,
    top_p: Option<f64>,
    top_k: Option<u32>,
    min_p: Option<f64>,
    num_predict: Option<i64>,
    stop: Option<Vec<String>>,
    seed: Option<i64>,
    repeat_penalty: Option<f64>,
    presence_penalty: Option<f64>,
    frequency_penalty: Option<f64>,
}

/// A request that passed the checks.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Compat {
    pub(crate) model: Option<String>,
    pub(crate) stream: bool,
    /// The body for the runtime; `None` when there is nothing to answer, which these
    /// programs send to load a model ahead of use.
    pub(crate) upstream: Option<Value>,
}

/// The model a caller named, without the `:latest` these programs add.
pub(crate) fn model_name(name: Option<String>) -> Result<Option<String>, String> {
    let name = name
        .map(|m| {
            let m = m.trim();
            m.strip_suffix(":latest").unwrap_or(m).to_owned()
        })
        .filter(|m| !m.is_empty());
    if name.as_ref().is_some_and(|m| m.len() > MAX_MODEL_ID) {
        return Err("model is too long".into());
    }
    Ok(name)
}

/// The model `POST /api/show` asks about, under either of the names programs use.
pub(crate) fn show_model(body: &[u8]) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Show {
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        name: Option<String>,
    }
    let show: Show =
        serde_json::from_slice(body).map_err(|e| format!("the request is not valid: {e}"))?;
    model_name(show.model.or(show.name))?.ok_or_else(|| "model is required".into())
}

/// `null`, an empty list, an empty object and an empty string count as absent: some
/// programs always send the field.
fn is_present(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// Checks a request for `/api/chat` or `/api/generate` and builds the runtime's. The error
/// is the message for a 400 answer.
pub(crate) fn parse(body: &[u8], kind: Kind) -> Result<Compat, String> {
    let request: Request =
        serde_json::from_slice(body).map_err(|e| format!("the request is not valid: {e}"))?;
    let mut budget = crate::tools::Budget::default();
    let tools = match request.tools.as_ref().filter(|t| is_present(Some(t))) {
        Some(tools) => Some(crate::tools::tools(tools, &mut budget)?.0),
        None => None,
    };
    let format = match request.format.as_ref().filter(|f| is_present(Some(f))) {
        None => None,
        Some(Value::String(s)) if s == "json" => Some(json!({ "type": "json_object" })),
        Some(schema @ Value::Object(_)) => Some(json!({
            "type": "json_schema",
            "json_schema": { "schema": budget.schema(schema, "format")? },
        })),
        Some(_) => return Err("format must be \"json\" or a JSON schema".into()),
    };
    if is_present(request.images.as_ref()) {
        return Err("images are not supported; this API takes text only".into());
    }
    if request.raw == Some(true) {
        return Err("raw is not supported: the model's own template is always used".into());
    }
    if request.template.as_deref().is_some_and(|t| !t.is_empty())
        || request.suffix.as_deref().is_some_and(|s| !s.is_empty())
    {
        return Err("template and suffix are not supported".into());
    }
    let model = model_name(request.model)?;
    let stream = request.stream.unwrap_or(true);

    let mut messages = Vec::new();
    match kind {
        Kind::Chat => {
            let given = request.messages.unwrap_or_default();
            if given.len() > MAX_MESSAGES {
                return Err(format!("more than {MAX_MESSAGES} messages"));
            }
            // This style has no call ids: calls get `call_<n>`, unique in the conversation,
            // and tool messages answer them in order.
            let mut next_call = 0;
            let mut unanswered = std::collections::VecDeque::new();
            for (i, message) in given.into_iter().enumerate() {
                let role = match message.role.as_str() {
                    "system" => "system",
                    "user" => "user",
                    "assistant" => "assistant",
                    "tool" => "tool",
                    _ => return Err(format!("messages[{i}] has an unknown role")),
                };
                if is_present(message.images.as_ref()) {
                    return Err("images are not supported; this API takes text only".into());
                }
                let mut out =
                    json!({ "role": role, "content": message.content.unwrap_or_default() });
                match message.tool_calls.as_ref().filter(|c| is_present(Some(c))) {
                    Some(_) if role != "assistant" => {
                        return Err(format!(
                            "messages[{i}] has tool calls but is not the assistant's"
                        ));
                    }
                    Some(calls) => {
                        let calls = crate::tools::compat_calls(calls, &mut next_call)?;
                        unanswered.extend(
                            calls
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|c| c["id"].as_str().map(str::to_owned)),
                        );
                        out["tool_calls"] = calls;
                    }
                    None => {}
                }
                if role == "tool" {
                    if let Some(name) = message.tool_name.filter(|n| n.len() <= 64) {
                        out["name"] = name.into();
                    }
                    if let Some(id) = unanswered.pop_front() {
                        out["tool_call_id"] = id.into();
                    }
                }
                messages.push(out);
            }
        }
        Kind::Generate => {
            let prompt = request.prompt.unwrap_or_default();
            if !prompt.is_empty() {
                if let Some(system) = request.system.filter(|s| !s.is_empty()) {
                    messages.push(json!({ "role": "system", "content": system }));
                }
                messages.push(json!({ "role": "user", "content": prompt }));
            }
        }
    }
    if messages.is_empty() {
        return Ok(Compat {
            model,
            stream,
            upstream: None,
        });
    }

    let mut upstream = Map::new();
    upstream.insert("messages".into(), Value::Array(messages));
    // The runtime always streams; an answer the caller wants whole is gathered here.
    upstream.insert("stream".into(), true.into());
    let options = request.options.unwrap_or_default();
    let ranged = |name: &str, value: Option<f64>, min: f64, max: f64| match value {
        Some(v) if !(min..=max).contains(&v) => {
            Err(format!("{name} must be between {min} and {max}"))
        }
        v => Ok(v),
    };
    let numbers = [
        (
            "temperature",
            ranged("temperature", options.temperature, 0.0, 2.0)?,
        ),
        ("top_p", ranged("top_p", options.top_p, 0.0, 1.0)?),
        ("min_p", ranged("min_p", options.min_p, 0.0, 1.0)?),
        (
            "repeat_penalty",
            ranged("repeat_penalty", options.repeat_penalty, 0.0, 2.0)?,
        ),
        (
            "presence_penalty",
            ranged("presence_penalty", options.presence_penalty, -2.0, 2.0)?,
        ),
        (
            "frequency_penalty",
            ranged("frequency_penalty", options.frequency_penalty, -2.0, 2.0)?,
        ),
    ];
    for (name, value) in numbers {
        if let Some(v) = value {
            upstream.insert(name.into(), v.into());
        }
    }
    if let Some(k) = options.top_k {
        if k > 1000 {
            return Err("top_k must be at most 1000".into());
        }
        upstream.insert("top_k".into(), k.into());
    }
    // -1 and -2 mean "until done" and "until the context is full": the runtime's default.
    match options.num_predict {
        Some(0) => return Err("num_predict must not be 0".into()),
        Some(n) if n > 0 => {
            let n = u32::try_from(n).map_err(|_| "num_predict is too large".to_owned())?;
            upstream.insert("max_tokens".into(), n.into());
        }
        Some(-1 | -2) | None => {}
        Some(_) => return Err("num_predict must be positive, -1 or -2".into()),
    }
    if let Some(stops) = options.stop.filter(|s| !s.is_empty()) {
        if stops.len() > MAX_STOPS || stops.iter().any(|s| s.len() > MAX_STOP_LEN) {
            return Err(format!(
                "stop takes at most {MAX_STOPS} strings of at most {MAX_STOP_LEN} bytes"
            ));
        }
        upstream.insert("stop".into(), stops.into());
    }
    if let Some(seed) = options.seed {
        upstream.insert("seed".into(), seed.into());
    }
    match request.think {
        None | Some(Value::Null) => {}
        Some(Value::Bool(on)) => {
            upstream.insert(
                "chat_template_kwargs".into(),
                json!({ "enable_thinking": on }),
            );
        }
        // A level ("low", "medium", "high"): the templates the runtime reads only know on.
        Some(Value::String(_)) => {
            upstream.insert(
                "chat_template_kwargs".into(),
                json!({ "enable_thinking": true }),
            );
        }
        Some(_) => return Err("think must be true, false or a level".into()),
    }
    if let Some(tools) = tools {
        upstream.insert("tools".into(), tools);
    }
    if let Some(format) = format {
        upstream.insert("response_format".into(), format);
    }
    upstream.insert("cache_prompt".into(), true.into());
    Ok(Compat {
        model,
        stream,
        upstream: Some(Value::Object(upstream)),
    })
}

/// What a line of the runtime's stream comes to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Lines for the caller (each ends in a newline), then go on.
    Out(String),
    /// The answer is complete: write this and stop.
    Done(String),
    /// The runtime reported an error: this message.
    Failed(String),
    Skip,
    /// The runtime sent something that is not an answer.
    Broken,
}

/// Rewrites the runtime's event stream for one request.
#[derive(Debug)]
pub(crate) struct Translate {
    kind: Kind,
    model: String,
    /// Each piece goes out as it comes; otherwise everything goes in the last line.
    stream: bool,
    started: Instant,
    content: String,
    thinking: String,
    calls: crate::tools::Calls,
    done_reason: Option<String>,
    timings: Option<Value>,
}

impl Translate {
    pub(crate) fn new(kind: Kind, model: String, stream: bool) -> Self {
        Self {
            kind,
            model,
            stream,
            started: Instant::now(),
            content: String::new(),
            thinking: String::new(),
            calls: crate::tools::Calls::default(),
            done_reason: None,
            timings: None,
        }
    }

    /// How much text the answer gathered so far holds, to bound a whole answer.
    pub(crate) fn gathered(&self) -> usize {
        self.content.len() + self.thinking.len()
    }

    pub(crate) fn line(&mut self, line: &[u8]) -> Step {
        let Ok(text) = std::str::from_utf8(line) else {
            return Step::Broken;
        };
        let text = text.trim_end();
        if text.is_empty() || text.starts_with(':') {
            return Step::Skip;
        }
        if let Some(error) = text.strip_prefix("error:") {
            return Step::Failed(crate::chat::runtime_message(error.trim_start()));
        }
        let Some(data) = text.strip_prefix("data:") else {
            return Step::Skip;
        };
        let data = data.trim_start();
        if data == "[DONE]" {
            if self.calls.is_empty() {
                return Step::Done(self.last(None));
            }
            let calls = match self.calls.take() {
                Ok(calls) => calls,
                Err(message) => return Step::Failed(message),
            };
            if !self.stream {
                return Step::Done(self.last(Some(calls)));
            }
            // The calls on a line of their own, as this style sends them, then the end.
            let mut message = Map::new();
            message.insert("tool_calls".into(), calls);
            let mut lines = self.piece("", "", false, Map::new(), message);
            lines.push_str(&self.last(None));
            return Step::Done(lines);
        }
        let Ok(event) = serde_json::from_str::<Value>(data) else {
            return Step::Broken;
        };
        if let Some(error) = event.get("error") {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("the runtime reported an error");
            return Step::Failed(crate::chat::runtime_message(message));
        }
        if let Some(timings) = event.get("timings") {
            self.timings = Some(timings.clone());
        }
        let choice = &event["choices"][0];
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.done_reason = Some(if reason == "length" { "length" } else { "stop" }.into());
        }
        let delta = &choice["delta"];
        if !self.calls.add(&delta["tool_calls"]) {
            return Step::Failed("the runtime wrote a tool call larger than allowed".into());
        }
        let content = delta["content"].as_str().unwrap_or_default();
        let thinking = delta["reasoning_content"].as_str().unwrap_or_default();
        if content.is_empty() && thinking.is_empty() {
            return Step::Skip;
        }
        if !self.stream {
            self.content.push_str(content);
            self.thinking.push_str(thinking);
            return Step::Skip;
        }
        Step::Out(self.piece(content, thinking, false, Map::new(), Map::new()))
    }

    /// The last line: what was gathered, if anything, and the counts.
    fn last(&mut self, calls: Option<Value>) -> String {
        let mut extra = Map::new();
        extra.insert(
            "done_reason".into(),
            self.done_reason
                .clone()
                .unwrap_or_else(|| "stop".into())
                .into(),
        );
        let total = self.started.elapsed();
        extra.insert("total_duration".into(), nanos(total).into());
        extra.insert("load_duration".into(), 0.into());
        if let Some(t) = &self.timings {
            let count = |key: &str| t[key].as_u64();
            let ms = |key: &str| {
                t[key]
                    .as_f64()
                    .filter(|v| v.is_finite() && *v >= 0.)
                    .map(|v| (v * 1e6) as u64)
            };
            if let Some(n) = count("prompt_n") {
                extra.insert("prompt_eval_count".into(), n.into());
            }
            if let Some(ns) = ms("prompt_ms") {
                extra.insert("prompt_eval_duration".into(), ns.into());
            }
            if let Some(n) = count("predicted_n") {
                extra.insert("eval_count".into(), n.into());
            }
            if let Some(ns) = ms("predicted_ms") {
                extra.insert("eval_duration".into(), ns.into());
            }
        }
        let content = std::mem::take(&mut self.content);
        let thinking = std::mem::take(&mut self.thinking);
        let mut message = Map::new();
        if let Some(calls) = calls {
            message.insert("tool_calls".into(), calls);
        }
        self.piece(&content, &thinking, true, extra, message)
    }

    /// One line; `in_message` goes into a chat's `message` (tool calls).
    fn piece(
        &self,
        content: &str,
        thinking: &str,
        done: bool,
        extra: Map<String, Value>,
        in_message: Map<String, Value>,
    ) -> String {
        let mut line = Map::new();
        line.insert("model".into(), self.model.clone().into());
        line.insert("created_at".into(), rfc3339(SystemTime::now()).into());
        match self.kind {
            Kind::Chat => {
                let mut message = Map::new();
                message.insert("role".into(), "assistant".into());
                message.insert("content".into(), content.into());
                if !thinking.is_empty() {
                    message.insert("thinking".into(), thinking.into());
                }
                message.extend(in_message);
                line.insert("message".into(), Value::Object(message));
            }
            Kind::Generate => {
                line.insert("response".into(), content.into());
                if !thinking.is_empty() {
                    line.insert("thinking".into(), thinking.into());
                }
            }
        }
        line.insert("done".into(), done.into());
        line.extend(extra);
        let mut text = Value::Object(line).to_string();
        text.push('\n');
        text
    }
}

/// The answer to a request with nothing to answer: the model is loaded, and that is all.
pub(crate) fn loaded(kind: Kind, model: &str) -> String {
    let mut extra = Map::new();
    extra.insert("done_reason".into(), "load".into());
    Translate::new(kind, model.to_owned(), true).piece("", "", true, extra, Map::new())
}

/// This style's error: `{"error": "..."}`.
pub(crate) fn error_body(message: &str) -> String {
    json!({ "error": message }).to_string()
}

pub(crate) fn error_line(message: &str) -> String {
    let mut line = error_body(message);
    line.push('\n');
    line
}

fn nanos(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

/// A UTC time as `2026-12-14T09:30:00.123Z`.
pub(crate) fn rfc3339(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs();
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60,
        since.subsec_millis()
    )
}

/// The date `days` after 1970-01-01 (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}
