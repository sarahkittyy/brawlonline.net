//! JavaScript's own behaviour where the TypeScript's results depend on it (PORTING.md, "Rules of the
//! port"): `String(number)`, `Number(string)`, `trim()`, `Date.parse`, `toISOString()`, `Math.round`.
//!
//! The number, text and date behaviour is ppo-common's (`ppo_common::js`, `js_date`), given on from
//! here for the crates that use this module; `JsNumber` and the JSON writers are this crate's.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// ECMAScript's WhiteSpace and LineTerminator: what `trim()` removes (ppo-common's).
pub fn is_js_whitespace(c: char) -> bool {
    ppo_common::js::is_white_space(c)
}

/// `String.prototype.trim` (ppo-common's).
pub fn js_trim(text: &str) -> &str {
    ppo_common::js::trim(text)
}

/// `String(x)` of a number (ppo-common's).
pub use ppo_common::js::{is_integer, math_round, number_to_string, string_to_number};

/// `Date.now()`.
pub fn date_now() -> i64 {
    ppo_common::js::date_now() as i64
}

/// `new Date(ms).toISOString()` (ppo-common's `js_date`); "Invalid Date" where it throws.
pub fn to_iso_string(ms: i64) -> String {
    ppo_common::js_date::to_iso_string(ms as f64).unwrap_or_else(|| "Invalid Date".into())
}

/// `Date.parse(text)`: V8's parser (ppo-common's `js_date`: the ES5 date-time format and V8's
/// legacy forms), local time in the system's zone.
pub fn date_parse(text: &str) -> f64 {
    ppo_common::js_date::date_parse(text, &ppo_common::js_date::local_zone())
}

/// A JavaScript number in JSON, written as `JSON.stringify` writes it: a whole number without a
/// fraction (`5`, where serde_json writes an `f64` as `5.0`), every other one with JavaScript's
/// digits. NaN and the infinities are `null`.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct JsNumber(pub f64);

impl JsNumber {
    pub fn get(self) -> f64 {
        self.0
    }
}

impl From<f64> for JsNumber {
    fn from(x: f64) -> Self {
        Self(x)
    }
}

impl From<i32> for JsNumber {
    fn from(x: i32) -> Self {
        Self(x as f64)
    }
}

impl From<i64> for JsNumber {
    fn from(x: i64) -> Self {
        Self(x as f64)
    }
}

impl From<u32> for JsNumber {
    fn from(x: u32) -> Self {
        Self(x as f64)
    }
}

impl Serialize for JsNumber {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let x = self.0;
        if !x.is_finite() {
            serializer.serialize_unit()
        } else if x.trunc() == x && x.abs() <= 9.007_199_254_740_992e15 {
            serializer.serialize_i64(x as i64)
        } else {
            // serde_json writes a few doubles another way than JavaScript does (0.000005 as `5e-6`,
            // 1e21 as `1e21`): those are written with JavaScript's text. (Only serde_json's own
            // serializers know such a raw number; they are all the launcher's JSON goes through.)
            let js = number_to_string(x);
            match serde_json::to_string(&x) {
                Ok(rust) if rust == js => serializer.serialize_f64(x),
                _ => match serde_json::value::RawValue::from_string(js) {
                    Ok(raw) => raw.serialize(serializer),
                    Err(_) => serializer.serialize_f64(x),
                },
            }
        }
    }
}

impl<'de> Deserialize<'de> for JsNumber {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        f64::deserialize(deserializer).map(JsNumber)
    }
}

/// `JSON.stringify(value)`: serde_json's compact form is the same text for the values this crate
/// writes (strings escaped alike, keys in the order written).
pub fn json_stringify<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).expect("a value that serializes")
}

/// `JSON.stringify(value, null, indent)` with `indent` spaces.
pub fn json_stringify_pretty<T: Serialize>(value: &T, indent: usize) -> String {
    let spaces = " ".repeat(indent);
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(spaces.as_bytes());
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    value.serialize(&mut serializer).expect("a value that serializes");
    String::from_utf8(out).expect("JSON is UTF-8")
}

/// How JavaScript's default `sort()` orders two strings: by UTF-16 code units.
pub fn cmp_utf16(a: &str, b: &str) -> std::cmp::Ordering {
    ppo_common::js::compare(a, b)
}

/// `JSON.stringify(value, null, indent)` of parsed JSON (`JSON.parse`'s value written again): the
/// keys in their order, the numbers as JavaScript writes its doubles (`1`, not `1.0`).
pub fn json_stringify_value_pretty(value: &serde_json::Value, indent: usize) -> String {
    let mut out = String::new();
    write_value(value, indent, 0, &mut out);
    out
}

/// `JSON.stringify(value)` of parsed JSON.
pub fn json_stringify_value(value: &serde_json::Value) -> String {
    let mut out = String::new();
    write_value(value, 0, 0, &mut out);
    out
}

fn write_value(value: &serde_json::Value, indent: usize, depth: usize, out: &mut String) {
    use serde_json::Value;
    let newline = |out: &mut String, depth: usize| {
        if indent > 0 {
            out.push('\n');
            out.push_str(&" ".repeat(indent * depth));
        }
    };
    match value {
        Value::Number(n) => {
            let x = n.as_f64().unwrap_or(f64::NAN);
            out.push_str(&if x.is_finite() { number_to_string(x) } else { "null".to_string() });
        }
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(out, depth + 1);
                write_value(item, indent, depth + 1, out);
            }
            newline(out, depth);
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (i, (key, item)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(out, depth + 1);
                out.push_str(&serde_json::to_string(key).expect("a string"));
                out.push(':');
                if indent > 0 {
                    out.push(' ');
                }
                write_value(item, indent, depth + 1, out);
            }
            newline(out, depth);
            out.push('}');
        }
        other => out.push_str(&serde_json::to_string(other).expect("a JSON value")),
    }
}

/// `x.toString(16)` (ppo-common's).
pub use ppo_common::js::number_to_string_hex;
