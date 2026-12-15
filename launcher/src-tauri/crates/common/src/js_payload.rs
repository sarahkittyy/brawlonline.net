//! A main endpoint's payload as the Electron launcher's handler had it: a structured clone of what
//! the page sent, any value at all, read as JavaScript reads it. Not a file of the TypeScript: what
//! a handler of setup.ts does with a value of another shape than its ipc.ts names, and what
//! utils/ipc.ts's wrapper does after it, with V8's texts. For handlers registered with
//! `Registry::handle_wire` (the bridge's value, where no payload and null are two things).
//!
//! The bridge carries tagged (`JsValue::Other`), besides a BigInt, Map, Set, Error and bytes: a
//! RegExp ("regexp", its `source` and `flags`), the wrapper objects ("booleanObject",
//! "numberObject", "stringObject", "bigintObject", the primitive as `v`) and the place where an
//! object is met again inside itself ("ref", `v` the index of that object among the lists, objects,
//! Maps and Sets the value is inside of, from the outermost). An object reached twice without a
//! cycle arrives as two copies (a handler could tell only by `===`, which none uses on a payload).
//! Reading a property through a "ref" gives undefined here (in JavaScript, the object it names).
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

/// The primitive inside a wrapper object (`new Boolean(false)`, `new String("s")`, `new Number(1)`,
/// `Object(1n)`), which the bridge sends as "booleanObject", "stringObject", "numberObject" and
/// "bigintObject" with the primitive as `v`.
pub fn wrapped(v: &JsValue) -> Option<JsValue> {
    match tag(v)? {
        "booleanObject" | "numberObject" | "stringObject" | "bigintObject" => Some(JsValue::from_wire(tag_field(v, "v").unwrap_or(&Value::Null))),
        _ => None,
    }
}

/// A RegExp's `source` and `flags` (the bridge's "regexp").
pub fn regexp(v: &JsValue) -> Option<(&str, &str)> {
    if tag(v) != Some("regexp") {
        return None;
    }
    Some((tag_field(v, "source").and_then(Value::as_str).unwrap_or(""), tag_field(v, "flags").and_then(Value::as_str).unwrap_or("")))
}

/// `typeof v`.
pub fn type_of(v: &JsValue) -> &'static str {
    match v {
        JsValue::Undefined => "undefined",
        JsValue::Bool(_) => "boolean",
        JsValue::Number(_) => "number",
        JsValue::String(_) => "string",
        _ if is_bigint(v) => "bigint",
        _ => "object",
    }
}

/// The name of an object's class (`v.constructor.name`, `instanceof`): "Object" for a plain object
/// (a class instance arrives as one), "Array", "Date", "Map", "Set", "RegExp", "Boolean", "Number",
/// "String", "BigInt", an Error's name ("TypeError", or "Error" through contextBridge), a typed
/// array's or "ArrayBuffer" / "DataView". None for a primitive. A cycle's place ("ref") is the
/// object it names, which this value alone does not know: "Object".
pub fn class_of(v: &JsValue) -> Option<String> {
    Some(match v {
        JsValue::Undefined | JsValue::Null | JsValue::Bool(_) | JsValue::Number(_) | JsValue::String(_) => return None,
        JsValue::Date(_) => "Date".into(),
        JsValue::Array(_) => "Array".into(),
        JsValue::Object(_) => "Object".into(),
        JsValue::Other(_) => match tag(v) {
            Some("bigint") => return None,
            Some("map") => "Map".into(),
            Some("set") => "Set".into(),
            Some("regexp") => "RegExp".into(),
            Some("booleanObject") => "Boolean".into(),
            Some("numberObject") => "Number".into(),
            Some("stringObject") => "String".into(),
            Some("bigintObject") => "BigInt".into(),
            Some("error") => tag_field(v, "name").and_then(Value::as_str).unwrap_or("Error").to_string(),
            Some("bytes") => tag_field(v, "t").and_then(Value::as_str).unwrap_or("Uint8Array").to_string(),
            _ => "Object".into(),
        },
    })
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
                || tag(v) == Some("bigintObject")
                || (tag(v) == Some("bytes")
                    && matches!(tag_field(v, "t").and_then(Value::as_str), Some("BigInt64Array" | "BigUint64Array"))
                    && tag_field(v, "v").and_then(Value::as_str).is_some_and(|bytes| !bytes.is_empty()))
        }
        _ => false,
    }
}

