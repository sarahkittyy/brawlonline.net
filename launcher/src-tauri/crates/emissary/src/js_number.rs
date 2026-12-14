//! A JavaScript number in JSON as `JSON.stringify` writes it: a whole number without a fraction
//! (`3`, not serde's `3.0`), anything else as the double it is. For the numbers of the files the
//! module writes (current.json, game.json) and of its answers.

use serde::{Deserialize, Deserializer, Serializer};

/// Whole numbers up to 2^53 are written as integers (JavaScript writes every whole number below
/// 1e21 that way; past 2^53 serde writes the double's shortest form, which no real value reaches).
const SAFE: f64 = 9_007_199_254_740_992.0;

pub fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    if value.is_finite() && value.fract() == 0.0 && value.abs() <= SAFE {
        if *value == 0.0 {
            // -0 is written "0" by JSON.stringify.
            return serializer.serialize_i64(0);
        }
        serializer.serialize_i64(*value as i64)
    } else if value.is_finite() {
        serializer.serialize_f64(*value)
    } else {
        // JSON.stringify writes null for NaN and the infinities.
        serializer.serialize_none()
    }
}

pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    f64::deserialize(deserializer)
}

/// The same for an `Option<f64>` (`None` is null).
pub mod option {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error> {
        match value {
            Some(v) => super::serialize(v, serializer),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
        Option::<f64>::deserialize(deserializer)
    }
}

/// `value` as a `serde_json::Value` written the JavaScript way.
pub fn value(value: f64) -> serde_json::Value {
    if value.is_finite() && value.fract() == 0.0 && value.abs() <= SAFE {
        serde_json::Value::from(value as i64)
    } else {
        serde_json::Number::from_f64(value).map_or(serde_json::Value::Null, serde_json::Value::Number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_whole_numbers_without_a_fraction() {
        assert_eq!(value(3.0).to_string(), "3");
        assert_eq!(value(-0.0).to_string(), "0");
        assert_eq!(value(1734151234567.25).to_string(), "1734151234567.25");
        assert_eq!(value(f64::NAN), serde_json::Value::Null);
    }
}
