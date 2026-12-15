//! A payload's values as the Electron launcher's main process had them: a structured clone of
//! what the page sent, so a field can be any value the page can make (a number that is NaN, a
//! BigInt, a Date, bytes, a Map). Here they come in the bridge's form (`ppo_ipc::js`, after
//! `plain`: `undefined` fields are gone, the other values JSON has no word for are tagged
//! objects). Not a file of the TypeScript: what JavaScript does with such a value where the
//! endpoints' code takes it as it is (`!!v`, `===`, `String(v)`, `JSON.stringify`).
//! Checked against the original in tests/payload.rs (tests/golden/payload.json).

use ppo_common::js::number_to_string;
use ppo_common::js_json::date_to_iso_string;
use ppo_ipc::js::{base64_decode, TAG};
use ppo_ipc::IpcError;
use serde_json::{Map, Number, Value};

/// The error `JSON.stringify` throws for a BigInt.
pub const BIGINT_JSON: &str = "Do not know how to serialize a BigInt";

fn tag(v: &Value) -> Option<&str> {
    v.as_object()?.get(TAG)?.as_str()
}

/// `undefined` as the bridge writes it.
pub fn tag_is_undefined(v: &Value) -> bool {
    tag(v) == Some("undefined")
}

/// A value the bridge tagged (no plain object: it has no properties the code reads).
pub fn is_tagged(v: &Value) -> bool {
    tag(v).is_some()
}

fn text_field<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// A tagged number's value (NaN, the infinities, -0).
fn tagged_number(v: &Value) -> f64 {
    match text_field(v, "v") {
        "-0" => -0.0,
        "Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ => f64::NAN,
    }
}

/// The elements of a typed array the bridge sent as bytes: numbers, or BigInts as their text.
enum Elements {
    Numbers(Vec<f64>),
    BigInts(Vec<String>),
    /// An ArrayBuffer or a DataView: no elements of its own.
    None,
}

fn elements(v: &Value) -> Elements {
    let bytes = base64_decode(text_field(v, "v")).unwrap_or_default();
    let numbers = |size: usize, read: &dyn Fn(&[u8]) -> f64| Elements::Numbers(bytes.chunks_exact(size).map(read).collect());
    match v.get("t").and_then(Value::as_str).unwrap_or("Uint8Array") {
        "Int8Array" => numbers(1, &|b| f64::from(b[0] as i8)),
        "Uint16Array" => numbers(2, &|b| f64::from(u16::from_le_bytes([b[0], b[1]]))),
        "Int16Array" => numbers(2, &|b| f64::from(i16::from_le_bytes([b[0], b[1]]))),
        "Uint32Array" => numbers(4, &|b| f64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))),
        "Int32Array" => numbers(4, &|b| f64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))),
        "Float32Array" => numbers(4, &|b| f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))),
        "Float64Array" => numbers(8, &|b| f64::from_le_bytes(b.try_into().expect("8 bytes"))),
        "BigInt64Array" => {
            Elements::BigInts(bytes.chunks_exact(8).map(|b| i64::from_le_bytes(b.try_into().expect("8 bytes")).to_string()).collect())
        }
        "BigUint64Array" => {
            Elements::BigInts(bytes.chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().expect("8 bytes")).to_string()).collect())
        }
        "ArrayBuffer" | "DataView" => Elements::None,
        // Uint8Array, Uint8ClampedArray, and what the bridge sends as one.
        _ => Elements::Numbers(bytes.iter().map(|b| f64::from(*b)).collect()),
    }
}

/// `!!v`.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) => true,
        Value::Object(_) => match tag(v) {
            Some("undefined") => false,
            Some("number") => {
                let n = tagged_number(v);
                n != 0.0 && !n.is_nan()
            }
            Some("bigint") => text_field(v, "v") != "0",
            _ => true,
        },
    }
}

