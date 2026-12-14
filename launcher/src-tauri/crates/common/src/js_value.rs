//! A JavaScript value as the settings hold them: what `JSON.parse` gives, and what a module or the
//! page can set (`undefined`, a `Date`, `NaN`). Not a file of the TypeScript: what lodash's `set` and
//! `merge` and `JSON.stringify` work on there.
//!
//! Outside this crate a value travels as `serde_json::Value` in the bridge's form (`ppo_ipc::js`,
//! launcher/src/tauri/codec.ts): [`JsValue::from_wire`] and [`JsValue::to_wire`].
//!
//! What the model does not have: properties of an array other than its elements (and so no holes: a
//! hole is `undefined`), half a surrogate pair in a string (U+FFFD), and functions.

use indexmap::IndexMap;
use ppo_ipc::js::TAG;
use serde_json::{Map, Number, Value};

#[derive(Debug, Clone, PartialEq)]
pub enum JsValue {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    /// A `Date`: its time in milliseconds (NaN: an invalid date).
    Date(f64),
    Array(Vec<JsValue>),
    Object(JsObject),
    /// Another object the bridge carries (bytes, a Map, a Set, an Error, a BigInt), in its tagged form.
    Other(Value),
}

/// The members every plain object has from `Object.prototype` (`key in object` is true for them).
pub const OBJECT_PROTOTYPE_KEYS: [&str; 12] = [
    "constructor",
    "__defineGetter__",
    "__defineSetter__",
    "hasOwnProperty",
    "__lookupGetter__",
    "__lookupSetter__",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "toString",
    "valueOf",
    "__proto__",
    "toLocaleString",
];

/// A key that is an array index (0 to 2^32 - 2 written the usual way): an object lists those first,
/// in ascending order, then its other keys in the order they were added.
pub fn array_index(key: &str) -> Option<u32> {
    let bytes = key.as_bytes();
    if bytes.is_empty() || bytes.len() > 10 || !bytes.iter().all(u8::is_ascii_digit) || (bytes.len() > 1 && bytes[0] == b'0') {
        return None;
    }
    key.parse::<u64>().ok().filter(|n| *n <= 4_294_967_294).map(|n| n as u32)
}

/// A plain object: its own properties in JavaScript's order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct JsObject(IndexMap<String, JsValue>);

impl JsObject {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, key: &str) -> Option<&JsValue> {
        self.0.get(key)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut JsValue> {
        self.0.get_mut(key)
    }