/// utils/ipc.ts's wrapper: after the handler answered, the payload is written with
/// `JSON.stringify(payload || {})` for its hash, which throws for a BigInt anywhere in it and for
/// an object that contains itself, whichever it meets first; the endpoint then rejects with that,
/// after what the handler did. A falsy payload (0n) is `{}`.
pub fn hashed<T>(payload: &JsValue, answer: T) -> Result<T, IpcError> {
    match json_failure(payload) {
        Some(err) => Err(err),
        None => Ok(answer),
    }
}

/// What `JSON.stringify(payload || {})` throws, if anything: V8's BigInt TypeError, or its
/// "Converting circular structure to JSON" with the lines that name the circle's path.
pub fn json_failure(payload: &JsValue) -> Option<IpcError> {
    if !truthy(payload) {
        return None;
    }
    let mut stack = Vec::new();
    json_walk(payload, JsonKey::Name(""), &mut stack).err()
}

/// What `JSON.stringify(value)` throws, if anything (the value itself, not `value || {}`: a 0n throws too).
pub fn stringify_failure(value: &JsValue) -> Option<IpcError> {
    let mut stack = Vec::new();
    json_walk(value, JsonKey::Name(""), &mut stack).err()
}

/// The key a value was reached by, as V8 names it in a circle's lines.
#[derive(Clone, Copy)]
enum JsonKey<'a> {
    Name(&'a str),
    Index(usize),
}

impl JsonKey<'_> {
    fn text(self) -> String {
        match self {
            JsonKey::Index(i) => format!("index {i}"),
            JsonKey::Name("") => "<anonymous>".into(),
            JsonKey::Name(name) => format!("property '{name}'"),
        }
    }
}

/// JSON.stringify's walk, in its order: a list's items and an object's own properties are written,
/// a Map, Set, Error, RegExp or ArrayBuffer is `{}`, a typed array its elements, a Date its text, a
/// wrapper its primitive. `stack` holds the lists and objects being written, as V8's does: a cycle's
/// "ref" names its index there, because the bridge counts the same lists and objects on the way.
fn json_walk<'a>(v: &'a JsValue, key: JsonKey<'a>, stack: &mut Vec<(JsonKey<'a>, &'a JsValue)>) -> Result<(), IpcError> {
    let bigint = || type_error("Do not know how to serialize a BigInt");
    match v {
        JsValue::Array(items) => {
            stack.push((key, v));
            for (i, item) in items.iter().enumerate() {
                json_walk(item, JsonKey::Index(i), stack)?;
            }
            stack.pop();
        }
        JsValue::Object(object) => {
            stack.push((key, v));
            for (name, item) in object.iter() {
                json_walk(item, JsonKey::Name(name), stack)?;
            }
            stack.pop();
        }
        JsValue::Other(_) => match tag(v) {
            Some("bigint" | "bigintObject") => return Err(bigint()),
            Some("bytes") if has_bigint(v) => return Err(bigint()),
            Some("ref") => {
                let start = tag_field(v, "v").and_then(Value::as_u64).unwrap_or(0) as usize;
                return Err(circular(stack, start.min(stack.len().saturating_sub(1)), key));
            }
            _ => {}
        },
        _ => {}
    }
    Ok(())
}

/// V8's JsonStringifier::ConstructCircularStructureErrorMessage: the object met again, at most two
/// lines after it, "..." for the ones left out, the last line, and the key that closes the circle.
fn circular(stack: &[(JsonKey, &JsValue)], start: usize, closing: JsonKey) -> IpcError {
    let constructor = |v: &JsValue| if matches!(v, JsValue::Array(_)) { "Array" } else { "Object" };
    let mut text = String::from("Converting circular structure to JSON");
    let Some((_, first)) = stack.get(start) else {
        return type_error(text);
    };
    text.push_str(&format!("\n    --> starting at object with constructor '{}'", constructor(first)));
    let line = |text: &mut String, (key, object): (JsonKey, &JsValue)| {
        text.push_str(&format!("\n    |     {} -> object with constructor '{}'", key.text(), constructor(object)));
    };
    let mut index = start + 1;
    let prefix_end = stack.len().min(index + 2);
    while index < prefix_end {
        line(&mut text, stack[index]);
        index += 1;
    }
    if stack.len() > index + 1 {
        text.push_str("\n    |     ...");
    }
    index = index.max(stack.len() - 1);
    while index < stack.len() {
        line(&mut text, stack[index]);
        index += 1;
    }
    text.push_str(&format!("\n    --- {} closes the circle", closing.text()));
    type_error(text)
}

