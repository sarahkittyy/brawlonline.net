//! The page's log calls. The page's logger (electron-log's renderer side, through the bridge's
//! `window.__electronLog`) sends each call to the main process on the channel `__ELECTRON_LOG__`,
//! and electron-log's main side (src/main/index.js) writes it to main.log like one of its own:
//! the same line format, the page's scope and date, no mark that it came from the page.
//!
//! The message arrives here as the bridge encodes it (launcher/src/tauri/codec.ts: `undefined`, a
//! Date, a Map and their like are `{ "$ppo": ... }` objects).

use super::format::Arg;
use super::inspect::{json_stringify, to_js_string, Js};
use super::time::{now_millis, parse_iso_string, to_iso_string};
use super::{Log, Message, LEVELS};
use ppo_ipc::js::{base64_decode, TAG};
use serde_json::Value;

/// The channel of both the page's messages (`ipcRenderer.send`) and its one question (`invoke`).
pub const CHANNEL: &str = "__ELECTRON_LOG__";

/// What became of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It went to the log's transports.
    Logged,
    /// It was the page reporting an error (`cmd: "errorHandler"`): logged, and electron-log would
    /// now show this error box (`dialog.showErrorBox(title, content)`). The app shows it.
    ErrorBox { title: String, content: String },
    /// Not a message electron-log can write (no `data` list).
    Ignored,
}

fn tag_of(value: &Value) -> Option<&str> {
    value.as_object()?.get(TAG)?.as_str()
}

/// A value as `JSON.stringify(value, electron-log's serializer)` leaves it; `None` is `undefined`
/// (an object's key with it is left out, a list's item is null).
fn through_json(value: &Value) -> Option<Js> {
    through_json_for(value, false)
}

