//! Tool definitions, tool calls and output schemas (docs/adr/0018-tools-and-structured-
//! output.md): checked against fixed shapes and limits, and rebuilt with known keys only.

use serde_json::{Map, Value, json};

const MAX_TOOLS: usize = 64;
const MAX_TOOL_NAME: usize = 64;
const MAX_DESCRIPTION: usize = 4096;
/// All schemas of one request together, as JSON.
pub(crate) const MAX_SCHEMAS: usize = 256 * 1024;
const MAX_CALL_ID: usize = 256;
/// Arguments of one call, as JSON text.
const MAX_ARGUMENTS: usize = 256 * 1024;

/// What a request's schemas may still take, in bytes.
#[derive(Debug)]
pub(crate) struct Budget(usize);

impl Default for Budget {
    fn default() -> Self {
        Self(MAX_SCHEMAS)
    }
}

impl Budget {
    /// `value` as a schema: a JSON object, charged to the budget.
    pub(crate) fn schema(&mut self, value: &Value, what: &str) -> Result<Value, String> {
        if !value.is_object() {
            return Err(format!("{what} must be a JSON object"));
        }
        let size = value.to_string().len();
        self.0 = self.0.checked_sub(size).ok_or_else(|| {
            format!("the schemas of a request are larger than {MAX_SCHEMAS} bytes")
        })?;
        Ok(value.clone())
    }
}

