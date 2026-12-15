//! A payload as the Electron launcher's main process had it: a structured clone of what the page
//! sent, any value at all, which the endpoints' code takes as JavaScript takes it (a property of a
//! number is `undefined`, a template literal writes a value's `String`, Node's path functions
//! refuse what is no text). Not a file of the TypeScript: what setup.ts's handlers and the
//! manager's methods they call do with a value of another shape than ipc.ts names, with V8's and
//! Node's texts. Checked by tests/golden_payload.rs against tests/golden/payload.json.
//!
//! The texts that name a variable are those of the launcher's bundle (release/app/dist/main/app.js,
//! esbuild's minified names: `e.trim is not a function`), which the Electron launcher runs; run from
//! the TypeScript the names are the source's (`code.trim is not a function`).

use ppo_common::js::number_to_string;
use ppo_common::js_date;
use ppo_common::js_value::JsValue;
use ppo_ipc::js::TAG;
use serde_json::Value;

use crate::mods_manager::{ModsError, ModsResult};

/// The payload as a handler's code had it: the handlers are registered with `handle_wire`, so this
/// is the bridge's value, where no payload (undefined) and null are two things, as in Electron.
pub fn of(payload: &Value) -> JsValue {
    JsValue::from_wire(payload)
}

/// V8's TypeError.
pub fn type_error(message: impl Into<String>) -> ModsError {
    ModsError::named("TypeError", message)
}

fn tag(v: &JsValue) -> Option<&str> {
    match v {
        JsValue::Other(Value::Object(map)) => map.get(TAG).and_then(Value::as_str),
        _ => None,
    }
}

fn tag_field<'a>(v: &'a JsValue, key: &str) -> Option<&'a Value> {
    match v {
        JsValue::Other(Value::Object(map)) => map.get(key),
        _ => None,
    }
}

pub fn is_bigint(v: &JsValue) -> bool {
    tag(v) == Some("bigint")
}

/// `v.key` for a value that is not undefined or null: an object's own property; a primitive's is
/// undefined (none of the keys read here is a method or a length).
pub fn prop(v: &JsValue, key: &str) -> JsValue {
    match v {
        JsValue::Object(object) => object.get(key).cloned().unwrap_or(JsValue::Undefined),
        _ => JsValue::Undefined,
    }
}

/// `v.key`: undefined and null have no properties.
pub fn read(v: &JsValue, key: &str) -> ModsResult<JsValue> {
    match v {
        JsValue::Undefined => Err(type_error(format!("Cannot read properties of undefined (reading '{key}')"))),
        JsValue::Null => Err(type_error(format!("Cannot read properties of null (reading '{key}')"))),
        other => Ok(prop(other, key)),
    }
}

/// A handler's `async ({ key }) => …` given its payload.
pub fn destructure(v: &JsValue, key: &str) -> ModsResult<JsValue> {
    match v {
        JsValue::Undefined => Err(type_error(format!("Cannot destructure property '{key}' of 'undefined' as it is undefined."))),
        JsValue::Null => Err(type_error(format!("Cannot destructure property '{key}' of 'object null' as it is null."))),
        other => Ok(prop(other, key)),
    }
}

/// `new Date(ms).toString()` with the zone's IANA name in the parentheses (V8 writes ICU's long
/// name there, "Central European Standard Time", which is not made here: PORT_NOTES.md).
pub fn date_text(ms: f64) -> String {
    let tz = js_date::local_zone();
    let Some(f) = js_date::local_fields(ms, &tz) else {
        return "Invalid Date".to_string();
    };
    let local = js_date::make_day(f.year as f64, f64::from(f.month), f64::from(f.date)) * js_date::MS_PER_DAY
        + js_date::make_time(f64::from(f.hours), f64::from(f.minutes), f64::from(f.seconds), f64::from(f.milliseconds));
    let offset = ((local - ms) / 60_000.0).round() as i64;
    let days = (local / js_date::MS_PER_DAY).floor();
    let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][(days.rem_euclid(7.0)) as usize];
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][f.month as usize];
    let year = if f.year < 0 { format!("-{:06}", -f.year) } else { format!("{:04}", f.year) };
    let sign = if offset < 0 { '-' } else { '+' };
    format!(
        "{weekday} {month} {:02} {year} {:02}:{:02}:{:02} GMT{sign}{:02}{:02} ({})",
        f.date,
        f.hours,
        f.minutes,
        f.seconds,
        offset.abs() / 60,
        offset.abs() % 60,
        tz.name()
    )
}

