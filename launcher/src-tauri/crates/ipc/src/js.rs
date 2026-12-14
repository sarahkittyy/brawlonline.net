//! JavaScript values that JSON has no word for, as the page's bridge writes them
//! (launcher/src/tauri/codec.ts): `undefined`, Date, typed arrays, NaN and friends travel as
//! `{ "$ppo": "<kind>", ... }`.
//!
//! * A handler's **payload** goes through [`plain`] first, so a field the page set to `undefined` is
//!   simply absent (as `serde` wants for an `Option`). Dates and bytes stay tagged: take them with
//!   [`JsDate`] and [`JsBytes`]. A handler registered with `Registry::handle_wire` is given the
//!   value as the bridge sent it instead, where `undefined` and `null` are two things.
//! * In an **answer**, an `Option` is by default `null` (`T | null` in TypeScript). Where the
//!   TypeScript handler leaves a field out, use `#[serde(skip_serializing_if = "Option::is_none")]`;
//!   where it writes the field with the value `undefined` (`{ error: undefined }`, or a variable that
//!   may be undefined), use `#[serde(serialize_with = "ppo_ipc::js::undefined_if_none")]`: the page
//!   can tell the two apart (`"error" in answer`, `Object.keys`, `{ ...defaults, ...answer }`).

use serde::de::Error as _;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

pub const TAG: &str = "$ppo";

fn tag_of(value: &Value) -> Option<&str> {
    value.as_object()?.get(TAG)?.as_str()
}

/// `undefined`, as the bridge writes it.
pub fn undefined() -> Value {
    let mut map = Map::new();
    map.insert(TAG.into(), Value::String("undefined".into()));
    Value::Object(map)
}

pub fn is_undefined(value: &Value) -> bool {
    tag_of(value) == Some("undefined")
}

/// A payload as a handler's `Deserialize` type takes it: fields that are `undefined` are left out,
/// an `undefined` in an array is `null`, and an object the bridge wrapped because it had a `$ppo`
/// key of its own is unwrapped. A payload that is `undefined` itself is `null`.
pub fn plain(value: Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(
            items.into_iter().map(|item| if is_undefined(&item) { Value::Null } else { plain(item) }).collect(),
        ),
        Value::Object(map) => {
            match map.get(TAG).and_then(Value::as_str) {
                Some("undefined") => return Value::Null,
                Some("object") => {
                    let inner = map.into_iter().find(|(key, _)| key == "v").map(|(_, v)| v).unwrap_or(Value::Null);
                    return match inner {
                        Value::Object(inner) => Value::Object(plain_fields(inner)),
                        other => other,
                    };
                }
                // A date, bytes, a number JSON cannot write: kept for the typed readers below.
                Some(_) => return Value::Object(map),
                None => {}
            }
            Value::Object(plain_fields(map))
        }
        other => other,
    }
}

fn plain_fields(map: Map<String, Value>) -> Map<String, Value> {
    map.into_iter().filter(|(_, v)| !is_undefined(v)).map(|(k, v)| (k, plain(v))).collect()
}

/// For an answer's field that the TypeScript handler writes even when it has no value:
/// `Some(x)` is `x`, `None` is `undefined` (the key is there).
pub fn undefined_if_none<T: Serialize, S: Serializer>(value: &Option<T>, serializer: S) -> Result<S::Ok, S::Error> {
    match value {
        Some(inner) => inner.serialize(serializer),
        None => {
            let mut map = serializer.serialize_map(Some(1))?;
            map.serialize_entry(TAG, "undefined")?;
            map.end()
        }
    }
}

/// A JavaScript number that may be `NaN`, an infinity or `-0`, which JSON cannot write and the
/// bridge sends tagged: `#[serde(with = "ppo_ipc::js::number")] value: f64`. A plain `f64` field
/// refuses such a payload (and writes `null` for NaN in an answer).
pub mod number {
    use super::*;

    fn tagged(text: &str) -> Option<f64> {
        match text {
            "NaN" => Some(f64::NAN),
            "Infinity" => Some(f64::INFINITY),
            "-Infinity" => Some(f64::NEG_INFINITY),
            "-0" => Some(-0.0),
            _ => None,
        }
    }

    pub fn from_value(value: &Value) -> Option<f64> {
        if let Some(number) = value.as_f64() {
            return Some(number);
        }
        if tag_of(value) == Some("number") {
            return value.get("v").and_then(Value::as_str).and_then(tagged);
        }
        None
    }

    pub fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
        let text = if value.is_nan() {
            "NaN"
        } else if *value == f64::INFINITY {
            "Infinity"
        } else if *value == f64::NEG_INFINITY {
            "-Infinity"
        } else if *value == 0.0 && value.is_sign_negative() {
            "-0"
        } else {
            // A whole number is written without ".0", as JSON.stringify writes it.
            return if value.fract() == 0.0 && value.abs() < 9.007_199_254_740_992e15 {
                serializer.serialize_i64(*value as i64)
            } else {
                serializer.serialize_f64(*value)
            };
        };
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry(TAG, "number")?;
        map.serialize_entry("v", text)?;
        map.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        let value = Value::deserialize(deserializer)?;
        from_value(&value).ok_or_else(|| D::Error::custom("not a number"))
    }
}

