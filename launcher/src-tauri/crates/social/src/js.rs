//! JavaScript's own behaviour that this module's results depend on, beyond what `ppo_common::js`
//! has: `JSON.stringify` of a value (numbers the JavaScript way, also indented), `String(value)`, a
//! string cut at a UTF-16 length that says when it cut a character in half, `Number.isInteger` /
//! `isSafeInteger` of a JSON value, `Math.random`. Checked through the golden files that go through
//! it (stream, wire, discord, files).
// `Number(string)`, `Date.parse` and `Date.now` are ppo-common's, given on here.
// TODO: JSON.stringify of a value, String(value), a string cut at a UTF-16 length belong in ppo-common.

use ppo_common::js::number_to_string;
use serde_json::Value;

/// `JSON.stringify(value)`: as serde_json writes it, but numbers the way JavaScript prints them
/// (`1` for 1.0, `1e+21`).
pub fn json_stringify(value: &Value) -> String {
    let mut out = String::new();
    write_json(&mut out, value, None, 0);
    out
}

/// `JSON.stringify(value, null, indent)`.
pub fn json_stringify_pretty(value: &Value, indent: usize) -> String {
    let mut out = String::new();
    write_json(&mut out, value, Some(indent), 0);
    out
}

fn write_json(out: &mut String, value: &Value, indent: Option<usize>, depth: usize) {
    let newline = |out: &mut String, depth: usize| {
        if let Some(indent) = indent {
            out.push('\n');
            out.push_str(&" ".repeat(indent * depth));
        }
    };
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&number_to_string(n.as_f64().unwrap_or(f64::NAN))),
        Value::String(s) => out.push_str(&ppo_common::js::json_string(s)),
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
                write_json(out, item, indent, depth + 1);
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
                out.push_str(&ppo_common::js::json_string(key));
                out.push(':');
                if indent.is_some() {
                    out.push(' ');
                }
                write_json(out, item, indent, depth + 1);
            }
            newline(out, depth);
            out.push('}');
        }
    }
}

/// `String(value)` of a value JSON can carry (what `new Error(value).message` is).
pub fn string_of(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        // `Array.prototype.join`: null is the empty string.
        Value::Array(items) => {
            items.iter().map(|item| if item.is_null() { String::new() } else { string_of(item) }).collect::<Vec<_>>().join(",")
        }
        Value::Object(_) => "[object Object]".into(),
    }
}

/// `Number(s)` of a string: ppo-common's.
pub fn number(s: &str) -> f64 {
    ppo_common::js::string_to_number(s)
}

/// `s.slice(0, units)` where a lone surrogate would matter: `None` when the cut falls inside a
/// surrogate pair (in JavaScript the string then ends in half a character, which the chat cleaner
/// refuses), else the cut string.
pub fn slice_whole(s: &str, units: usize) -> Option<&str> {
    let mut seen = 0;
    for (at, c) in s.char_indices() {
        if seen == units {
            return Some(&s[..at]);
        }
        seen += c.len_utf16();
        if seen > units {
            return None;
        }
    }
    Some(s)
}

/// `Number.isInteger(v)`'s number: an integer however JSON wrote it (`1`, `1.0`, `1e2`).
pub fn integer(v: Option<&Value>) -> Option<f64> {
    v?.as_f64().filter(|n| n.fract() == 0.0)
}

/// `Number.isSafeInteger(v)`'s number.
pub fn safe_integer(v: Option<&Value>) -> Option<i64> {
    integer(v).filter(|n| n.abs() <= 9_007_199_254_740_991.0).map(|n| n as i64)
}

/// `Date.parse(s)`: V8's parser (ppo-common's `js_date`), local time in the system's zone.
pub fn date_parse(s: &str) -> f64 {
    ppo_common::js_date::date_parse(s, &ppo_common::js_date::local_zone())
}

/// `Date.now()`.
pub fn date_now() -> f64 {
    ppo_common::js::date_now()
}

/// `Math.random()`.
pub fn math_random() -> f64 {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).expect("the system's random bytes");
    (u64::from_le_bytes(bytes) >> 11) as f64 / (1u64 << 53) as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_is_written_as_javascript_writes_it() {
        let v = json!({ "a": 1.0, "b": [1e21, -0.5, 18446744073709551615u64], "c": "é\u{7}\"", "d": {}, "e": [] });
        assert_eq!(json_stringify(&v), r#"{"a":1,"b":[1e+21,-0.5,18446744073709552000],"c":"é\u0007\"","d":{},"e":[]}"#);
        assert_eq!(json_stringify_pretty(&json!({ "hidden": ["a", "b"] }), 2), "{\n  \"hidden\": [\n    \"a\",\n    \"b\"\n  ]\n}");
        assert_eq!(json_stringify_pretty(&json!({ "hidden": [] }), 2), "{\n  \"hidden\": []\n}");
    }

    #[test]
    fn slices_refuse_half_a_character() {
        assert_eq!(slice_whole("abc", 2), Some("ab"));
        assert_eq!(slice_whole("abc", 9), Some("abc"));
        assert_eq!(slice_whole("a😀b", 3), Some("a😀"));
        assert_eq!(slice_whole("a😀b", 2), None);
        assert_eq!(slice_whole("a😀", 3), Some("a😀"));
    }
}
