//! For the ports' tests: JSON compared as JavaScript sees it, an object's key order included.
//!
//! The workspace builds serde_json with `preserve_order`, so a `Value`'s object keeps its keys in
//! the order they were written; but `Value == Value` (and `assert_eq!` on values) compares objects
//! as maps, without regard to that order. The page sees the order (`Object.keys`, `JSON.stringify`,
//! iteration), and so does whoever reads a file, a request body or a log line: a golden file's
//! order is the original's, and these compare it.

use serde_json::Value;

/// Where `got` first differs from `want` (a path such as `$.games[2].name`, and what differs),
/// comparing every object's keys in order and every number by its kind and its text (serde_json
/// keeps `1` and `1.0` apart; `-0.0` and `0.0` are equal doubles but differ here). `None`: the same.
pub fn json_difference(got: &Value, want: &Value) -> Option<String> {
    difference_at("$", got, want)
}

fn difference_at(path: &str, got: &Value, want: &Value) -> Option<String> {
    match (got, want) {
        (Value::Object(a), Value::Object(b)) => {
            let keys_a: Vec<&String> = a.keys().collect();
            let keys_b: Vec<&String> = b.keys().collect();
            if keys_a != keys_b {
                let what = if a.len() == b.len() && a.keys().all(|key| b.contains_key(key)) { "keys in another order" } else { "other keys" };
                return Some(format!("{path}: {what}: got {keys_a:?}, want {keys_b:?}"));
            }
            a.iter().find_map(|(key, value)| difference_at(&format!("{path}.{key}"), value, &b[key]))
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                return Some(format!("{path}: {} items, want {}", a.len(), b.len()));
            }
            a.iter().zip(b).enumerate().find_map(|(i, (x, y))| difference_at(&format!("{path}[{i}]"), x, y))
        }
        (Value::Number(a), Value::Number(b)) if a == b && a.to_string() == b.to_string() => None,
        (a, b) if !a.is_object() && !a.is_array() && !a.is_number() && a == b => None,
        _ => Some(format!("{path}: got {got}, want {want}")),
    }
}

/// Whether `got` is `want` with every object's keys in the same order (see `json_difference`).
pub fn same_json(got: &Value, want: &Value) -> bool {
    json_difference(got, want).is_none()
}

