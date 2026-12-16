//! A JavaScript value as js-yaml makes them from a feed file (and `JSON.parse` from
//! update-info.json): what electron-updater reads its fields from, compares (lodash's `isEqual`),
//! turns into text (`String(value)`, template literals) and writes (`JSON.stringify`).

use ppo_common::js;

#[derive(Debug, Clone)]
pub enum JsValue {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    /// A `Date`: its time in milliseconds (NaN for an invalid date).
    Date(f64),
    Array(Vec<JsValue>),
    Object(JsObject),
}

/// A plain object: its own keys in the order they were set (`keys()` gives JavaScript's order).
#[derive(Debug, Clone, Default)]
pub struct JsObject(pub Vec<(String, JsValue)>);

/// Whether `key` is an array index ("0" to "4294967294" written canonically): such keys come
/// first, in numeric order, in `Object.keys`.
fn array_index(key: &str) -> Option<u32> {
    if key.is_empty() || key.len() > 10 || (key.len() > 1 && key.starts_with('0')) || !key.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u64 = key.parse().ok()?;
    (n < 4294967295).then_some(n as u32)
}

impl JsObject {
    pub fn get(&self, key: &str) -> Option<&JsValue> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn has(&self, key: &str) -> bool {
        self.0.iter().any(|(k, _)| k == key)
    }

    /// `object[key] = value`: an existing key keeps its place.
    pub fn set(&mut self, key: impl Into<String>, value: JsValue) {
        let key = key.into();
        match self.0.iter_mut().find(|(k, _)| *k == key) {
            Some(entry) => entry.1 = value,
            None => self.0.push((key, value)),
        }
    }

    /// `Object.keys(object)` with the values.
    pub fn entries(&self) -> Vec<(&str, &JsValue)> {
        let mut indexed: Vec<(u32, &str, &JsValue)> =
            self.0.iter().filter_map(|(k, v)| array_index(k).map(|i| (i, k.as_str(), v))).collect();
        indexed.sort_by_key(|(i, _, _)| *i);
        let mut out: Vec<(&str, &JsValue)> = indexed.into_iter().map(|(_, k, v)| (k, v)).collect();
        out.extend(self.0.iter().filter(|(k, _)| array_index(k).is_none()).map(|(k, v)| (k.as_str(), v)));
        out
    }
}

impl JsValue {
    /// `value.key` (undefined for anything that has no such own property).
    pub fn get(&self, key: &str) -> &JsValue {
        static UNDEFINED: JsValue = JsValue::Undefined;
        match self {
            JsValue::Object(o) => o.get(key).unwrap_or(&UNDEFINED),
            JsValue::Array(a) => match key.parse::<usize>() {
                Ok(i) if array_index(key).is_some() => a.get(i).unwrap_or(&UNDEFINED),
                _ => &UNDEFINED,
            },
            _ => &UNDEFINED,
        }
    }

    /// `value == null`.
    pub fn is_nullish(&self) -> bool {
        matches!(self, JsValue::Undefined | JsValue::Null)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsValue::String(s) => Some(s),
            _ => None,
        }
    }

    /// `!!value`.
    pub fn truthy(&self) -> bool {
        match self {
            JsValue::Undefined | JsValue::Null => false,
            JsValue::Bool(b) => *b,
            JsValue::Number(n) => !(*n == 0.0 || n.is_nan()),
            JsValue::String(s) => !s.is_empty(),
            _ => true,
        }
    }

    /// `String(value)`, as a template literal writes it. A date is written as its ISO text
    /// (JavaScript writes the local time's long form; the launcher's feeds quote `releaseDate`).
    pub fn to_js_string(&self) -> String {
        match self {
            JsValue::Undefined => "undefined".into(),
            JsValue::Null => "null".into(),
            JsValue::Bool(b) => b.to_string(),
            JsValue::Number(n) => js::number_to_string(*n),
            JsValue::String(s) => s.clone(),
            JsValue::Date(t) => date_iso(*t).unwrap_or_else(|| "Invalid Date".into()),
            JsValue::Array(a) => a.iter().map(JsValue::join_part).collect::<Vec<_>>().join(","),
            JsValue::Object(_) => "[object Object]".into(),
        }
    }

    /// An element as `Array.prototype.join` writes it (null and undefined are empty).
    pub fn join_part(&self) -> String {
        if self.is_nullish() {
            String::new()
        } else {
            self.to_js_string()
        }
    }

    /// The value as `JSON.parse` of `JSON.stringify(value)` would give it back (dates become text).
    pub fn from_json(value: &serde_json::Value) -> JsValue {
        match value {
            serde_json::Value::Null => JsValue::Null,
            serde_json::Value::Bool(b) => JsValue::Bool(*b),
            serde_json::Value::Number(n) => JsValue::Number(n.as_f64().unwrap_or(f64::NAN)),
            serde_json::Value::String(s) => JsValue::String(s.clone()),
            serde_json::Value::Array(a) => JsValue::Array(a.iter().map(JsValue::from_json).collect()),
            serde_json::Value::Object(o) => JsValue::Object(JsObject(o.iter().map(|(k, v)| (k.clone(), JsValue::from_json(v))).collect())),
        }
    }
}