/// `String(v)` (a template literal's text of it). A typed array's text is its elements'.
pub fn string_of(v: &JsValue) -> String {
    match v {
        JsValue::Undefined => "undefined".into(),
        JsValue::Null => "null".into(),
        JsValue::Bool(b) => b.to_string(),
        JsValue::Number(n) => number_to_string(*n),
        JsValue::String(s) => s.clone(),
        JsValue::Date(ms) => date_text(*ms),
        // `Array.prototype.join`: null and undefined are the empty string.
        JsValue::Array(items) => items.iter().map(|item| if item.is_nullish() { String::new() } else { string_of(item) }).collect::<Vec<_>>().join(","),
        JsValue::Object(_) => "[object Object]".into(),
        JsValue::Other(_) => match tag(v) {
            Some("bigint") => tag_field(v, "v").and_then(Value::as_str).unwrap_or("0").to_string(),
            Some("map") => "[object Map]".into(),
            Some("set") => "[object Set]".into(),
            Some("bytes") => {
                let t = tag_field(v, "t").and_then(Value::as_str).unwrap_or("Uint8Array");
                match t {
                    "Uint8Array" | "Uint8ClampedArray" | "Buffer" => ppo_ipc::js::base64_decode(tag_field(v, "v").and_then(Value::as_str).unwrap_or(""))
                        .unwrap_or_default()
                        .iter()
                        .map(u8::to_string)
                        .collect::<Vec<_>>()
                        .join(","),
                    other => format!("[object {other}]"),
                }
            }
            Some("error") => {
                let name = tag_field(v, "name").and_then(Value::as_str).unwrap_or("Error");
                match tag_field(v, "message").and_then(Value::as_str).unwrap_or("") {
                    "" => name.to_string(),
                    message => format!("{name}: {message}"),
                }
            }
            // A RegExp, a wrapper object, a cycle's place: as ppo-common reads them.
            Some("regexp" | "booleanObject" | "numberObject" | "stringObject" | "bigintObject" | "ref") => ppo_common::js_payload::string_of(v),
            _ => "[object Object]".into(),
        },
    }
}

/// Node's ERR_INVALID_ARG_TYPE "Received ..." part.
pub fn received(v: &JsValue) -> String {
    match v {
        JsValue::Undefined => "Received undefined".into(),
        JsValue::Null => "Received null".into(),
        JsValue::Bool(b) => format!("Received type boolean ({b})"),
        JsValue::Number(n) => {
            let text = if *n == 0.0 && n.is_sign_negative() { "-0".to_string() } else { number_to_string(*n) };
            format!("Received type number ({text})")
        }
        JsValue::String(s) => {
            // util.inspect's text, cut at 25 characters.
            let mut shown: String = s.chars().take(25).collect();
            if s.chars().count() > 25 {
                shown.push_str("...");
            }
            format!("Received type string ('{shown}')")
        }
        JsValue::Date(_) => "Received an instance of Date".into(),
        JsValue::Array(_) => "Received an instance of Array".into(),
        JsValue::Object(_) => "Received an instance of Object".into(),
        JsValue::Other(_) => match tag(v) {
            Some("bigint") => format!("Received type bigint ({}n)", string_of(v)),
            Some("map") => "Received an instance of Map".into(),
            Some("set") => "Received an instance of Set".into(),
            Some("error") => "Received an instance of Error".into(),
            Some("bytes") => format!("Received an instance of {}", tag_field(v, "t").and_then(Value::as_str).unwrap_or("Uint8Array")),
            Some("regexp" | "booleanObject" | "numberObject" | "stringObject" | "bigintObject") => ppo_common::js_payload::received(v),
            _ => "Received an instance of Object".into(),
        },
    }
}