/// `same_json` for `Option`s of values (a field or a step that may be absent).
pub fn same_json_opt(got: Option<&Value>, want: Option<&Value>) -> bool {
    match (got, want) {
        (Some(a), Some(b)) => same_json(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// Panics, naming `what` and the first difference, unless `got` is `want` key order included.
#[track_caller]
pub fn assert_same_json(got: &Value, want: &Value, what: impl std::fmt::Display) {
    if let Some(difference) = json_difference(got, want) {
        panic!("{what}: {difference}\n  got  {got}\n  want {want}");
    }
}

/// For text the launcher writes (a file, a request body, a log line) whose golden holds the parsed
/// value: the text reads as `want`, key order included, and is what `JSON.stringify(value, null,
/// indent)` writes of it (`indent` 0: no indent), so its numbers are JavaScript's
/// (`js_json::is_stringify_text`, PORTING.md "Numbers in text").
#[track_caller]
pub fn assert_json_text(text: &str, indent: usize, want: &Value, what: impl std::fmt::Display) {
    let got: Value = serde_json::from_str(text).unwrap_or_else(|err| panic!("{what}: not JSON ({err}): {text}"));
    assert_same_json(&got, want, &what);
    assert!(crate::js_json::is_stringify_text(text, indent), "{what}: not JSON.stringify's text (indent {indent}): {text}");
}

/// What `assert_json_eq!` takes: JSON values and what holds them (an `Option`, a list, a pair whose
/// second half is one). A `None` is not `null`: it is compared as `[]`, a `Some(x)` as `[x]`.
pub trait CarriesJson {
    fn compared(&self) -> Value;
}

impl CarriesJson for Value {
    fn compared(&self) -> Value {
        self.clone()
    }
}

impl CarriesJson for serde_json::Map<String, Value> {
    fn compared(&self) -> Value {
        Value::Object(self.clone())
    }
}

/// A JavaScript value in the bridge's form (`JsValue::to_wire`: `undefined`, a Date and NaN as
/// their tags), so that its objects are compared in their order: `JsValue == JsValue` compares an
/// object's properties as a map, as serde_json's `==` does.
impl CarriesJson for crate::js_value::JsValue {
    fn compared(&self) -> Value {
        self.to_wire()
    }
}

impl CarriesJson for crate::js_value::JsObject {
    fn compared(&self) -> Value {
        crate::js_value::JsValue::Object(self.clone()).to_wire()
    }
}

/// `json_difference` for JavaScript values (`JsValue::to_wire`'s form, key order included).
pub fn js_value_difference(got: &crate::js_value::JsValue, want: &crate::js_value::JsValue) -> Option<String> {
    json_difference(&got.to_wire(), &want.to_wire())
}

/// Whether `got` is `want` with every object's properties in the same order.
pub fn same_js_value(got: &crate::js_value::JsValue, want: &crate::js_value::JsValue) -> bool {
    js_value_difference(got, want).is_none()
}

impl<T: CarriesJson + ?Sized> CarriesJson for &T {
    fn compared(&self) -> Value {
        (**self).compared()
    }
}

impl<T: CarriesJson> CarriesJson for Option<T> {
    fn compared(&self) -> Value {
        Value::Array(self.iter().map(CarriesJson::compared).collect())
    }
}

impl<T: CarriesJson> CarriesJson for [T] {
    fn compared(&self) -> Value {
        Value::Array(self.iter().map(CarriesJson::compared).collect())
    }
}

impl<T: CarriesJson, const N: usize> CarriesJson for [T; N] {
    fn compared(&self) -> Value {
        self[..].compared()
    }
}

impl<T: CarriesJson> CarriesJson for Vec<T> {
    fn compared(&self) -> Value {
        self[..].compared()
    }
}

impl<A: serde::Serialize, B: CarriesJson> CarriesJson for (A, B) {
    fn compared(&self) -> Value {
        Value::Array(vec![serde_json::to_value(&self.0).expect("serializable"), self.1.compared()])
    }
}

/// `assert_json_eq!`'s comparison: panics with `what` and the first difference (key order included).
#[track_caller]
pub fn assert_carried_json<A: CarriesJson + ?Sized, B: CarriesJson + ?Sized>(got: &A, want: &B, what: std::fmt::Arguments) {
    assert_same_json(&got.compared(), &want.compared(), what);
}

/// `assert_eq!` for JSON values (and `Option`s and lists of them), an object's key order included
/// at every depth: `ppo_common::assert_json_eq!(got, case["out"], "{case}")`.
#[macro_export]
macro_rules! assert_json_eq {
    ($got:expr, $want:expr $(,)?) => {
        match (&$got, &$want) {
            (got, want) => $crate::testing::assert_carried_json(got, want, format_args!("{} == {}", stringify!($got), stringify!($want))),
        }
    };
    ($got:expr, $want:expr, $($arg:tt)+) => {
        match (&$got, &$want) {
            (got, want) => $crate::testing::assert_carried_json(got, want, format_args!($($arg)+)),
        }
    };
}

/// What the page reads of a value in the bridge's form (an answer, an event's payload, codec.ts
/// `encode`'s output in a golden file): the same value with its numbers written one way (`1.0` and
/// `1` are one number to the page, which parses them), and `undefined`, NaN, -0, a Date and bytes
/// kept as their tags, so that a key that is `undefined` is not the same as a key left out.
pub fn page_value(wire: &Value) -> Value {
    crate::js_value::JsValue::from_wire(wire).to_wire()
}

/// `json_difference` of what the page reads of two bridge-form values (`page_value`): key order,
/// `undefined` keys, array holes (`undefined` items), NaN, -0 and Dates count; how a number is
/// written does not.
pub fn page_difference(got: &Value, want: &Value) -> Option<String> {
    json_difference(&page_value(got), &page_value(want))
}

/// Panics, naming `what` and the first difference, unless the page reads `got` as `want`
/// (`page_difference`).
#[track_caller]
pub fn assert_same_page_value(got: &Value, want: &Value, what: impl std::fmt::Display) {
    if let Some(difference) = page_difference(got, want) {
        panic!("{what}: {difference}\n  got  {got}\n  want {want}");
    }
}

/// `assert_json_eq!` for what the page receives: the port's wire answer or event payload against
/// a golden recorded in the bridge's form (codec.ts `encode`), compared as `page_difference` does.
/// Takes what `assert_json_eq!` takes (values, `Option`s, lists of them).
#[macro_export]
macro_rules! assert_page_eq {
    ($got:expr, $want:expr $(,)?) => {
        match (&$got, &$want) {
            (got, want) => $crate::testing::assert_same_page_value(
                &$crate::testing::CarriesJson::compared(got),
                &$crate::testing::CarriesJson::compared(want),
                format_args!("{} == {}", stringify!($got), stringify!($want)),
            ),
        }
    };
    ($got:expr, $want:expr, $($arg:tt)+) => {
        match (&$got, &$want) {
            (got, want) => $crate::testing::assert_same_page_value(
                &$crate::testing::CarriesJson::compared(got),
                &$crate::testing::CarriesJson::compared(want),
                format_args!($($arg)+),
            ),
        }
    };
}

/// `value` with every object's keys sorted, at every depth: for comparing a part whose key order
/// the original does not fix (a test applies it to both sides, and says why the order is free).
pub fn without_key_order(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            Value::Object(entries.into_iter().map(|(key, item)| (key.clone(), without_key_order(item))).collect())
        }
        Value::Array(items) => Value::Array(items.iter().map(without_key_order).collect()),
        other => other.clone(),
    }
}

pub mod loopback;

/// `process.platform` of the system the tests run on: "win32", "darwin" or "linux".
pub const PLATFORM: &str = if cfg!(windows) {
    "win32"
} else if cfg!(target_os = "macos") {
    "darwin"
} else {
    "linux"
};

/// The golden file to compare with on this system, for a golden whose original answers by
/// platform: on Windows `name` itself (the file made there), elsewhere the file its script made on
/// that system, `process.platform` put before the first `.json` (`install.json` is
/// `install.darwin.json` on macOS, `x.json.gz` is `x.linux.json.gz` on Linux).
pub fn platform_golden(name: &str) -> String {
    if cfg!(windows) {
        return name.to_owned();
    }
    match name.find(".json") {
        Some(at) => format!("{}.{PLATFORM}{}", &name[..at], &name[at..]),
        None => format!("{name}.{PLATFORM}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The reason for this module: serde_json's `==` takes two objects with the same entries in
    /// another order as equal, even with `preserve_order`, whose objects do keep the order.
    #[test]
    fn values_equal_by_serde_json_ignore_key_order() {
        let (a, b) = (json!({ "a": 1, "b": 2 }), json!({ "b": 2, "a": 1 }));
        assert!(a == b);
        assert_ne!(a.to_string(), b.to_string());
        assert!(!same_json(&a, &b));
        assert_eq!(json_difference(&a, &b).unwrap(), "$: keys in another order: got [\"a\", \"b\"], want [\"b\", \"a\"]");
    }

    #[test]
    fn order_is_compared_at_every_depth() {
        let got = json!({ "list": [{ "x": { "p": 1, "q": 2 } }] });
        let want = json!({ "list": [{ "x": { "q": 2, "p": 1 } }] });
        assert!(got == want);
        assert_eq!(json_difference(&got, &want).unwrap(), "$.list[0].x: keys in another order: got [\"p\", \"q\"], want [\"q\", \"p\"]");
        assert!(same_json(&without_key_order(&got), &without_key_order(&want)));
        assert!(same_json(&got, &got.clone()));
    }

    #[test]
    fn numbers_are_compared_by_kind_and_text() {
        assert!(!same_json(&json!(1), &json!(1.0)));
        assert!(json!(-0.0) == json!(0.0));
        assert!(!same_json(&json!(-0.0), &json!(0.0)));
        assert!(same_json(&json!(0.5), &json!(0.5)));
        assert!(!same_json(&json!({ "a": 1 }), &json!({ "a": 1, "b": null })));
        assert!(same_json_opt(None, None));
        assert!(!same_json_opt(Some(&json!(null)), None));
    }

    #[test]
    fn the_macro_compares_values_options_and_lists_in_order() {
        let case = json!({ "out": { "a": 1, "b": [true] } });
        crate::assert_json_eq!(json!({ "a": 1, "b": [true] }), case["out"], "{case}");
        crate::assert_json_eq!(Some(&case["out"]), case.get("out"));
        crate::assert_json_eq!(vec![("x", json!(1))], [("x", json!(1))]);
        assert!(std::panic::catch_unwind(|| crate::assert_json_eq!(json!({ "b": [true], "a": 1 }), case["out"])).is_err());
        assert!(std::panic::catch_unwind(|| crate::assert_json_eq!(Some(json!(null)), None::<Value>)).is_err());
        assert!(std::panic::catch_unwind(|| crate::assert_json_eq!(vec![json!(1)], vec![json!(1.0)], "{}", 1)).is_err());
    }

    /// `JsValue`'s own `==` takes an object's properties as a map (IndexMap's `==`); these see the order.
    #[test]
    fn js_values_are_compared_in_order() {
        use crate::js_value::JsValue;
        let a = JsValue::from_wire(&json!({ "a": 1, "b": { "c": [true], "d": null } }));
        let b = JsValue::from_wire(&json!({ "a": 1, "b": { "d": null, "c": [true] } }));
        assert!(a == b);
        assert!(!same_js_value(&a, &b));
        assert_eq!(js_value_difference(&a, &b).unwrap(), "$.b: keys in another order: got [\"c\", \"d\"], want [\"d\", \"c\"]");
        assert!(same_js_value(&a, &a.clone()));
        crate::assert_json_eq!(a, a.clone());
        crate::assert_json_eq!(Some(&a), Some(a.clone()));
        assert!(std::panic::catch_unwind(|| crate::assert_json_eq!(a, b)).is_err());
        let JsValue::Object(object) = &a else { unreachable!() };
        crate::assert_json_eq!(object, object.clone());
        // undefined, NaN and a Date stay apart from null and from each other.
        assert!(!same_js_value(&JsValue::Undefined, &JsValue::Null));
        assert!(!same_js_value(&JsValue::Number(f64::NAN), &JsValue::Null));
        assert!(!same_js_value(&JsValue::Date(0.0), &JsValue::Number(0.0)));
        assert!(same_js_value(&JsValue::Number(f64::NAN), &JsValue::Number(f64::NAN)));
    }

    /// What the page reads: an undefined key is not a missing key, a hole is an undefined item, but
    /// `1.0` and `1` (and a Date's time either way) are the same.
    #[test]
    fn page_values_keep_undefined_and_ignore_number_text() {
        let undefined = json!({ "$ppo": "undefined" });
        let with = json!({ "a": 1, "b": undefined });
        assert!(page_difference(&with, &json!({ "a": 1 })).is_some());
        assert!(page_difference(&json!({ "a": 1 }), &with).is_some());
        assert!(page_difference(&json!({ "b": undefined, "a": 1 }), &with).is_some());
        assert!(page_difference(&json!([undefined]), &json!([null])).is_some());
        assert!(page_difference(&json!({ "n": { "$ppo": "number", "v": "-0" } }), &json!({ "n": 0 })).is_some());
        assert!(page_difference(&json!({ "a": 1.0, "b": undefined }), &with).is_none());
        assert!(page_difference(&json!({ "$ppo": "date", "v": 5.0 }), &json!({ "$ppo": "date", "v": 5 })).is_none());
        crate::assert_page_eq!(Some(json!({ "a": 1.0, "b": undefined })), Some(&with), "{}", 1);
        assert!(std::panic::catch_unwind(|| crate::assert_page_eq!(json!({ "a": 1 }), with)).is_err());
    }

    #[test]
    fn written_text_is_checked_for_order_and_numbers() {
        assert_json_text("{\"b\":1,\"a\":[0.5]}", 0, &json!({ "b": 1, "a": [0.5] }), "text");
        let order = std::panic::catch_unwind(|| assert_json_text("{\"a\":[0.5],\"b\":1}", 0, &json!({ "b": 1, "a": [0.5] }), "text"));
        assert!(order.is_err());
        let number = std::panic::catch_unwind(|| assert_json_text("{\"b\":1.0}", 0, &json!({ "b": 1.0 }), "text"));
        assert!(number.is_err());
    }
}
