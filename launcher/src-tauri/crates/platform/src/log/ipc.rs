//! electron-log 5.4.3's third transport, `ipc` (src/node/transports/ipc.js): every message of the
//! main process goes to every window's page on the channel `__ELECTRON_LOG_IPC__`, where
//! electron-log's preload (the bridge, `src/tauri/bridge/index.ts`) posts it to the page and the
//! page's electron-log prints it to the developer tools' console.
//!
//! It is on when the launcher is not packaged (`logger.isDev`: `!app.isPackaged`) and main.ts's
//! `isDevelopment` is false (main.ts turns it off in development): [`transport_on`]. A message the
//! page sent itself (`variables.processType === "renderer"`) is not sent back.
//!
//! What is sent is `{ ...message, data }`: the message as `Logger.processMessage` normalised it
//! (`date`, `logId`, the call's own fields, `level`, `variables`) with its data through the
//! transport's transforms `toJSON` (a pass through JSON with electron-log's serializer) and
//! `maxDepth` at depth 3 (deeper objects are the text `[object]`, deeper lists `[array]`). The value
//! here is in the bridge's encoding (`src/tauri/codec.ts`): the date is a `$ppo` date.

use super::format::Arg;
use super::inspect::Js;
use super::Message;
use ppo_ipc::js::TAG;
use serde_json::{Map, Value};
use std::sync::Arc;

/// `transport.eventId`.
pub const CHANNEL: &str = "__ELECTRON_LOG_IPC__";

/// `transport.depth`.
pub const DEPTH: usize = 3;

/// `transport.level`: "silly" (every message) or off.
pub const LEVEL: &str = "silly";

/// What hands a message to every window's page (`webContents.send(CHANNEL, message)` for each
/// window whose page is neither destroyed nor crashed). It is called on the thread that logged, with
/// no lock of the log held; it must not log.
pub type Sender = Arc<dyn Fn(Value) + Send + Sync>;

/// Whether the old launcher had this transport on: `logger.isDev` (not packaged), unless main.ts's
/// `isDevelopment` turned it off ("Disable IPC hooks in development to prevent duplicate console
/// logs").
pub fn transport_on(packaged: bool, is_development: bool) -> bool {
    !packaged && !is_development
}

fn date_value(millis: i64) -> Value {
    let mut date = Map::new();
    date.insert(TAG.into(), Value::String("date".into()));
    date.insert("v".into(), Value::from(millis));
    Value::Object(date)
}

/// The transform `toJSON`: `JSON.parse(JSON.stringify(data, serializer))` of the whole list. `None`
/// when it throws (a BigInt): the transport then sends nothing (electron-log's
/// `processInternalErrorFn` takes the error).
fn to_json(data: &[Arg]) -> Option<Vec<Value>> {
    data.iter()
        .map(|arg| match arg {
            // undefined in a list is null.
            Arg::Undefined => Some(Value::Null),
            Arg::Json(value) => Some(value.clone()),
            Arg::Error(stack) => Some(Value::String(stack.clone())),
            Arg::BigInt(_) => None,
        })
        .collect()
}

fn is_falsy(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(s) => s.is_empty(),
        _ => false,
    }
}

