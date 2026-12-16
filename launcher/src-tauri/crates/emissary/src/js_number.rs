//! A JavaScript number in JSON as `JSON.stringify` writes it: ppo-common's `js_number`, given on
//! under this crate's names. For the numbers of the files the module writes (current.json,
//! game.json) and of its answers.

use serde::{Deserializer, Serializer};

pub fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    ppo_common::js_number::serialize(value, serializer)
}

pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    ppo_common::js_number::deserialize(deserializer)
}

/// The same for an `Option<f64>` (`None` is null).
pub mod option {
    pub use ppo_common::js_number::option::{deserialize, serialize};
}

/// `value` as a `serde_json::Value` written the JavaScript way.
pub use ppo_common::js_number::value;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_whole_numbers_without_a_fraction() {
        assert_eq!(value(3.0).to_string(), "3");
        assert_eq!(value(-0.0).to_string(), "0");
        assert_eq!(value(1734151234567.25).to_string(), "1734151234567.25");
        ppo_common::assert_json_eq!(value(f64::NAN), serde_json::Value::Null);
    }

    /// Node's JSON.stringify of each number; this crate's own copy wrote 9007199254740994.0 and 5e-6.
    #[test]
    fn a_field_has_javascripts_text() {
        #[derive(serde::Serialize)]
        struct Sized {
            #[serde(with = "crate::js_number")]
            size: f64,
        }
        for (x, node) in [(9007199254740994.0, "9007199254740994"), (0.000005, "0.000005"), (-0.0, "0"), (f64::NAN, "null"), (3.0, "3")] {
            assert_eq!(serde_json::to_string(&Sized { size: x }).unwrap(), format!("{{\"size\":{node}}}"), "{x:e}");
        }
    }
}
