//! A payload as the Electron launcher's main process had it: a structured clone of what the page
//! sent, any value at all, which the endpoints' code takes as JavaScript takes it (a property of a
//! number is `undefined`, `Math.max` converts its argument, Node's path functions refuse what is no
//! text). Not a file of the TypeScript: what the handlers of setup.ts do with a value of another
//! shape than ipc.ts names, with V8's and Node's texts. Checked by tests/payload.rs against
//! tests/golden/payload.json.
//!
//! The texts that name a variable are those of the launcher's bundle (release/app/dist/main/app.js,
//! esbuild's minified names: `e.map is not a function`), which the Electron launcher runs; run from
//! the TypeScript the names are the source's (`rootFolders.map is not a function`).

use ppo_common::js::{number_to_string, string_to_number};
use ppo_common::js_date;
use ppo_common::js_value::JsValue;
use ppo_ipc::js::TAG;
use ppo_ipc::IpcError;
use serde_json::Value;

/// The payload as a handler's code had it: the handlers are registered with `handle_wire`, so this
/// is the bridge's value, where no payload (undefined) and null are two things, as in Electron.
pub fn of(payload: &Value) -> JsValue {
    JsValue::from_wire(payload)
}

/// An error thrown with its whole `String(err)` text ("TypeError: ...").
pub fn thrown(text: impl Into<String>) -> IpcError {
    IpcError::named("", text)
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

/// `v.key` (or `const { key = … } = v`): undefined and null have no properties.
pub fn read(v: &JsValue, key: &str) -> Result<JsValue, IpcError> {
    match v {
        JsValue::Undefined => Err(thrown(format!("TypeError: Cannot read properties of undefined (reading '{key}')"))),
        JsValue::Null => Err(thrown(format!("TypeError: Cannot read properties of null (reading '{key}')"))),
        other => Ok(prop(other, key)),
    }
}

/// A handler's `async ({ key }) => …` given its payload.
pub fn destructure(v: &JsValue, key: &str) -> Result<JsValue, IpcError> {
    match v {
        JsValue::Undefined => Err(thrown(format!("TypeError: Cannot destructure property '{key}' of 'undefined' as it is undefined."))),
        JsValue::Null => Err(thrown(format!("TypeError: Cannot destructure property '{key}' of 'object null' as it is null."))),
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

/// The elements of a typed array the bridge sent as bytes, as numbers (a BigInt array's as text).
fn byte_elements(v: &JsValue) -> Option<Vec<String>> {
    let bytes = ppo_ipc::js::base64_decode(tag_field(v, "v")?.as_str()?)?;
    let t = tag_field(v, "t").and_then(Value::as_str).unwrap_or("Uint8Array");
    let numbers = |size: usize, read: &dyn Fn(&[u8]) -> f64| bytes.chunks_exact(size).map(|b| number_to_string(read(b))).collect();
    Some(match t {
        "Int8Array" => numbers(1, &|b| f64::from(b[0] as i8)),
        "Uint16Array" => numbers(2, &|b| f64::from(u16::from_le_bytes([b[0], b[1]]))),
        "Int16Array" => numbers(2, &|b| f64::from(i16::from_le_bytes([b[0], b[1]]))),
        "Uint32Array" => numbers(4, &|b| f64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))),
        "Int32Array" => numbers(4, &|b| f64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))),
        "Float32Array" => numbers(4, &|b| f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))),
        "Float64Array" => numbers(8, &|b| f64::from_le_bytes(b.try_into().expect("8 bytes"))),
        "BigInt64Array" => bytes.chunks_exact(8).map(|b| i64::from_le_bytes(b.try_into().expect("8 bytes")).to_string()).collect(),
        "BigUint64Array" => bytes.chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().expect("8 bytes")).to_string()).collect(),
        "ArrayBuffer" | "DataView" => return None,
        _ => numbers(1, &|b| f64::from(b[0])),
    })
}

/// `String(v)` (a template literal's text of it).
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
            Some("bytes") => match byte_elements(v) {
                Some(elements) => elements.join(","),
                None => format!("[object {}]", tag_field(v, "t").and_then(Value::as_str).unwrap_or("ArrayBuffer")),
            },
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

