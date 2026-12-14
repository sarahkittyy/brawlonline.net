//! A JavaScript number in JSON text, as `JSON.stringify` writes it. Not a file of the TypeScript.
//! (From ppo-dolphin-base's `JsNumber`, moved here so that the crates share one.)
//!
//! serde_json writes an `f64` its own way: `1.0` for 1 (a server that reads an integer refuses
//! that), `-0.0` for -0, `5e-6` for 0.000005, `1.2345678901234568e20` for 123456789012345680000.
//! JavaScript writes `1`, `0`, `0.000005` and `123456789012345680000`, and `null` for NaN and the
//! infinities. A number that reaches a file, a request, a log line or a command line is written
//! through one of these:
//!
//! * [`JsNumber`] (or `#[serde(with = "ppo_common::js_number")]` on an `f64` field, `js_number::option`
//!   on an `Option<f64>`) where serde_json's serializer writes the text;
//! * [`crate::js_json::stringify_value`] where a `serde_json::Value` is written: every number of
//!   the value as JavaScript writes its double, whatever kind serde_json holds it as;
//! * [`crate::js::number_to_string`] in text (`String(n)`, a template string). Rust's `{}` of an
//!   `f64` differs for 1e21, 1e-7, -0, the infinities and some halfway digits; `{:?}` writes `1.0`.

use crate::js::number_to_string;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

/// 2^53: whole numbers up to it are written as integers by serde_json and JavaScript alike.
const SAFE: f64 = 9_007_199_254_740_992.0;

/// A JavaScript number in JSON, written as `JSON.stringify` writes it: a whole number without a
/// fraction (`5`, where serde_json writes an `f64` as `5.0`), every other one with JavaScript's
/// digits. NaN and the infinities are `null`, -0 is `0`.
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
        } else if x.trunc() == x && x.abs() <= SAFE {
            // (-0 too: `x as i64` is 0.)
            serializer.serialize_i64(x as i64)
        } else {
            // serde_json writes a few doubles another way than JavaScript does (0.000005 as `5e-6`,
            // 1e21 as `1e21`): those are written with JavaScript's text. (Only serde_json's own
            // serializers know such a raw number; `to_value` reads it back as the double.)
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

/// `#[serde(with = "ppo_common::js_number")]` on an `f64` field: [`JsNumber`]'s text.
pub fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    JsNumber(*value).serialize(serializer)
}

pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    f64::deserialize(deserializer)
}

/// The same for an `Option<f64>` (`None` is null).
pub mod option {
    use super::JsNumber;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(value: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error> {
        value.map(JsNumber).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
        Option::<f64>::deserialize(deserializer)
    }
}

/// What `JSON.parse(JSON.stringify(x))` gives, as a `serde_json::Value`: null for NaN and the
/// infinities, an integer for a whole number (-0 is 0), the double otherwise. Write the value with
/// [`crate::js_json::stringify_value`] to have JavaScript's text for every double; serde_json's
/// writer gives it for whole numbers and for most others (not 0.000005 or 1e20 + 0.5).
pub fn value(x: f64) -> Value {
    if !x.is_finite() {
        Value::Null
    } else if x.trunc() == x && x.abs() < 9.2e18 {
        Value::from(x as i64)
    } else {
        serde_json::Number::from_f64(x).map_or(Value::Null, Value::Number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (The texts are Node's: `node -e "console.log(JSON.stringify([...]))"`.)
    const CASES: [(f64, &str); 14] = [
        (1.0, "1"),
        (-0.0, "0"),
        (0.0, "0"),
        (17.0, "17"),
        (-3.0, "-3"),
        (0.25, "0.25"),
        (0.000005, "0.000005"),
        (1e-7, "1e-7"),
        (9007199254740994.0, "9007199254740994"),
        (123456789012345680000.0, "123456789012345680000"),
        (1e21, "1e+21"),
        (188.787384033203125, "188.78738403320312"),
        (f64::NAN, "null"),
        (f64::INFINITY, "null"),
    ];

    #[test]
    fn numbers_are_written_as_json_stringify_writes_them() {
        for (x, node) in CASES {
            assert_eq!(serde_json::to_string(&JsNumber(x)).unwrap(), node, "{x:e}");
            assert_eq!(serde_json::to_string(&Some(JsNumber(x))).unwrap(), node, "{x:e}");
            assert_eq!(crate::js_json::stringify_value(&value(x)), node, "{x:e}");
        }
        // What serde_json writes of the same doubles: the slips this module is for.
        assert_eq!(serde_json::to_string(&1.0_f64).unwrap(), "1.0");
        assert_eq!(serde_json::to_string(&-0.0_f64).unwrap(), "-0.0");
        assert_eq!(serde_json::to_string(&0.000005_f64).unwrap(), "5e-6");
        assert_eq!(serde_json::to_string(&9007199254740994.0_f64).unwrap(), "9007199254740994.0");
    }

    #[test]
    fn a_field_with_the_module_is_written_alike() {
        #[derive(Serialize, Deserialize)]
        struct Fields {
            #[serde(with = "crate::js_number")]
            size: f64,
            #[serde(with = "crate::js_number::option")]
            at: Option<f64>,
        }
        let text = serde_json::to_string_pretty(&Fields { size: 2.0, at: Some(0.000005) }).unwrap();
        assert_eq!(text, "{\n  \"size\": 2,\n  \"at\": 0.000005\n}");
        let back: Fields = serde_json::from_str(r#"{"size":2.5,"at":null}"#).unwrap();
        assert_eq!((back.size, back.at), (2.5, None));
    }
}