fn name_ok(name: &str) -> bool {
    (1..=MAX_TOOL_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `tools`, rebuilt, and the names they define.
pub(crate) fn tools(value: &Value, budget: &mut Budget) -> Result<(Value, Vec<String>), String> {
    let list = value.as_array().ok_or("tools must be a list")?;
    if list.len() > MAX_TOOLS {
        return Err(format!("at most {MAX_TOOLS} tools"));
    }
    let mut names = Vec::with_capacity(list.len());
    let mut rebuilt = Vec::with_capacity(list.len());
    for (i, tool) in list.iter().enumerate() {
        if tool["type"] != "function" {
            return Err(format!("tools[{i}] must have type \"function\""));
        }
        let function = &tool["function"];
        let name = function["name"]
            .as_str()
            .filter(|n| name_ok(n))
            .ok_or_else(|| format!("tools[{i}] needs a name of 1 to 64 letters, digits, _ or -"))?;
        if names.iter().any(|n| n == name) {
            return Err(format!("two tools are named {name}"));
        }
        let mut out = Map::new();
        out.insert("name".into(), name.into());
        match &function["description"] {
            Value::Null => {}
            Value::String(d) if d.len() <= MAX_DESCRIPTION => {
                out.insert("description".into(), d.clone().into());
            }
            _ => {
                return Err(format!(
                    "tools[{i}].function.description must be text of at most {MAX_DESCRIPTION} bytes"
                ));
            }
        }
        let parameters = match &function["parameters"] {
            Value::Null => json!({ "type": "object", "properties": {} }),
            p => budget.schema(p, &format!("tools[{i}].function.parameters"))?,
        };
        out.insert("parameters".into(), parameters);
        names.push(name.to_owned());
        rebuilt.push(json!({ "type": "function", "function": out }));
    }
    Ok((Value::Array(rebuilt), names))
}

/// `tool_choice`, which may only name a defined tool.
pub(crate) fn tool_choice(value: &Value, names: &[String]) -> Result<Value, String> {
    match value {
        Value::String(s) if matches!(s.as_str(), "auto" | "none" | "required") => Ok(value.clone()),
        Value::Object(_) if value["type"] == "function" => {
            let name = value["function"]["name"].as_str().unwrap_or_default();
            if names.iter().any(|n| n == name) {
                Ok(json!({ "type": "function", "function": { "name": name } }))
            } else {
                Err("tool_choice names a tool that is not in tools".into())
            }
        }
        _ => Err("tool_choice must be auto, none, required or a function".into()),
    }
}

/// `response_format`; `None` for plain text.
pub(crate) fn response_format(value: &Value, budget: &mut Budget) -> Result<Option<Value>, String> {
    match value["type"].as_str() {
        Some("text") => Ok(None),
        Some("json_object") => Ok(Some(json!({ "type": "json_object" }))),
        Some("json_schema") => {
            let spec = &value["json_schema"];
            let schema = budget.schema(&spec["schema"], "response_format.json_schema.schema")?;
            let mut out = Map::new();
            out.insert("schema".into(), schema);
            if let Some(name) = spec["name"].as_str().filter(|n| name_ok(n)) {
                out.insert("name".into(), name.into());
            }
            if let Some(strict) = spec["strict"].as_bool() {
                out.insert("strict".into(), strict.into());
            }
            Ok(Some(json!({ "type": "json_schema", "json_schema": out })))
        }
        _ => Err("response_format must be text, json_object or json_schema".into()),
    }
}

/// The calls of an earlier assistant message, in the OpenAI shape.
pub(crate) fn openai_calls(value: &Value) -> Result<Value, String> {
    let list = value.as_array().ok_or("tool_calls must be a list")?;
    if list.len() > MAX_TOOLS {
        return Err(format!("at most {MAX_TOOLS} tool calls in a message"));
    }
    let mut rebuilt = Vec::with_capacity(list.len());
    for call in list {
        let id = call["id"]
            .as_str()
            .filter(|id| (1..=MAX_CALL_ID).contains(&id.len()))
            .ok_or("a tool call needs an id of at most 256 characters")?;
        if call["type"] != "function" {
            return Err("a tool call must have type \"function\"".into());
        }
        let name = call["function"]["name"]
            .as_str()
            .filter(|n| name_ok(n))
            .ok_or("a tool call needs the name of a tool")?;
        let arguments = call["function"]["arguments"]
            .as_str()
            .filter(|a| a.len() <= MAX_ARGUMENTS)
            .ok_or("a tool call's arguments must be JSON text of at most 256 KiB")?;
        rebuilt.push(json!({
            "id": id,
            "type": "function",
            "function": { "name": name, "arguments": arguments },
        }));
    }
    Ok(Value::Array(rebuilt))
}

/// The calls of an earlier assistant message in the keyless style, where arguments are an
/// object and there are no ids: given the ids `call_<next>` onwards.
pub(crate) fn compat_calls(value: &Value, next: &mut usize) -> Result<Value, String> {
    let list = value.as_array().ok_or("tool_calls must be a list")?;
    if list.len() > MAX_TOOLS {
        return Err(format!("at most {MAX_TOOLS} tool calls in a message"));
    }
    let mut rebuilt = Vec::with_capacity(list.len());
    for call in list {
        let name = call["function"]["name"]
            .as_str()
            .filter(|n| name_ok(n))
            .ok_or("a tool call needs the name of a tool")?;
        let arguments = match &call["function"]["arguments"] {
            Value::Null => "{}".to_owned(),
            a @ Value::Object(_) => a.to_string(),
            _ => return Err("a tool call's arguments must be a JSON object".into()),
        };
        if arguments.len() > MAX_ARGUMENTS {
            return Err("a tool call's arguments are larger than 256 KiB".into());
        }
        let n = *next;
        *next += 1;
        rebuilt.push(json!({
            "id": format!("call_{n}"),
            "type": "function",
            "function": { "name": name, "arguments": arguments },
        }));
    }
    Ok(Value::Array(rebuilt))
}

/// A tool message's `tool_call_id`.
pub(crate) fn call_id(value: Option<&str>) -> Result<String, String> {
    value
        .filter(|id| (1..=MAX_CALL_ID).contains(&id.len()))
        .map(str::to_owned)
        .ok_or_else(|| "a tool message needs the tool_call_id it answers".into())
}

/// Tool calls being streamed by the runtime, put together by their index.
#[derive(Debug, Default)]
pub(crate) struct Calls {
    calls: Vec<(String, String)>,
}

impl Calls {
    /// Adds the pieces in a stream event's `delta.tool_calls`. False when they do not fit.
    pub(crate) fn add(&mut self, pieces: &Value) -> bool {
        let Some(pieces) = pieces.as_array() else {
            return true;
        };
        for piece in pieces {
            let index = piece["index"]
                .as_u64()
                .and_then(|i| usize::try_from(i).ok());
            let Some(index) = index.filter(|i| *i < MAX_TOOLS) else {
                return false;
            };
            while self.calls.len() <= index {
                self.calls.push((String::new(), String::new()));
            }
            let (name, arguments) = &mut self.calls[index];
            if let Some(n) = piece["function"]["name"].as_str() {
                name.push_str(n);
            }
            if let Some(a) = piece["function"]["arguments"].as_str() {
                arguments.push_str(a);
            }
            if name.len() > MAX_TOOL_NAME || arguments.len() > MAX_ARGUMENTS {
                return false;
            }
        }
        true
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.calls.is_empty()
    }

    /// The calls with their arguments as objects, or why they are not calls.
    pub(crate) fn take(&mut self) -> Result<Value, String> {
        let mut out = Vec::with_capacity(self.calls.len());
        for (name, arguments) in std::mem::take(&mut self.calls) {
            let arguments: Value = if arguments.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&arguments)
                    .map_err(|_| "the runtime wrote tool arguments that are not JSON".to_owned())?
            };
            if !arguments.is_object() || !name_ok(&name) {
                return Err("the runtime wrote a tool call that is not one".into());
            }
            out.push(json!({ "function": { "name": name, "arguments": arguments } }));
        }
        Ok(Value::Array(out))
    }
}
