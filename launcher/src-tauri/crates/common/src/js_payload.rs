//! A main endpoint's payload as the Electron launcher's handler had it: a structured clone of what
//! the page sent, any value at all, read as JavaScript reads it. Not a file of the TypeScript: what
//! a handler of setup.ts does with a value of another shape than its ipc.ts names, and what
//! utils/ipc.ts's wrapper does after it, with V8's texts. For handlers registered with
//! `Registry::handle_wire` (the bridge's value, where no payload and null are two things).
//!
//! (ppo-replays, ppo-dolphin-mods, ppo-dolphin-games and ppo-project-punch have their own copies of
//! some of these, written before this module.)

use crate::js::number_to_string;
use crate::js_value::JsValue;
use ppo_ipc::js::TAG;
use ppo_ipc::IpcError;
use serde_json::Value;

/// The payload as the handler's code had it.
pub fn of(wire: &Value) -> JsValue {
    JsValue::from_wire(wire)
}

/// V8's TypeError.
pub fn type_error(message: impl Into<String>) -> IpcError {
    IpcError::named("TypeError", message)
}

/// The tag of a value the bridge carries tagged (a BigInt is "bigint", a Map "map").
pub fn tag(v: &JsValue) -> Option<&str> {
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

/// `v.key` for a value that is not undefined or null: a plain object's own property; anything
/// else's is undefined (for the keys the endpoints read: none is a method, a length or an index).
pub fn prop(v: &JsValue, key: &str) -> JsValue {
    match v {
        JsValue::Object(object) => object.get(key).cloned().unwrap_or(JsValue::Undefined),
        _ => JsValue::Undefined,
    }
}

/// `v.key`: undefined and null have no properties.
pub fn read(v: &JsValue, key: &str) -> Result<JsValue, IpcError> {
    match v {
        JsValue::Undefined => Err(type_error(format!("Cannot read properties of undefined (reading '{key}')"))),
        JsValue::Null => Err(type_error(format!("Cannot read properties of null (reading '{key}')"))),
        other => Ok(prop(other, key)),
    }
}

/// A handler's `async ({ key, ... }) => …` given its payload: the first key named (`key`) in V8's
/// error when the payload is undefined or null.
pub fn destructure(v: &JsValue, key: &str) -> Result<JsValue, IpcError> {
    match v {
        JsValue::Undefined => Err(type_error(format!("Cannot destructure property '{key}' of 'undefined' as it is undefined."))),
        JsValue::Null => Err(type_error(format!("Cannot destructure property '{key}' of 'object null' as it is null."))),
        other => Ok(prop(other, key)),
    }
}

/// `({ key = default })`'s value: the default where the property is undefined (not null).
pub fn or_default(v: JsValue, default: JsValue) -> JsValue {
    if v.is_undefined() {
        default
    } else {
        v
    }
}

/// `!!v` (a BigInt is false only for 0n).
pub fn truthy(v: &JsValue) -> bool {
    if is_bigint(v) {
        return tag_field(v, "v").and_then(Value::as_str) != Some("0");
    }
    v.truthy()
}

/// Whether there is a BigInt anywhere in the value (a non-empty BigInt64Array or BigUint64Array
/// too: JSON.stringify writes an empty one as {}).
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
/// `JSON.stringify(payload || {})` for its hash, which throws for a BigInt anywhere in it; the
/// endpoint then rejects with that, after what the handler did. A falsy payload (0n) is `{}`.
pub fn hashed<T>(payload: &JsValue, answer: T) -> Result<T, IpcError> {
    if truthy(payload) && has_bigint(payload) {
        return Err(type_error("Do not know how to serialize a BigInt"));
    }
    Ok(answer)
}

/// `String(v)` for the values the bridge carries (a Date's text is ppo-common's `js_date`'s, with
/// the zone's IANA name where V8 writes ICU's long name).
pub fn string_of(v: &JsValue) -> String {
    match v {
        JsValue::Undefined => "undefined".into(),
        JsValue::Null => "null".into(),
        JsValue::Bool(b) => b.to_string(),
        JsValue::Number(n) => number_to_string(*n),
        JsValue::String(s) => s.clone(),
        JsValue::Date(ms) => date_text(*ms),
        JsValue::Array(items) => items.iter().map(|item| if item.is_nullish() { String::new() } else { string_of(item) }).collect::<Vec<_>>().join(","),
        JsValue::Object(_) => "[object Object]".into(),
        JsValue::Other(_) => match tag(v) {
            Some("bigint") => tag_field(v, "v").and_then(Value::as_str).unwrap_or("0").to_string(),
            Some("map") => "[object Map]".into(),
            Some("set") => "[object Set]".into(),
            Some("error") => {
                let name = tag_field(v, "name").and_then(Value::as_str).unwrap_or("Error");
                match tag_field(v, "message").and_then(Value::as_str).unwrap_or("") {
                    "" => name.to_string(),
                    message => format!("{name}: {message}"),
                }
            }
            _ => "[object Object]".into(),
        },
    }
}

/// Node's ERR_INVALID_ARG_TYPE "Received ..." part for a value.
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

/// `new Date(ms).toString()`, the zone named by its IANA name.
pub fn date_text(ms: f64) -> String {
    use crate::js_date;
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
    // (V8's "%04d": the sign counts in the width, so year -1 is "-001" and -29719 "-29719".)
    let year = format!("{:04}", f.year);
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

/// For the payload goldens' tests: a Date's text without its zone's name ("GMT+0100 (...)" is
/// "GMT+0100 (zone)"), which V8 writes as ICU's long name.
pub fn without_zone_names(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("GMT") {
        out.push_str(&rest[..at + 3]);
        rest = &rest[at + 3..];
        let b = rest.as_bytes();
        let offset = b.len() > 7 && (b[0] == b'+' || b[0] == b'-') && b[1..5].iter().all(u8::is_ascii_digit) && &rest[5..7] == " (";
        if let (true, Some(close)) = (offset, rest.find(')')) {
            out.push_str(&rest[..5]);
            out.push_str(" (zone)");
            rest = &rest[close + 1..];
        }
    }
    out.push_str(rest);
    out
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
        assert!(hashed(&wire(json!({"$ppo": "map", "v": [[{"$ppo": "bigint", "v": "1"}, 1]]})), ()).is_ok());
    }

    #[test]
    fn destructuring_names_undefined_and_null_apart() {
        assert_eq!(destructure(&wire(json!({"$ppo": "undefined"})), "a").unwrap_err().js_string(), "TypeError: Cannot destructure property 'a' of 'undefined' as it is undefined.");
        assert_eq!(destructure(&wire(Value::Null), "a").unwrap_err().js_string(), "TypeError: Cannot destructure property 'a' of 'object null' as it is null.");
        assert_eq!(destructure(&wire(json!(5)), "a").unwrap(), JsValue::Undefined);
        assert!(!truthy(&wire(json!({"$ppo": "bigint", "v": "0"}))));
    }
}