/// `Date.prototype.toISOString` (None for a time it refuses).
pub fn date_iso(t: f64) -> Option<String> {
    if !t.is_finite() || t.abs() > 8.64e15 {
        return None;
    }
    Some(ppo_dolphin_base::js::to_iso_string(t as i64))
}

/// lodash 4's `isEqual` for the values js-yaml and JSON make.
pub fn is_equal(a: &JsValue, b: &JsValue) -> bool {
    match (a, b) {
        (JsValue::Undefined, JsValue::Undefined) | (JsValue::Null, JsValue::Null) => true,
        (JsValue::Bool(x), JsValue::Bool(y)) => x == y,
        (JsValue::Number(x), JsValue::Number(y)) => x == y || (x.is_nan() && y.is_nan()),
        (JsValue::String(x), JsValue::String(y)) => x == y,
        (JsValue::Date(x), JsValue::Date(y)) => x == y || (x.is_nan() && y.is_nan()),
        (JsValue::Array(x), JsValue::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| is_equal(p, q)),
        (JsValue::Object(x), JsValue::Object(y)) => {
            x.0.len() == y.0.len() && x.0.iter().all(|(k, v)| y.get(k).is_some_and(|w| is_equal(v, w)))
        }
        _ => false,
    }
}

/// `JSON.stringify(value, replacer, indent)`: `None` where JSON.stringify answers undefined.
/// `replacer(key, value)` may give a replacement (as a string value), or `None` to keep the value.
pub fn json_stringify(value: &JsValue, indent: &str, replacer: &dyn Fn(&str, &JsValue) -> Option<JsValue>) -> Option<String> {
    fn write(key: &str, value: &JsValue, indent: &str, depth: usize, replacer: &dyn Fn(&str, &JsValue) -> Option<JsValue>) -> Option<String> {
        // toJSON first (a date becomes its ISO text), then the replacer.
        let own;
        let value = match value {
            JsValue::Date(t) => {
                own = date_iso(*t).map(JsValue::String).unwrap_or(JsValue::Null);
                &own
            }
            v => v,
        };
        let replaced = replacer(key, value);
        let value = replaced.as_ref().unwrap_or(value);
        let (open, close) = if indent.is_empty() {
            (String::new(), String::new())
        } else {
            (format!("\n{}", indent.repeat(depth + 1)), format!("\n{}", indent.repeat(depth)))
        };
        match value {
            JsValue::Undefined => None,
            JsValue::Null => Some("null".into()),
            JsValue::Bool(b) => Some(b.to_string()),
            JsValue::Number(n) => Some(if n.is_finite() { js::number_to_string(*n) } else { "null".into() }),
            JsValue::String(s) => Some(js::json_string(s)),
            JsValue::Date(_) => unreachable!(),
            JsValue::Array(items) => {
                if items.is_empty() {
                    return Some("[]".into());
                }
                let parts: Vec<String> = items
                    .iter()
                    .enumerate()
                    .map(|(i, v)| write(&i.to_string(), v, indent, depth + 1, replacer).unwrap_or_else(|| "null".into()))
                    .collect();
                Some(format!("[{open}{}{close}]", parts.join(&format!(",{open}"))))
            }
            JsValue::Object(o) => {
                let colon = if indent.is_empty() { ":" } else { ": " };
                let parts: Vec<String> = o
                    .entries()
                    .into_iter()
                    .filter_map(|(k, v)| write(k, v, indent, depth + 1, replacer).map(|text| format!("{}{colon}{text}", js::json_string(k))))
                    .collect();
                if parts.is_empty() {
                    return Some("{}".into());
                }
                Some(format!("{{{open}{}{close}}}", parts.join(&format!(",{open}"))))
            }
        }
    }
    write("", value, indent, 0, replacer)
}