/// Node's TypeError of a function given `v` for its argument `name` of the type `expected`.
pub fn invalid_arg_type(name: &str, expected: &str, v: &JsValue) -> ModsError {
    ModsError::named("TypeError [ERR_INVALID_ARG_TYPE]", format!("The \"{name}\" argument must be of type {expected}. {}", received(v)))
}

/// A path for `path.join`/`path.resolve` (`name` is the argument's: "path", "paths[0]").
pub fn path_text<'a>(name: &str, v: &'a JsValue) -> ModsResult<&'a str> {
    match v {
        JsValue::String(s) => Ok(s),
        other => Err(invalid_arg_type(name, "string", other)),
    }
}

/// A path for `fs` (`open`, `stat`): text (a Buffer or URL is not sent by the page).
pub fn fs_path<'a>(v: &'a JsValue) -> ModsResult<&'a str> {
    match v {
        JsValue::String(s) => Ok(s),
        other => Err(invalid_arg_type("path", "string or an instance of Buffer or URL", other)),
    }
}

/// Whether there is a BigInt anywhere in the value.
pub fn has_bigint(v: &JsValue) -> bool {
    match v {
        JsValue::Array(items) => items.iter().any(has_bigint),
        JsValue::Object(object) => object.iter().any(|(_, item)| has_bigint(item)),
        JsValue::Other(_) => {
            is_bigint(v)
                || (tag(v) == Some("bytes")
                    && matches!(tag_field(v, "t").and_then(Value::as_str), Some("BigInt64Array" | "BigUint64Array"))
                    && tag_field(v, "v").and_then(Value::as_str).is_some_and(|bytes| !bytes.is_empty()))
        }
        _ => false,
    }
}

/// utils/ipc.ts's wrapper: after the handler answered, the payload is written with
/// `JSON.stringify` for its hash, which throws for a BigInt anywhere in it; the endpoint then
/// rejects with that. It writes `payload || {}`: a falsy payload (0n) is written as `{}`, no error.
pub fn hashed<T>(payload: &JsValue, answer: T) -> ModsResult<T> {
    // (A BigInt, or an object that contains itself, whichever JSON.stringify meets first.)
    match ppo_common::js_payload::json_failure(payload) {
        Some(err) => Err(type_error(err.message)),
        None => Ok(answer),
    }
}

/// `!v`.
pub fn falsy(v: &JsValue) -> bool {
    match v {
        JsValue::Other(_) if is_bigint(v) => string_of(v) == "0",
        other => !other.truthy(),
    }
}

/// An id the page sent, for `builds.find((b) => b.id === id)`: the text, or one no game has.
pub fn id_arg(v: &JsValue) -> String {
    match v {
        JsValue::String(s) => s.clone(),
        _ => NO_ID.to_owned(),
    }
}

/// The id of no game (a value that is no text equals no game's id).
pub const NO_ID: &str = "\u{0}(not text)";

/// `Array.from(v)` of a value read as text (`cleanName`, codes.ts's `clean`): a text's characters, a
/// list's elements' texts; undefined and null are not iterable; anything else has no length, so
/// none. An element kept is one `>= " "` and not DEL (compared as JavaScript compares it with a
/// text: a number with 0, anything else by its text).
pub fn printable_chars(v: &JsValue) -> ModsResult<String> {
    match v {
        JsValue::Undefined => Err(type_error("undefined is not iterable (cannot read property Symbol(Symbol.iterator))")),
        JsValue::Null => Err(type_error("object null is not iterable (cannot read property Symbol(Symbol.iterator))")),
        JsValue::String(s) => Ok(s.chars().filter(|&c| c >= ' ' && c != '\u{7f}').collect()),
        JsValue::Array(items) => Ok(items
            .iter()
            .filter_map(|item| {
                let kept = match item {
                    JsValue::String(s) => s.as_str() >= " " && s != "\u{7f}",
                    JsValue::Number(n) => *n >= 0.0,
                    JsValue::Bool(_) => true,
                    JsValue::Null => true,
                    JsValue::Undefined => false,
                    other => string_of(other).as_str() >= " ",
                };
                kept.then(|| if item.is_nullish() { String::new() } else { string_of(item) })
            })
            .collect()),
        _ => Ok(String::new()),
    }
}