/// A value of the bridge's moved `by` containers deeper (or shallower, for a negative `by`) in the
/// value it is sent in: its cycles' "ref"s name their place among the containers from the outermost
/// (src/tauri/codec.ts), so each is moved by as much.
pub fn shift_refs(value: &Value, by: i64) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(|item| shift_refs(item, by)).collect()),
        Value::Object(map) if map.get("$ppo").and_then(Value::as_str) == Some("ref") => {
            let at = map.get("v").and_then(Value::as_i64).unwrap_or(0);
            serde_json::json!({ "$ppo": "ref", "v": (at + by).max(0) })
        }
        Value::Object(map) => Value::Object(map.iter().map(|(key, item)| (key.clone(), shift_refs(item, by))).collect()),
        other => other.clone(),
    }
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
            Some("regexp") => {
                let (source, flags) = regexp(v).unwrap_or_default();
                format!("/{source}/{flags}")
            }
            Some("booleanObject" | "numberObject" | "stringObject" | "bigintObject") => wrapped(v).map(|inner| string_of(&inner)).unwrap_or_default(),
            // A cycle's place is reached by String() only through lists inside lists (an object's text
            // does not look inside it), and Array.prototype.join writes a list it is already in as "".
            Some("ref") => String::new(),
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
            Some("regexp") => "Received an instance of RegExp".into(),
            Some("booleanObject") => "Received an instance of Boolean".into(),
            Some("numberObject") => "Received an instance of Number".into(),
            Some("stringObject") => "Received an instance of String".into(),
            Some("bigintObject") => "Received an instance of BigInt".into(),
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
/// "GMT+0100 (zone)"), which V8 writes as ICU's long name; in a query string's form
/// ("GMT-0500+%28...%29") and encodeURIComponent's ("GMT-0500%20(...)") too.
pub fn without_zone_names(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("GMT") {
        out.push_str(&rest[..at + 3]);
        rest = &rest[at + 3..];
        let b = rest.as_bytes();
        let offset = b.len() > 5 && (b[0] == b'+' || b[0] == b'-') && b[1..5].iter().all(u8::is_ascii_digit);
        let form = [(" (", ")"), ("+%28", "%29"), ("%20(", ")")].into_iter().find(|(open, _)| offset && rest[5..].starts_with(open));
        if let Some((open, close)) = form {
            if let Some(end) = rest[5..].find(close) {
                out.push_str(&rest[..5]);
                out.push_str(&format!("{open}zone{close}"));
                rest = &rest[5 + end + close.len()..];
            }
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

    /// The texts are V8's (Node's) for the same values (`JSON.stringify(v, (_, x) => x)`).
    #[test]
    fn a_cycle_fails_the_hash_with_v8s_lines() {
        let fails = |v: Value| hashed(&wire(v), ()).unwrap_err().message;
        let head = "Converting circular structure to JSON\n    --> starting at object with constructor ";
        assert_eq!(fails(json!({"k": 1, "self": {"$ppo": "ref", "v": 0}})), format!("{head}'Object'\n    --- property 'self' closes the circle"));
        assert_eq!(
            fails(json!({"a": {"b": [{"c": {"d": {"$ppo": "ref", "v": 1}}}]}})),
            format!("{head}'Object'\n    |     property 'b' -> object with constructor 'Array'\n    |     index 0 -> object with constructor 'Object'\n    |     property 'c' -> object with constructor 'Object'\n    --- property 'd' closes the circle")
        );
        assert_eq!(
            fails(json!({"a": {"b": {"c": {"d": {"e": {"f": {"g": {"$ppo": "ref", "v": 0}}}}}}}})),
            format!("{head}'Object'\n    |     property 'a' -> object with constructor 'Object'\n    |     property 'b' -> object with constructor 'Object'\n    |     ...\n    |     property 'f' -> object with constructor 'Object'\n    --- property 'g' closes the circle")
        );
        assert_eq!(
            fails(json!([1, {"": {"$ppo": "ref", "v": 0}}])),
            format!("{head}'Array'\n    |     index 1 -> object with constructor 'Object'\n    --- <anonymous> closes the circle")
        );
        assert_eq!(
            fails(json!({"a": {"b": {"c": {"d": {"$ppo": "ref", "v": 0}}}}})),
            format!("{head}'Object'\n    |     property 'a' -> object with constructor 'Object'\n    |     property 'b' -> object with constructor 'Object'\n    |     property 'c' -> object with constructor 'Object'\n    --- property 'd' closes the circle")
        );
        assert_eq!(
            fails(json!({"a": {"b": {"c": {"d": {"z": {"$ppo": "ref", "v": 0}}}}}})),
            format!("{head}'Object'\n    |     property 'a' -> object with constructor 'Object'\n    |     property 'b' -> object with constructor 'Object'\n    |     ...\n    |     property 'd' -> object with constructor 'Object'\n    --- property 'z' closes the circle")
        );
        // Whichever JSON.stringify meets first; a cycle through a Map is not looked into.
        assert_eq!(fails(json!({"b": {"$ppo": "bigint", "v": "1"}, "self": {"$ppo": "ref", "v": 0}})), "Do not know how to serialize a BigInt");
        assert!(fails(json!({"self": {"$ppo": "ref", "v": 0}, "b": {"$ppo": "bigint", "v": "1"}})).starts_with("Converting circular"));
        assert!(hashed(&wire(json!({"m": {"$ppo": "map", "v": [["k", {"$ppo": "ref", "v": 1}]]}})), ()).is_ok());
        assert_eq!(fails(json!({"o": {"$ppo": "bigintObject", "v": {"$ppo": "bigint", "v": "0"}}})), "Do not know how to serialize a BigInt");
    }

    #[test]
    fn wrappers_and_regexps_read_as_javascript_reads_them() {
        let regexp = wire(json!({"$ppo": "regexp", "source": "a\\/b", "flags": "gi"}));
        assert_eq!(string_of(&regexp), "/a\\/b/gi");
        assert_eq!(received(&regexp), "Received an instance of RegExp");
        assert_eq!(type_of(&regexp), "object");
        assert_eq!(class_of(&regexp).as_deref(), Some("RegExp"));
        let falsy = wire(json!({"$ppo": "booleanObject", "v": false}));
        assert!(truthy(&falsy));
        assert_eq!(string_of(&falsy), "false");
        assert_eq!(string_of(&wire(json!({"$ppo": "numberObject", "v": {"$ppo": "number", "v": "-0"}}))), "0");
        assert_eq!(string_of(&wire(json!({"$ppo": "stringObject", "v": "s"}))), "s");
        assert_eq!(received(&wire(json!({"$ppo": "stringObject", "v": "s"}))), "Received an instance of String");
        assert_eq!(string_of(&wire(json!([1, {"$ppo": "ref", "v": 0}]))), "1,");
        assert!(hashed(&wire(json!([falsy.to_wire(), regexp.to_wire()])), ()).is_ok());
    }

    #[test]
    fn destructuring_names_undefined_and_null_apart() {
        assert_eq!(destructure(&wire(json!({"$ppo": "undefined"})), "a").unwrap_err().js_string(), "TypeError: Cannot destructure property 'a' of 'undefined' as it is undefined.");
        assert_eq!(destructure(&wire(Value::Null), "a").unwrap_err().js_string(), "TypeError: Cannot destructure property 'a' of 'object null' as it is null.");
        assert_eq!(destructure(&wire(json!(5)), "a").unwrap(), JsValue::Undefined);
        assert!(!truthy(&wire(json!({"$ppo": "bigint", "v": "0"}))));
    }
}
