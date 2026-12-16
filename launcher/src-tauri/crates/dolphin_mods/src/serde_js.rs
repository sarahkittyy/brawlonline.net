//! A field that is absent, `null` or a value (`x?: T | null`): `Option<Option<T>>`, `None` absent,
//! `Some(None)` null. Use with
//! `#[serde(default, skip_serializing_if = "Option::is_none", with = "crate::serde_js::nullable")]`.
//! A JavaScript number field (`f64`) is written as `JSON.stringify` writes it with `number` /
//! `opt_number`.

pub mod nullable {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<T: Serialize, S: Serializer>(value: &Option<Option<T>>, serializer: S) -> Result<S::Ok, S::Error> {
        match value {
            None | Some(None) => serializer.serialize_none(),
            Some(Some(v)) => v.serialize(serializer),
        }
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(deserializer).map(Some)
    }
}

/// A JavaScript number (`f64`) written as `JSON.stringify` writes it: a whole number without a
/// fraction (`1`, where serde_json writes `1.0`), every other one with JavaScript's digits
/// (`ppo_dolphin_base::js::JsNumber`). Use with `#[serde(with = "crate::serde_js::number")]`.
pub mod number {
    use ppo_dolphin_base::js::JsNumber;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
        JsNumber(*value).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        f64::deserialize(deserializer)
    }
}

/// `number` for an `Option<f64>` (`None` is `null`, or absent with `skip_serializing_if`). Use with
/// `#[serde(default, with = "crate::serde_js::opt_number")]`.
pub mod opt_number {
    use ppo_dolphin_base::js::JsNumber;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(value: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error> {
        value.map(JsNumber).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
        Option::<f64>::deserialize(deserializer)
    }
}

#[cfg(test)]
mod tests {
    use crate::types::{ModSaveInfo, ModSdCardCheck, ModsHashProgress};

    #[test]
    fn numbers_are_written_as_javascript_writes_them() {
        fn text<T: serde::Serialize>(v: &T) -> String {
            serde_json::to_string(v).unwrap()
        }
        assert_eq!(text(&ModsHashProgress { id: "a".into(), fraction: Some(1.0) }), r#"{"id":"a","fraction":1}"#);
        assert_eq!(text(&ModsHashProgress { id: "a".into(), fraction: Some(0.25) }), r#"{"id":"a","fraction":0.25}"#);
        assert_eq!(text(&ModsHashProgress { id: "a".into(), fraction: None }), r#"{"id":"a","fraction":null}"#);
        let save = ModSaveInfo { folder: "f".into(), files: 1.0, bytes: -0.0, modified: None, own_dolphin: None };
        assert_eq!(text(&save), r#"{"folder":"f","files":1,"bytes":0,"modified":null}"#);
        let check = ModSdCardCheck::Differs { bytes: 9.0, files: 2.0, names: vec![], files_known: true };
        assert_eq!(text(&check), r#"{"kind":"differs","bytes":9,"files":2,"names":[],"filesKnown":true}"#);
        let back: ModSaveInfo = serde_json::from_str(r#"{"folder":"f","files":1,"bytes":2.5,"modified":null}"#).unwrap();
        assert_eq!((back.files, back.bytes), (1.0, 2.5));
    }
}