/// A JavaScript `Date`: milliseconds since 1970, NaN for an invalid date (JSON carries that as null).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JsDate(pub f64);

impl JsDate {
    pub fn from_millis(millis: i64) -> Self {
        Self(millis as f64)
    }

    pub fn millis(&self) -> i64 {
        self.0 as i64
    }
}

impl Serialize for JsDate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry(TAG, "date")?;
        map.serialize_entry("v", &self.0)?;
        map.end()
    }
}

impl<'de> Deserialize<'de> for JsDate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        if tag_of(&value) != Some("date") {
            return Err(D::Error::custom("not a Date"));
        }
        match value.get("v") {
            Some(Value::Null) => Ok(JsDate(f64::NAN)),
            other => other.and_then(Value::as_f64).map(JsDate).ok_or_else(|| D::Error::custom("a Date without its time")),
        }
    }
}

/// A `Uint8Array` (or a Node `Buffer`, which a page receives as one).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct JsBytes(pub Vec<u8>);

impl Serialize for JsBytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(3))?;
        map.serialize_entry(TAG, "bytes")?;
        map.serialize_entry("t", "Uint8Array")?;
        map.serialize_entry("v", &base64_encode(&self.0))?;
        map.end()
    }
}

impl<'de> Deserialize<'de> for JsBytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        if tag_of(&value) != Some("bytes") {
            return Err(D::Error::custom("not binary data"));
        }
        let text = value.get("v").and_then(Value::as_str).ok_or_else(|| D::Error::custom("binary data without its bytes"))?;
        base64_decode(text).map(JsBytes).ok_or_else(|| D::Error::custom("binary data that is not base64"))
    }
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(BASE64[(n >> 18) as usize & 63] as char);
        out.push(BASE64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { BASE64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { BASE64[n as usize & 63] as char } else { '=' });
    }
    out
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut bits = 0u32;
    let mut count = 0;
    for &c in text {
        let value = BASE64.iter().position(|&b| b == c)? as u32;
        bits = bits << 6 | value;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_undefined_field_is_absent_for_the_handler() {
        let payload = json!({
            "uid": { "$ppo": "undefined" },
            "list": [1, { "$ppo": "undefined" }],
            "inner": { "keep": null, "drop": { "$ppo": "undefined" } },
            "when": { "$ppo": "date", "v": 5.0 },
            "own": { "$ppo": "object", "v": { "$ppo": "x", "gone": { "$ppo": "undefined" } } },
        });
        assert_eq!(
            plain(payload),
            json!({
                "list": [1, null],
                "inner": { "keep": null },
                "when": { "$ppo": "date", "v": 5.0 },
                "own": { "$ppo": "x" },
            })
        );
        assert_eq!(plain(undefined()), Value::Null);
    }

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct Answer {
        #[serde(serialize_with = "undefined_if_none", default)]
        error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        extra: Option<u32>,
        or_null: Option<u32>,
        at: JsDate,
        data: JsBytes,
    }

    #[test]
    fn an_answer_says_undefined_null_and_absent_apart() {
        let answer = Answer { error: None, extra: None, or_null: None, at: JsDate(1734048000000.0), data: JsBytes(vec![0, 1, 254, 255]) };
        let value = serde_json::to_value(&answer).unwrap();
        assert_eq!(
            value,
            json!({
                "error": { "$ppo": "undefined" },
                "or_null": null,
                "at": { "$ppo": "date", "v": 1734048000000.0 },
                "data": { "$ppo": "bytes", "t": "Uint8Array", "v": "AAH+/w==" },
            })
        );
        let back: Answer = serde_json::from_value(plain(value)).unwrap();
        assert_eq!(back, answer);
    }

    #[derive(Serialize, Deserialize)]
    struct Timed {
        #[serde(with = "number")]
        at: f64,
    }

    #[test]
    fn a_number_json_cannot_write_travels_tagged() {
        let nan: Timed = serde_json::from_value(json!({ "at": { "$ppo": "number", "v": "NaN" } })).unwrap();
        assert!(nan.at.is_nan());
        assert_eq!(serde_json::to_value(&nan).unwrap(), json!({ "at": { "$ppo": "number", "v": "NaN" } }));
        let whole: Timed = serde_json::from_value(json!({ "at": 5 })).unwrap();
        assert_eq!(serde_json::to_string(&whole).unwrap(), r#"{"at":5}"#);
        assert_eq!(serde_json::to_string(&Timed { at: 1.5 }).unwrap(), r#"{"at":1.5}"#);
        assert_eq!(
            serde_json::to_value(Timed { at: f64::NEG_INFINITY }).unwrap(),
            json!({ "at": { "$ppo": "number", "v": "-Infinity" } })
        );
    }

    #[test]
    fn an_invalid_date_stays_invalid() {
        let date: JsDate = serde_json::from_value(json!({ "$ppo": "date", "v": null })).unwrap();
        assert!(date.0.is_nan());
        assert_eq!(serde_json::to_value(JsDate(f64::NAN)).unwrap(), json!({ "$ppo": "date", "v": null }));
    }

    #[test]
    fn base64_round_trips() {
        for len in 0..40usize {
            let bytes: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(base64_decode(&base64_encode(&bytes)).unwrap(), bytes);
        }
    }
}