/// The transform `maxDepth` over a value `JSON.parse` made.
fn max_depth(data: &Value, depth: usize) -> Value {
    if is_falsy(data) {
        return data.clone();
    }
    if depth < 1 {
        return match data {
            Value::Array(_) => Value::String("[array]".into()),
            Value::Object(_) => Value::String("[object]".into()),
            other => other.clone(),
        };
    }
    match data {
        Value::Array(items) => Value::Array(items.iter().map(|item| max_depth(item, depth - 1)).collect()),
        Value::Object(map) => {
            // for (const i in data): JSON.parse's object has its index keys first. `newJson[i] = ...`
            // with i "__proto__" sets the new object's prototype and makes no key.
            let ordered = match Js::from_json(&Value::Object(map.clone())) {
                Js::Object(entries) => entries.into_iter().map(|(key, _)| key).collect::<Vec<_>>(),
                _ => Vec::new(),
            };
            let mut out = Map::new();
            for key in ordered {
                if key == "__proto__" {
                    continue;
                }
                if let Some(value) = map.get(&key) {
                    out.insert(key, max_depth(value, depth - 1));
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

/// The transport's data: `transform({ logger, message, transport })`. `None` when `toJSON` throws.
pub fn transform_data(data: &[Arg]) -> Option<Value> {
    let list = to_json(data)?;
    Some(max_depth(&Value::Array(list), DEPTH))
}

/// What the transport sends for `message`, or `None` when it sends nothing (the page's own message,
/// or data `toJSON` refuses).
pub fn message_value(message: &Message) -> Option<Value> {
    let data = transform_data(&message.data)?;
    let mut out = Map::new();
    // normalizedMessage = { date: new Date(), logId: this.logId, ...message, level, variables }
    out.insert("date".into(), date_value(message.date));
    out.insert("logId".into(), Value::String("default".into()));
    match &message.page {
        None => {
            // A call of the main process: logData(data, { level, scope }).
            out.insert("data".into(), data);
            out.insert("level".into(), Value::String(message.level.clone()));
            if let Some(scope) = message.scope.as_ref().filter(|scope| !scope.is_empty()) {
                out.insert("scope".into(), Value::String(scope.clone()));
            }
            let mut variables = Map::new();
            variables.insert("processType".into(), Value::String("main".into()));
            out.insert("variables".into(), Value::Object(variables));
        }
        Some(page) => {
            let page = page.as_object()?;
            let own_variables = page.get("variables");
            if own_variables.and_then(|v| v.get("processType")).and_then(Value::as_str) == Some("renderer") {
                return None;
            }
            // { ...message, date }: the page's fields as they came, the date the log took.
            for (key, value) in page {
                let value = match key.as_str() {
                    "date" => date_value(message.date),
                    _ => value.clone(),
                };
                out.insert(key.clone(), value);
            }
            out.insert("level".into(), Value::String(message.level.clone()));
            let mut variables = Map::new();
            variables.insert("processType".into(), Value::String("main".into()));
            // ...message.variables: an object's own fields, a list's items and a text's characters
            // by index; anything else has none.
            match own_variables {
                Some(Value::Object(fields)) if !fields.contains_key(TAG) => {
                    for (key, value) in fields {
                        variables.insert(key.clone(), value.clone());
                    }
                }
                Some(Value::Object(fields)) if fields.get(TAG).and_then(Value::as_str) == Some("object") => {
                    if let Some(Value::Object(fields)) = fields.get("v") {
                        for (key, value) in fields {
                            variables.insert(key.clone(), value.clone());
                        }
                    }
                }
                Some(Value::Array(items)) => {
                    for (index, value) in items.iter().enumerate() {
                        variables.insert(index.to_string(), value.clone());
                    }
                }
                Some(Value::String(text)) => {
                    for (index, unit) in text.encode_utf16().enumerate() {
                        variables.insert(index.to_string(), Value::String(String::from_utf16_lossy(&[unit])));
                    }
                }
                _ => {}
            }
            let variables = match Js::from_json(&Value::Object(variables.clone())) {
                Js::Object(entries) => entries.into_iter().filter_map(|(key, _)| Some((key.clone(), variables.get(&key)?.clone()))).collect(),
                _ => variables,
            };
            out.insert("variables".into(), Value::Object(variables));
            out.insert("data".into(), data);
        }
    }
    Some(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn deeper_than_three_is_a_mark() {
        let data = [Arg::text("a"), Arg::Json(json!({ "a": { "b": { "c": 1 } }, "l": [[1]], "2": 0, "1": "" }))];
        ppo_common::assert_json_eq!(transform_data(&data), Some(json!(["a", { "1": "", "2": 0, "a": { "b": "[object]" }, "l": ["[array]"] }])));
        assert_eq!(transform_data(&[Arg::BigInt("1".into())]), None);
        assert!(transport_on(false, false) && !transport_on(true, false) && !transport_on(false, true));
    }
}