/// What `JSON.stringify` writes of the value (None: it leaves it out, as an undefined), or its
/// TypeError for a BigInt.
pub fn json_of(v: &JsValue) -> ModsResult<Option<Value>> {
    Ok(Some(match v {
        JsValue::Undefined => return Ok(None),
        JsValue::Null => Value::Null,
        JsValue::Bool(b) => Value::Bool(*b),
        JsValue::Number(n) if n.is_finite() => serde_json::Number::from_f64(if *n == 0.0 { 0.0 } else { *n })
            .map(|n| if n.as_f64().is_some_and(|f| f.fract() == 0.0 && f.abs() < 9.0e15) { Value::from(n.as_f64().unwrap_or(0.0) as i64) } else { Value::Number(n) })
            .unwrap_or(Value::Null),
        JsValue::Number(_) => Value::Null,
        JsValue::String(s) => Value::String(s.clone()),
        JsValue::Date(ms) => js_date::to_iso_string(*ms).map_or(Value::Null, Value::String),
        JsValue::Array(items) => Value::Array(items.iter().map(|item| json_of(item).map(|v| v.unwrap_or(Value::Null))).collect::<ModsResult<_>>()?),
        JsValue::Object(object) => {
            let mut out = serde_json::Map::new();
            for (key, item) in object.iter() {
                if let Some(item) = json_of(item)? {
                    out.insert(key.clone(), item);
                }
            }
            Value::Object(out)
        }
        JsValue::Other(_) if is_bigint(v) => return Err(type_error("Do not know how to serialize a BigInt")),
        JsValue::Other(_) => Value::Object(serde_json::Map::new()),
    }))
}

/// Node's fs errors on Windows name a relative path made absolute ("open 'C:\\work\\x'"); ppo-common's
/// name it as given. The error of an fs call on `path` (an empty one stays '').
pub fn fs_error_named(err: ModsError, path: &str) -> ModsError {
    if path.is_empty() || !cfg!(windows) || ppo_common::node_path::is_absolute(path) {
        return err;
    }
    let resolved = ppo_common::node_path::resolve(&[path]);
    ModsError { message: err.message.replace(&format!("'{path}'"), &format!("'{resolved}'")), ..err }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn wire(value: Value) -> JsValue {
        JsValue::from_wire(&value)
    }

    #[test]
    fn the_hash_fails_for_a_bigint_but_not_for_0n_alone_or_an_empty_bigint_array() {
        assert!(hashed(&wire(json!({"$ppo": "bigint", "v": "0"})), ()).is_ok());
        assert!(hashed(&wire(json!({"$ppo": "bigint", "v": "1"})), ()).is_err());
        assert!(hashed(&wire(json!({"a": {"$ppo": "bigint", "v": "0"}})), ()).is_err());
        assert!(hashed(&wire(json!([{"$ppo": "bytes", "t": "BigInt64Array", "v": ""}])), ()).is_ok());
        assert!(hashed(&wire(json!([{"$ppo": "bytes", "t": "BigInt64Array", "v": "AQAAAAAAAAA="}])), ()).is_err());
        assert!(hashed(&wire(json!({"$ppo": "map", "v": [[{"$ppo": "bigint", "v": "1"}, 1]]})), ()).is_ok());
    }
}