/// `[...v]`: the items of an iterable value (a list's, a text's characters by code point, a Set's,
/// a Map's `[key, value]` pairs, a typed array's elements); `None` when it is not iterable.
pub fn spread(v: &Value) -> Option<Vec<Value>> {
    match v {
        Value::Array(items) => Some(items.clone()),
        Value::String(text) => Some(text.chars().map(|c| Value::String(c.into())).collect()),
        Value::Object(_) => match tag(v) {
            Some("set" | "map") => Some(v.get("v").and_then(Value::as_array).cloned().unwrap_or_default()),
            Some("bytes") => match elements(v) {
                Elements::Numbers(numbers) => Some(numbers.into_iter().map(|n| Number::from_f64(n).map_or(Value::Null, Value::Number)).collect()),
                Elements::BigInts(texts) => Some(texts.into_iter().map(|t| serde_json::json!({ TAG: "bigint", "v": t })).collect()),
                Elements::None => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// `a === b` of two values cloned each on its own: an object is never another's.
pub fn strict_equals(a: &Value, b: &Value) -> bool {
    let number = |v: &Value| match v {
        Value::Number(n) => n.as_f64(),
        _ if tag(v) == Some("number") => Some(tagged_number(v)),
        _ => None,
    };
    if let (Some(x), Some(y)) = (number(a), number(b)) {
        return x == y;
    }
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::String(x), Value::String(y)) => x == y,
        _ => match (tag(a), tag(b)) {
            (Some("undefined"), Some("undefined")) => true,
            (Some("bigint"), Some("bigint")) => text_field(a, "v") == text_field(b, "v"),
            _ => false,
        },
    }
}

/// `String(v)`: a Date's is its local time with the zone (ppo_common::js_payload::date_text, the
/// zone named by its IANA name where V8 writes ICU's long one). (`Option` for the callers: always some.)
pub fn string_of(v: &Value) -> Option<String> {
    Some(match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        // `Array.prototype.join`: null and undefined are the empty string.
        Value::Array(items) => {
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                parts.push(if item.is_null() || tag(item) == Some("undefined") { String::new() } else { string_of(item)? });
            }
            parts.join(",")
        }
        Value::Object(_) => match tag(v) {
            None => "[object Object]".into(),
            Some("undefined") => "undefined".into(),
            Some("number") => number_to_string(tagged_number(v)),
            Some("bigint") => text_field(v, "v").to_owned(),
            Some("date") => ppo_common::js_payload::date_text(v.get("v").and_then(Value::as_f64).unwrap_or(f64::NAN)),
            Some("bytes") => match elements(v) {
                Elements::Numbers(numbers) => numbers.iter().map(|n| number_to_string(*n)).collect::<Vec<_>>().join(","),
                Elements::BigInts(texts) => texts.join(","),
                Elements::None => format!("[object {}]", text_field(v, "t")),
            },
            Some("map") => "[object Map]".into(),
            Some("set") => "[object Set]".into(),
            // A clone keeps an error's name only when it is one of JavaScript's own.
            Some("error") => {
                let name = match text_field(v, "name") {
                    name @ ("Error" | "EvalError" | "RangeError" | "ReferenceError" | "SyntaxError" | "TypeError" | "URIError") => name,
                    _ => "Error",
                };
                match text_field(v, "message") {
                    "" => name.to_owned(),
                    message => format!("{name}: {message}"),
                }
            }
            // A RegExp, a wrapper object, a cycle's place: as ppo-common reads them.
            Some("regexp" | "booleanObject" | "numberObject" | "stringObject" | "bigintObject" | "ref") => {
                ppo_common::js_payload::string_of(&ppo_common::js_value::JsValue::from_wire(v))
            }
            Some(_) => "[object Object]".into(),
        },
    })
}

fn number_json(n: f64) -> Value {
    if !n.is_finite() {
        Value::Null
    } else if n == 0.0 {
        Value::Number(0.into())
    } else {
        Number::from_f64(n).map_or(Value::Null, Value::Number)
    }
}

/// What `JSON.stringify` writes of `v` as a property's value, as plain JSON (`None`: left out,
/// `undefined`), or the TypeError it throws (a BigInt anywhere in it).
pub fn to_json(v: &Value) -> Result<Option<Value>, IpcError> {
    let bigint = || IpcError::named("TypeError", BIGINT_JSON);
    Ok(Some(match v {
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(to_json(item)?.unwrap_or(Value::Null));
            }
            Value::Array(out)
        }
        Value::Object(map) => match tag(v) {
            None => {
                let mut out = Map::new();
                for (key, item) in map {
                    if let Some(item) = to_json(item)? {
                        out.insert(key.clone(), item);
                    }
                }
                Value::Object(out)
            }
            Some("undefined") => return Ok(None),
            Some("number") => number_json(tagged_number(v)),
            Some("bigint") => return Err(bigint()),
            Some("date") => match v.get("v").and_then(Value::as_f64).and_then(date_to_iso_string) {
                Some(text) => Value::String(text),
                None => Value::Null,
            },
            Some("bytes") => match elements(v) {
                Elements::Numbers(numbers) => {
                    Value::Object(numbers.iter().enumerate().map(|(i, n)| (i.to_string(), number_json(*n))).collect())
                }
                Elements::BigInts(texts) if !texts.is_empty() => return Err(bigint()),
                _ => Value::Object(Map::new()),
            },
            // A Boolean, Number or String object is its primitive; a BigInt object throws as a BigInt.
            Some("booleanObject" | "numberObject" | "stringObject") => return to_json(v.get("v").unwrap_or(&Value::Null)),
            Some("bigintObject") => return Err(bigint()),
            // An object met again inside itself: V8's error, with the lines of its place in the whole
            // value, which this part alone does not know.
            Some("ref") => return Err(IpcError::named("TypeError", "Converting circular structure to JSON")),
            // A Map, a Set, an Error, a RegExp: no enumerable properties of their own.
            Some(_) => Value::Object(Map::new()),
        },
        other => other.clone(),
    }))
}

/// utils/ipc.ts's wrapper: after the handler, the payload is written with `JSON.stringify` (for
/// its hash), which throws for a BigInt anywhere in it; the endpoint then rejects with that. It
/// writes `payload || {}`: a falsy payload (0n) is written as `{}`, no error.
/// (ppo-common's `json_failure`: also a BigInt object's error and, for an object that contains
/// itself, V8's "Converting circular structure to JSON" with its lines.)
pub fn payload_hash_error(payload: &Value) -> Option<IpcError> {
    ppo_common::js_payload::json_failure(&ppo_common::js_value::JsValue::from_wire(payload))
}