/// `console`: as the console transport has it, which copies the value's own fields first
/// (electron-log's maxDepth): a Map and a Set have none.
fn through_json_for(value: &Value, console: bool) -> Option<Js> {
    let through_json = |value: &Value| through_json_for(value, console);
    Some(match value {
        Value::Null => Js::Null,
        Value::Bool(b) => Js::Bool(*b),
        Value::Number(n) => Js::Number(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => Js::String(s.clone()),
        Value::Array(items) => Js::Array(items.iter().map(|item| through_json(item).unwrap_or(Js::Null)).collect()),
        Value::Object(map) => match tag_of(value) {
            Some("undefined") => return None,
            // NaN and the infinities are null in JSON; -0 is 0.
            Some("number") => match map.get("v").and_then(Value::as_str) {
                Some("-0") => Js::Number(0.0),
                _ => Js::Null,
            },
            // JSON.stringify refuses a BigInt; the value then goes to util.format as it is.
            Some("bigint") => Js::Raw(format!("{}n", map.get("v").and_then(Value::as_str).unwrap_or("0"))),
            Some("date") => match map.get("v").and_then(Value::as_f64).and_then(to_iso_string) {
                Some(iso) => Js::String(iso),
                // toISOString throws for an invalid date, and the value is written as it is.
                None => Js::Raw("Invalid Date".to_string()),
            },
            // An Error is its stack.
            Some("error") => match map.get("stack") {
                Some(Value::String(stack)) => Js::String(stack.clone()),
                _ => return None,
            },
            Some("map" | "set") if console => Js::Object(Vec::new()),
            Some("map") => {
                let entries = map.get("v").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
                Js::object(
                    entries
                        .iter()
                        .filter_map(|entry| {
                            let pair = entry.as_array()?;
                            let key = match through_json(pair.first()?) {
                                Some(Js::String(key)) => key,
                                Some(other) => super::inspect::format_with_options(
                                    super::inspect::InspectOptions { depth: 0, show_hidden: false },
                                    &[Js::String("%s".into()), other],
                                ),
                                None => "undefined".to_string(),
                            };
                            Some((key, through_json(pair.get(1)?)?))
                        })
                        .collect(),
                )
            }
            Some("set") => {
                let items = map.get("v").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
                Js::Array(items.iter().map(|item| through_json(item).unwrap_or(Js::Null)).collect())
            }
            // A typed array is an object of its items by index; an ArrayBuffer has no keys.
            Some("bytes") => {
                let bytes = map.get("v").and_then(Value::as_str).and_then(base64_decode).unwrap_or_default();
                match map.get("t").and_then(Value::as_str) {
                    Some("Uint8Array" | "Uint8ClampedArray") => {
                        Js::Object(bytes.iter().enumerate().map(|(i, b)| (i.to_string(), Js::Number(f64::from(*b)))).collect())
                    }
                    Some("Int8Array") => {
                        Js::Object(bytes.iter().enumerate().map(|(i, b)| (i.to_string(), Js::Number(f64::from(*b as i8)))).collect())
                    }
                    _ => Js::Object(Vec::new()),
                }
            }
            // An object that had a "$ppo" key of its own.
            Some("object") => return through_json(map.get("v").unwrap_or(&Value::Null)),
            _ => Js::object(map.iter().filter_map(|(key, item)| Some((key.clone(), through_json(item)?))).collect()),
        },
    })
}

fn js_to_json(value: &Js) -> Value {
    match value {
        Js::Undefined | Js::Null => Value::Null,
        Js::Bool(b) => Value::Bool(*b),
        Js::Number(n) => serde_json::Number::from_f64(*n).map_or(Value::Null, Value::Number),
        Js::String(s) | Js::Raw(s) => Value::String(s.clone()),
        Js::Array(items) => Value::Array(items.iter().map(js_to_json).collect()),
        Js::Object(entries) => Value::Object(entries.iter().map(|(k, v)| (k.clone(), js_to_json(v))).collect()),
    }
}

/// One argument of the page's log call, as the main process's log takes it.
fn arg_of(value: &Value, console: bool) -> Arg {
    match through_json_for(value, console) {
        None => Arg::Undefined,
        Some(Js::Raw(text)) if text.ends_with('n') && tag_of(value) == Some("bigint") => Arg::BigInt(text.trim_end_matches('n').to_string()),
        // An Error or a Date at the top is a text like any other once it is through JSON.
        Some(js) => Arg::Json(js_to_json(&js)),
    }
}

fn text_field(message: &Value, name: &str) -> Option<String> {
    message.get(name).and_then(Value::as_str).map(String::from)
}

/// The page's message as the log's own: `{ ...message, date }`, and the level it was sent with (a
/// level electron-log does not know is written as "info" and passes every filter). `None` when it
/// has no `data` list. `now` is the date of a message that carries none the log can read.
pub fn log_message(message: &Value, now: i64) -> Option<(Message, String)> {
    // const date = new Date(message.date); date.getTime() ? date : new Date()
    // The page's logger sends the date as toISOString's text.
    let date = match message.get("date") {
        Some(Value::String(text)) => parse_iso_string(text).map(|ms| ms as f64),
        Some(date) if tag_of(date) == Some("date") => date.get("v").and_then(Value::as_f64),
        Some(Value::Number(n)) => n.as_f64(),
        _ => None,
    }
    .filter(|ms| ms.is_finite() && ms.abs() <= 8.64e15 && ms.trunc() != 0.0)
    .map_or(now, |ms| ms.trunc() as i64);
    let data = message.get("data").and_then(Value::as_array)?;
    let sent_level = text_field(message, "level").unwrap_or_default();
    let level = if LEVELS.contains(&sent_level.as_str()) { sent_level.clone() } else { "info".to_string() };
    let for_file: Vec<Arg> = data.iter().map(|item| arg_of(item, false)).collect();
    let for_console: Vec<Arg> = data.iter().map(|item| arg_of(item, true)).collect();
    let console_data = (for_console != for_file).then_some(for_console);
    Some((Message { level, scope: text_field(message, "scope"), date, data: for_file, console_data, page: Some(message.clone()) }, sent_level))
}

impl Log {
    /// A message the page sent on [`CHANNEL`] (`ipcRenderer.send("__ELECTRON_LOG__", message)`), in
    /// the bridge's encoding.
    pub fn renderer_message(&self, message: &Value) -> Outcome {
        if let Some(scope) = text_field(message, "scope").filter(|scope| !scope.is_empty()) {
            self.note_scope(&scope);
        }
        if text_field(message, "cmd").as_deref() == Some("errorHandler") {
            return self.renderer_error(message);
        }
        match log_message(message, now_millis()) {
            Some((message, sent_level)) => {
                self.process_message(&message, &sent_level);
                Outcome::Logged
            }
            None => Outcome::Ignored,
        }
    }

    /// `errorHandler.handle(message.error, { errorName, processType: "renderer", showDialog })`.
    fn renderer_error(&self, message: &Value) -> Outcome {
        // normalizeError: an object with a message becomes an Error with the object's fields; any
        // other object an Error of its JSON; anything else cannot be made one.
        let error = message.get("error").and_then(through_json).unwrap_or(Js::Undefined);
        let stack = match &error {
            Js::Object(fields) => {
                let field = |name: &str| fields.iter().find(|(key, _)| key == name).map(|(_, value)| value);
                match field("message") {
                    Some(Js::String(message)) if !message.is_empty() => match field("stack") {
                        Some(Js::String(stack)) => Some(stack.clone()),
                        Some(_) => None,
                        // The stack of the Error made here, of which a Rust process has the first line only.
                        None => Some(format!("Error: {message}")),
                    },
                    _ => Some(format!("Error: {}", json_stringify(&error).unwrap_or_default())),
                }
            }
            Js::Array(_) => Some(format!("Error: {}", json_stringify(&error).unwrap_or_default())),
            other => Some(format!("Error: Can't normalize error {}", to_js_string(other))),
        };
        let error_name = text_field(message, "errorName").unwrap_or_default();
        // errorName ? logFn(errorName, error) : logFn(error); an Error without a stack is undefined in the line.
        let error_arg = stack.clone().map_or(Arg::Undefined, Arg::Error);
        let data = if error_name.is_empty() { vec![error_arg] } else { vec![Arg::text(error_name.clone()), error_arg] };
        self.process_message(&Message::new("error", None, now_millis(), data), "error");

        let show_dialog = message.get("showDialog").is_some_and(|v| match v {
            Value::Bool(b) => *b,
            Value::Null => false,
            Value::Number(n) => n.as_f64() != Some(0.0),
            Value::String(s) => !s.is_empty(),
            other => tag_of(other) != Some("undefined"),
        });
        if show_dialog && !error_name.contains("rejection") {
            return Outcome::ErrorBox {
                title: "A JavaScript error occurred in the renderer process".to_string(),
                content: stack.unwrap_or_else(|| "undefined".to_string()),
            };
        }
        Outcome::Logged
    }

    /// The page's question on [`CHANNEL`] (`ipcRenderer.invoke("__ELECTRON_LOG__", { cmd: "getOptions" })`).
    pub fn renderer_invoke(&self, payload: &Value) -> Value {
        match payload.get("cmd").and_then(Value::as_str).unwrap_or("") {
            "getOptions" => {
                let mut answer = serde_json::Map::new();
                answer.insert("levels".into(), Value::Array(LEVELS.iter().map(|l| Value::String(l.to_string())).collect()));
                // `logId` is written with the payload's own, which the page does not send.
                answer.insert("logId".into(), payload.get("logId").cloned().unwrap_or_else(ppo_ipc::js::undefined));
                Value::Object(answer)
            }
            cmd => {
                let data = vec![Arg::text(format!("Unknown cmd '{cmd}'"))];
                self.process_message(&Message::new("error", None, now_millis(), data), "error");
                Value::Object(serde_json::Map::new())
            }
        }
    }
}