/// `Number(v)` (what `Math.max` and `+` do with it); a BigInt is V8's TypeError.
pub fn to_number(v: &JsValue) -> Result<f64, IpcError> {
    Ok(match v {
        JsValue::Undefined => f64::NAN,
        JsValue::Null => 0.0,
        JsValue::Bool(b) => f64::from(u8::from(*b)),
        JsValue::Number(n) => *n,
        JsValue::String(s) => string_to_number(s),
        JsValue::Date(ms) => *ms,
        JsValue::Array(_) => string_to_number(&string_of(v)),
        JsValue::Object(_) => f64::NAN,
        JsValue::Other(_) if is_bigint(v) => return Err(thrown("TypeError: Cannot convert a BigInt value to a number")),
        // A wrapper object is its primitive's number (a BigInt object's the same TypeError).
        JsValue::Other(_) if ppo_common::js_payload::wrapped(v).is_some() => return to_number(&ppo_common::js_payload::wrapped(v).expect("a wrapper")),
        JsValue::Other(_) => match byte_elements(v) {
            Some(_) => string_to_number(&string_of(v)),
            None => f64::NAN,
        },
    })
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
            _ => "Received an instance of Object".into(),
        },
    }
}

/// Node's TypeError of a function given `v` for its argument `name` of the type `expected`.
pub fn invalid_arg_type(name: &str, expected: &str, v: &JsValue) -> IpcError {
    thrown(format!("TypeError [ERR_INVALID_ARG_TYPE]: The \"{name}\" argument must be of type {expected}. {}", received(v)))
}

/// A path function's argument (`path.basename`, `path.extname`, `path.relative`'s `to`).
pub fn path_text<'a>(name: &str, v: &'a JsValue) -> Result<&'a str, IpcError> {
    match v {
        JsValue::String(s) => Ok(s),
        other => Err(invalid_arg_type(name, "string", other)),
    }
}

/// Whether there is a BigInt anywhere in the value (in a typed array's elements too).
pub fn has_bigint(v: &JsValue) -> bool {
    match v {
        JsValue::Array(items) => items.iter().any(has_bigint),
        JsValue::Object(object) => object.iter().any(|(_, item)| has_bigint(item)),
        JsValue::Other(_) => {
            is_bigint(v)
                || (tag(v) == Some("bytes")
                    && matches!(tag_field(v, "t").and_then(Value::as_str), Some("BigInt64Array" | "BigUint64Array"))
                    && byte_elements(v).is_some_and(|elements| !elements.is_empty()))
        }
        _ => false,
    }
}

/// utils/ipc.ts's wrapper: after the handler answered, the payload is written with
/// `JSON.stringify` for its hash, which throws for a BigInt anywhere in it; the endpoint then
/// rejects with that. It writes `payload || {}`: a falsy payload (0n) is written as `{}`, no error.
pub fn hashed<T>(payload: &JsValue, answer: T) -> Result<T, IpcError> {
    // (A BigInt, or an object that contains itself, whichever JSON.stringify meets first.)
    match ppo_common::js_payload::json_failure(payload) {
        Some(err) => Err(thrown(err.js_string())),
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

/// The bytes `Buffer.from(v, "base64")` gives, or its TypeError (Node 20's `Buffer.from`).
pub fn buffer_from_base64(v: &JsValue) -> Result<Vec<u8>, IpcError> {
    let refused = || {
        thrown(format!(
            "TypeError [ERR_INVALID_ARG_TYPE]: The first argument must be of type string or an instance of Buffer, ArrayBuffer, or Array or an Array-like Object. {}",
            received(v)
        ))
    };
    let array_like = |items: &[JsValue]| -> Vec<u8> {
        items.iter().map(|item| to_number(item).map_or(0, |n| if n.is_finite() { (n.trunc().rem_euclid(256.0)) as u8 } else { 0 })).collect()
    };
    match v {
        JsValue::String(s) => Ok(crate::database_replay_provider::continuation::base64_bytes(s)),
        JsValue::Array(items) => Ok(array_like(items)),
        // (Its `valueOf` is a number; it is read through `Symbol.toPrimitive("string")`.)
        JsValue::Date(ms) => Ok(crate::database_replay_provider::continuation::base64_bytes(&date_text(*ms))),
        JsValue::Object(object) => {
            if let Some(length) = object.get("length") {
                let length = to_number(length).unwrap_or(f64::NAN);
                let length = if length.is_finite() && length > 0.0 { length.trunc() as usize } else { 0 };
                let items: Vec<JsValue> = (0..length).map(|i| object.get(&i.to_string()).cloned().unwrap_or(JsValue::Undefined)).collect();
                return Ok(array_like(&items));
            }
            if object.get("type") == Some(&JsValue::String("Buffer".into())) {
                if let Some(JsValue::Array(data)) = object.get("data") {
                    return Ok(array_like(data));
                }
            }
            Err(refused())
        }
        JsValue::Other(_) if tag(v) == Some("bytes") => {
            Ok(ppo_ipc::js::base64_decode(tag_field(v, "v").and_then(Value::as_str).unwrap_or("")).unwrap_or_default())
        }
        _ => Err(refused()),
    }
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