    pub fn has_own(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    /// `key in object`.
    pub fn has(&self, key: &str) -> bool {
        self.has_own(key) || OBJECT_PROTOTYPE_KEYS.contains(&key)
    }

    /// `object[key] = value`: a key that is there keeps its place.
    pub fn set(&mut self, key: &str, value: JsValue) {
        if let Some(slot) = self.0.get_mut(key) {
            *slot = value;
            return;
        }
        match array_index(key) {
            Some(index) => {
                let at = self.0.keys().take_while(|k| array_index(k).is_some_and(|other| other < index)).count();
                self.0.shift_insert(at, key.to_owned(), value);
            }
            None => {
                self.0.insert(key.to_owned(), value);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &JsValue)> {
        self.0.iter()
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.0.keys()
    }
}

impl FromIterator<(String, JsValue)> for JsObject {
    fn from_iter<I: IntoIterator<Item = (String, JsValue)>>(iter: I) -> Self {
        let mut object = JsObject::new();
        for (key, value) in iter {
            object.set(&key, value);
        }
        object
    }
}

fn tagged(kind: &str) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert(TAG.into(), Value::String(kind.into()));
    map
}

fn number_to_wire(n: f64) -> Value {
    let text = if n.is_nan() {
        "NaN"
    } else if n == f64::INFINITY {
        "Infinity"
    } else if n == f64::NEG_INFINITY {
        "-Infinity"
    } else if n == 0.0 && n.is_sign_negative() {
        "-0"
    } else if n.fract() == 0.0 && n.abs() < 9.2e18 {
        // A whole number without ".0", as JSON.stringify writes it.
        return Value::Number(Number::from(n as i64));
    } else {
        return Number::from_f64(n).map_or(Value::Null, Value::Number);
    };
    let mut map = tagged("number");
    map.insert("v".into(), Value::String(text.into()));
    Value::Object(map)
}

impl JsValue {
    /// The value a bridge-form JSON value stands for (codec.ts `decode`).
    pub fn from_wire(value: &Value) -> JsValue {
        match value {
            Value::Null => JsValue::Null,
            Value::Bool(b) => JsValue::Bool(*b),
            Value::Number(n) => JsValue::Number(n.as_f64().unwrap_or(f64::NAN)),
            Value::String(s) => JsValue::String(s.clone()),
            Value::Array(items) => JsValue::Array(items.iter().map(JsValue::from_wire).collect()),
            Value::Object(map) => match map.get(TAG).and_then(Value::as_str) {
                Some("undefined") => JsValue::Undefined,
                Some("number") => JsValue::Number(match map.get("v").and_then(Value::as_str) {
                    Some("-0") => -0.0,
                    Some(text) => crate::js::string_to_number(text),
                    None => f64::NAN,
                }),
                // (An invalid date's time is NaN, which the bridge's JSON writes as null.)
                Some("date") => JsValue::Date(map.get("v").and_then(Value::as_f64).unwrap_or(f64::NAN)),
                Some("object") => match map.get("v") {
                    Some(Value::Object(inner)) => JsValue::Object(Self::fields(inner)),
                    _ => JsValue::Object(JsObject::new()),
                },
                Some(_) => JsValue::Other(value.clone()),
                None => JsValue::Object(Self::fields(map)),
            },
        }
    }

    fn fields(map: &Map<String, Value>) -> JsObject {
        map.iter().map(|(key, value)| (key.clone(), JsValue::from_wire(value))).collect()
    }

    /// The value in the bridge's form (codec.ts `encode`): what the page is sent.
    pub fn to_wire(&self) -> Value {
        match self {
            JsValue::Undefined => Value::Object(tagged("undefined")),
            JsValue::Null => Value::Null,
            JsValue::Bool(b) => Value::Bool(*b),
            JsValue::Number(n) => number_to_wire(*n),
            JsValue::String(s) => Value::String(s.clone()),
            JsValue::Date(ms) => {
                let mut map = tagged("date");
                map.insert("v".into(), number_to_wire_plain(*ms));
                Value::Object(map)
            }
            JsValue::Array(items) => Value::Array(items.iter().map(JsValue::to_wire).collect()),
            JsValue::Object(object) => {
                let out: Map<String, Value> = object.iter().map(|(key, value)| (key.clone(), value.to_wire())).collect();
                // An object of the launcher's own with the tag's key (none has one) is kept apart from a tag.
                if out.contains_key(TAG) {
                    let mut map = tagged("object");
                    map.insert("v".into(), Value::Object(out));
                    Value::Object(map)
                } else {
                    Value::Object(out)
                }
            }
            JsValue::Other(value) => value.clone(),
        }
    }

    /// The value as the ports of the TypeScript's `unknown` readers take one (`ppo_common`'s
    /// `normalize_*`, `types::AppSettings::read`): `undefined` is absent from an object and `null`
    /// elsewhere; a Date and a number JSON cannot write stay tagged objects.
    pub fn to_plain(&self) -> Value {
        ppo_ipc::js::plain(self.to_wire())
    }

    pub fn is_undefined(&self) -> bool {
        matches!(self, JsValue::Undefined)
    }

    /// `value == null`.
    pub fn is_nullish(&self) -> bool {
        matches!(self, JsValue::Undefined | JsValue::Null)
    }

    /// lodash's `isObject`: an array, an object, a Date.
    pub fn is_object(&self) -> bool {
        matches!(self, JsValue::Array(_) | JsValue::Object(_) | JsValue::Date(_) | JsValue::Other(_))
    }

    /// `Boolean(value)`.
    pub fn truthy(&self) -> bool {
        match self {
            JsValue::Undefined | JsValue::Null => false,
            JsValue::Bool(b) => *b,
            JsValue::Number(n) => *n != 0.0 && !n.is_nan(),
            JsValue::String(s) => !s.is_empty(),
            JsValue::Date(_) | JsValue::Array(_) | JsValue::Object(_) | JsValue::Other(_) => true,
        }
    }

    /// `a === b` of two values that are not the same object: an object equals only itself, and no
    /// value here is held twice.
    pub fn strict_equals(&self, other: &JsValue) -> bool {
        match (self, other) {
            (JsValue::Undefined, JsValue::Undefined) | (JsValue::Null, JsValue::Null) => true,
            (JsValue::Bool(a), JsValue::Bool(b)) => a == b,
            (JsValue::Number(a), JsValue::Number(b)) => a == b,
            (JsValue::String(a), JsValue::String(b)) => a == b,
            _ => false,
        }
    }

    /// lodash's `eq` (SameValueZero): `===`, and NaN equals NaN.
    pub fn same_value_zero(&self, other: &JsValue) -> bool {
        match (self, other) {
            (JsValue::Number(a), JsValue::Number(b)) => a == b || (a.is_nan() && b.is_nan()),
            _ => self.strict_equals(other),
        }
    }

    pub fn as_object(&self) -> Option<&JsObject> {
        match self {
            JsValue::Object(object) => Some(object),
            _ => None,
        }
    }

    /// `value[key]` of an object's or an array's own property.
    pub fn get(&self, key: &str) -> Option<&JsValue> {
        match self {
            JsValue::Object(object) => object.get(key),
            JsValue::Array(items) => array_index(key).and_then(|i| items.get(i as usize)),
            _ => None,
        }
    }
}

/// A Date's time on the wire: a plain JSON number, `null` for NaN (as `JSON.stringify` writes it).
fn number_to_wire_plain(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 9.2e18 {
        Value::Number(Number::from(n as i64))
    } else {
        Number::from_f64(n).map_or(Value::Null, Value::Number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_object_lists_index_keys_first() {
        let mut object = JsObject::new();
        for key in ["b", "10", "a", "2", "01", "4294967295", "4294967294", "-1", "0"] {
            object.set(key, JsValue::Null);
        }
        object.set("a", JsValue::Bool(true));
        assert_eq!(object.keys().collect::<Vec<_>>(), ["0", "2", "10", "4294967294", "b", "a", "01", "4294967295", "-1"]);
        assert_eq!(object.get("a"), Some(&JsValue::Bool(true)));
        assert!(object.has("toString") && !object.has_own("toString") && !object.has("x"));
    }

    #[test]
    fn the_bridge_form_goes_both_ways() {
        let wire = json!({
            "a": 1,
            "b": 1.5,
            "u": { "$ppo": "undefined" },
            "nan": { "$ppo": "number", "v": "NaN" },
            "zero": { "$ppo": "number", "v": "-0" },
            "when": { "$ppo": "date", "v": 1734048000000i64 },
            "own": { "$ppo": "object", "v": { "$ppo": "x", "y": [null, { "$ppo": "undefined" }] } },
            "bytes": { "$ppo": "bytes", "t": "Uint8Array", "v": "AAE=" },
        });
        let value = JsValue::from_wire(&wire);
        let object = value.as_object().unwrap();
        assert_eq!(object.get("u"), Some(&JsValue::Undefined));
        assert!(matches!(object.get("nan"), Some(JsValue::Number(n)) if n.is_nan()));
        assert!(matches!(object.get("zero"), Some(JsValue::Number(n)) if *n == 0.0 && n.is_sign_negative()));
        assert_eq!(object.get("when"), Some(&JsValue::Date(1734048000000.0)));
        assert_eq!(object.get("own").unwrap().get("$ppo"), Some(&JsValue::String("x".into())));
        crate::assert_json_eq!(value.to_wire(), wire);
        assert_eq!(serde_json::to_string(&JsValue::Number(150.0).to_wire()).unwrap(), "150");
        crate::assert_json_eq!(
            value.to_plain(),
            json!({
                "a": 1,
                "b": 1.5,
                "nan": { "$ppo": "number", "v": "NaN" },
                "zero": { "$ppo": "number", "v": "-0" },
                "when": { "$ppo": "date", "v": 1734048000000i64 },
                "own": { "$ppo": "x", "y": [null, null] },
                "bytes": { "$ppo": "bytes", "t": "Uint8Array", "v": "AAE=" },
            })
        );
    }

    #[test]
    fn equality_is_javascripts() {
        let nan = JsValue::Number(f64::NAN);
        assert!(!nan.strict_equals(&nan) && nan.same_value_zero(&nan));
        assert!(JsValue::Number(0.0).strict_equals(&JsValue::Number(-0.0)));
        assert!(!JsValue::Null.strict_equals(&JsValue::Undefined));
        assert!(!JsValue::Array(vec![]).strict_equals(&JsValue::Array(vec![])));
        assert!(JsValue::String("0".into()).truthy() && !JsValue::String(String::new()).truthy() && JsValue::Array(vec![]).truthy());
    }
}
