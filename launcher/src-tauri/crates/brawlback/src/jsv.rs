//! The original's checks on values it got from JSON (`isRecord`, `isText`, `isInt`), `String(value)` and
//! `JSON.stringify(value)` (compact), over `ppo_settings::js_value::JsValue`.

use ppo_common::js;
use ppo_settings::js_value::{JsObject, JsValue};

pub const UNDEFINED: JsValue = JsValue::Undefined;

/// `value[key]`, `undefined` when absent.
pub fn get<'a>(value: &'a JsValue, key: &str) -> &'a JsValue {
    value.get(key).unwrap_or(&UNDEFINED)
}

/// `typeof value === "object" && value !== null && !Array.isArray(value)`.
pub fn is_record(value: &JsValue) -> bool {
    matches!(value, JsValue::Object(_) | JsValue::Date(_) | JsValue::Other(_))
}

/// `typeof value === "string" && value.length > 0`.
pub fn is_text(value: &JsValue) -> Option<&str> {
    match value {
        JsValue::String(s) if !s.is_empty() => Some(s),
        _ => None,
    }
}

/// `typeof value === "string"`.
pub fn as_string(value: &JsValue) -> Option<&str> {
    match value {
        JsValue::String(s) => Some(s),
        _ => None,
    }
}

/// `Number.isInteger(value) && value >= min && value <= max`: the number.
pub fn is_int(value: &JsValue, min: f64, max: f64) -> Option<f64> {
    match value {
        JsValue::Number(n) if js::is_integer(*n) && *n >= min && *n <= max => Some(*n),
        _ => None,
    }
}

/// `String(value)` of what JSON.parse gives.
pub fn js_string(value: &JsValue) -> String {
    match value {
        JsValue::Undefined => "undefined".into(),
        JsValue::Null => "null".into(),
        JsValue::Bool(b) => b.to_string(),
        JsValue::Number(n) => js::number_to_string(*n),
        JsValue::String(s) => s.clone(),
        JsValue::Array(items) => items
            .iter()
            .map(|item| if item.is_nullish() { String::new() } else { js_string(item) })
            .collect::<Vec<_>>()
            .join(","),
        // A page's RegExp, wrapper object or cycle's place (the bridge's tags): ppo-common's text.
        JsValue::Other(_) if matches!(ppo_common::js_payload::tag(value), Some("regexp" | "booleanObject" | "numberObject" | "stringObject" | "bigintObject" | "ref")) => {
            ppo_common::js_payload::string_of(value)
        }
        JsValue::Object(_) | JsValue::Other(_) => "[object Object]".into(),
        JsValue::Date(ms) => js::number_to_string(*ms),
    }
}

/// `value ?? ""` then `String(...)`.
pub fn js_string_or_empty(value: &JsValue) -> String {
    if value.is_nullish() {
        String::new()
    } else {
        js_string(value)
    }
}

/// `JSON.stringify(value)` (no indent); `None` for `undefined`.
pub fn stringify(value: &JsValue) -> Option<String> {
    let mut out = String::new();
    write(value, &mut out).then_some(out)
}

fn write(value: &JsValue, out: &mut String) -> bool {
    match value {
        JsValue::Undefined => return false,
        JsValue::Null => out.push_str("null"),
        JsValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        JsValue::Number(n) => {
            if n.is_finite() {
                out.push_str(&js::number_to_string(*n))
            } else {
                out.push_str("null")
            }
        }
        JsValue::String(s) => out.push_str(&js::json_string(s)),
        JsValue::Date(ms) => match ppo_settings::js_json::date_to_iso_string(*ms) {
            Some(text) => out.push_str(&js::json_string(&text)),
            None => out.push_str("null"),
        },
        JsValue::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if !write(item, out) {
                    out.push_str("null");
                }
            }
            out.push(']');
        }
        JsValue::Object(object) => {
            out.push('{');
            let mut first = true;
            for (key, item) in object.iter() {
                let mut piece = String::new();
                if write(item, &mut piece) {
                    if !first {
                        out.push(',');
                    }
                    first = false;
                    out.push_str(&js::json_string(key));
                    out.push(':');
                    out.push_str(&piece);
                }
            }
            out.push('}');
        }
        JsValue::Other(v) => out.push_str(&v.to_string()),
    }
    true
}

/// An object from `(key, value)` pairs in the order an object literal writes them.
pub fn object<const N: usize>(pairs: [(&str, JsValue); N]) -> JsValue {
    let mut o = JsObject::new();
    for (k, v) in pairs {
        o.set(k, v);
    }
    JsValue::Object(o)
}

pub fn s(text: &str) -> JsValue {
    JsValue::String(text.to_string())
}

pub fn n(number: f64) -> JsValue {
    JsValue::Number(number)
}

/// `Buffer.from(text, "hex")`: pairs of hex digits up to the first that is not one.
pub fn hex_bytes(text: &str) -> Vec<u8> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < b.len() {
        let (Some(h), Some(l)) = ((b[i] as char).to_digit(16), (b[i + 1] as char).to_digit(16)) else { break };
        out.push((h * 16 + l) as u8);
        i += 2;
    }
    out
}
