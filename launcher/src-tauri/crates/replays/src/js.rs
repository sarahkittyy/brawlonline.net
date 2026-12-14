//! JavaScript's own behaviour where Rust's differs and a replay's results depend on it: `JSON.parse`
//! of a stranger's bytes, `JSON.stringify`'s numbers, `Math.round`, `Math.hypot`, `Array.prototype.sort`
//! with a function that answers NaN. Not a file of the TypeScript: what its ports here share.
//!
//! `Math.round` is ppo-common's (`ppo_common::js`), given on from here. Its `number_to_string` is
//! not used: it writes another last digit than JavaScript where two shortest texts are as near
//! (188.787384033203125 is "188.78738403320312" in JavaScript and here, "188.78738403320313"
//! there; 28 of js.json's 533 numbers).
//!
//! TODO(port): the rest (the JSON reader and writer, numbers as text, `Math.hypot`, the sort,
//! `parseInt`, the order of an object's keys) could move to ppo-common for the other crates.

use serde::ser::SerializeMap;
use serde::Serializer;
use serde_json::Value;
use std::cmp::Ordering;

// ---------------------------------------------------------------------------------------------
// JSON.parse
// ---------------------------------------------------------------------------------------------

/// A value `JSON.parse` gave. Numbers are doubles, as JavaScript's. An object keeps its keys in the
/// order they were written (a key written twice has its last value).
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

static NULL: Json = Json::Null;

/// Containers nested deeper than this are checked but not kept (they come out empty): nothing here
/// reads a replay's JSON more than three levels down, and `JSON.parse` has no depth limit, so a file
/// with 30,000 brackets in an unused field must still read (and must not overflow the stack).
const KEEP_DEPTH: usize = 8;

impl Json {
    /// `v.key` of a value already known to be an object (`obj(v)`): `undefined` reads as `Null`
    /// (nothing here tells `undefined` from `null`).
    pub fn get(&self, key: &str) -> &Json {
        match self {
            Json::Object(fields) => fields.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v).unwrap_or(&NULL),
            _ => &NULL,
        }
    }

    /// `v[index]` of an array.
    pub fn at(&self, index: usize) -> &Json {
        match self {
            Json::Array(items) => items.get(index).unwrap_or(&NULL),
            _ => &NULL,
        }
    }

    /// `Array.isArray(v) ? v : null`.
    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    /// `typeof v === "string" ? v : null`.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(s) => Some(s),
            _ => None,
        }
    }

    /// `typeof v === "number" ? v : null`.
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Json::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Json::Object(_))
    }

    /// The replay readers' `obj(v)`: `v` when it is an object (not null, not an array), else `{}`.
    pub fn obj(&self) -> &Json {
        static EMPTY: Json = Json::Object(Vec::new());
        if self.is_object() {
            self
        } else {
            &EMPTY
        }
    }
}

/// `buffer.toString("utf8")`: bytes that are not UTF-8 become U+FFFD, one for each maximal part of
/// a broken sequence (Node's and Rust's decoders both follow the Unicode recommendation).
pub fn utf8_to_string(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `JSON.parse(text)`, or `None` where it throws (a SyntaxError).
///
/// A lone surrogate escape (`"\ud800"`), which a JavaScript string can hold and a Rust one cannot,
/// becomes U+FFFD (PORT_NOTES.md).
pub fn json_parse(text: &str) -> Option<Json> {
    let mut parser = Parser { s: text.as_bytes(), i: 0 };
    parser.ws();
    let value = parser.value(0)?;
    parser.ws();
    if parser.i == parser.s.len() {
        Some(value)
    } else {
        None
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.peek() {
            self.i += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> Option<()> {
        if self.peek() == Some(byte) {
            self.i += 1;
            Some(())
        } else {
            None
        }
    }

    fn literal(&mut self, word: &[u8]) -> Option<()> {
        if self.s[self.i..].starts_with(word) {
            self.i += word.len();
            Some(())
        } else {
            None
        }
    }

    /// A value that is not a container.
    fn scalar(&mut self) -> Option<Json> {
        match self.peek()? {
            b'"' => self.string().map(Json::String),
            b't' => self.literal(b"true").map(|_| Json::Bool(true)),
            b'f' => self.literal(b"false").map(|_| Json::Bool(false)),
            b'n' => self.literal(b"null").map(|_| Json::Null),
            b'-' | b'0'..=b'9' => self.number().map(Json::Number),
            _ => None,
        }
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        match self.peek()? {
            b'[' if depth >= KEEP_DEPTH => self.skip_container().map(|_| Json::Array(Vec::new())),
            b'{' if depth >= KEEP_DEPTH => self.skip_container().map(|_| Json::Object(Vec::new())),
            b'[' => {
                self.i += 1;
                let mut items = Vec::new();
                self.ws();
                if self.eat(b']').is_some() {
                    return Some(Json::Array(items));
                }
                loop {
                    self.ws();
                    items.push(self.value(depth + 1)?);
                    self.ws();
                    match self.peek()? {
                        b',' => self.i += 1,
                        b']' => {
                            self.i += 1;
                            return Some(Json::Array(items));
                        }
                        _ => return None,
                    }
                }
            }
            b'{' => {
                self.i += 1;
                let mut fields = Vec::new();
                self.ws();
                if self.eat(b'}').is_some() {
                    return Some(Json::Object(fields));
                }
                loop {
                    self.ws();
                    let key = self.string()?;
                    self.ws();
                    self.eat(b':')?;
                    self.ws();
                    let value = self.value(depth + 1)?;
                    fields.push((key, value));
                    self.ws();
                    match self.peek()? {
                        b',' => self.i += 1,
                        b'}' => {
                            self.i += 1;
                            return Some(Json::Object(fields));
                        }
                        _ => return None,
                    }
                }
            }
            _ => self.scalar(),
        }
    }

    /// Checks a container (at its `[` or `{`) without keeping it, and without recursion.
    fn skip_container(&mut self) -> Option<()> {
        let mut open: Vec<u8> = Vec::new();
        loop {
            // A value starts here.
            self.ws();
            let mut done = false;
            match self.peek()? {
                b'[' => {
                    self.i += 1;
                    self.ws();
                    if self.eat(b']').is_some() {
                        done = true;
                    } else {
                        open.push(b'[');
                    }
                }
                b'{' => {
                    self.i += 1;
                    self.ws();
                    if self.eat(b'}').is_some() {
                        done = true;
                    } else {
                        open.push(b'{');
                        self.string()?;
                        self.ws();
                        self.eat(b':')?;
                    }
                }
                _ => {
                    self.scalar()?;
                    done = true;
                }
            }
            // A value ended: what follows it in the containers still open.
            while done {
                let Some(&top) = open.last() else {
                    return Some(());
                };
                self.ws();
                match (top, self.peek()?) {
                    (b'[', b',') => {
                        self.i += 1;
                        done = false;
                    }
                    (b'{', b',') => {
                        self.i += 1;
                        self.ws();
                        self.string()?;
                        self.ws();
                        self.eat(b':')?;
                        done = false;
                    }
                    (b'[', b']') | (b'{', b'}') => {
                        self.i += 1;
                        open.pop();
                    }
                    _ => return None,
                }
            }
        }
    }

    fn number(&mut self) -> Option<f64> {
        let start = self.i;
        let _ = self.eat(b'-');
        match self.peek()? {
            b'0' => self.i += 1,
            b'1'..=b'9' => {
                while let Some(b'0'..=b'9') = self.peek() {
                    self.i += 1;
                }
            }
            _ => return None,
        }
        if self.peek() == Some(b'.') {
            self.i += 1;
            let digits = self.i;
            while let Some(b'0'..=b'9') = self.peek() {
                self.i += 1;
            }
            if self.i == digits {
                return None;
            }
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.i += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.i += 1;
            }
            let digits = self.i;
            while let Some(b'0'..=b'9') = self.peek() {
                self.i += 1;
            }
            if self.i == digits {
                return None;
            }
        }
        // (Rust reads a decimal as JavaScript does: the nearest double, Infinity past the largest.)
        std::str::from_utf8(&self.s[start..self.i]).ok()?.parse::<f64>().ok()
    }

    fn hex4(&mut self) -> Option<u32> {
        let digits = self.s.get(self.i..self.i + 4)?;
        let mut value = 0u32;
        for &d in digits {
            value = value << 4 | (d as char).to_digit(16)?;
        }
        self.i += 4;
        Some(value)
    }

    fn string(&mut self) -> Option<String> {
        self.eat(b'"')?;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let byte = self.peek()?;
            self.i += 1;
            match byte {
                b'"' => break,
                0..=0x1f => return None,
                b'\\' => {
                    let escape = self.peek()?;
                    self.i += 1;
                    match escape {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let unit = self.hex4()?;
                            let mut code = unit;
                            if (0xd800..0xdc00).contains(&unit) {
                                // A pair when a low surrogate's escape follows, else alone.
                                let rest = &self.s[self.i..];
                                let low = if rest.starts_with(b"\\u") {
                                    let at = self.i;
                                    self.i += 2;
                                    match self.hex4() {
                                        Some(low) if (0xdc00..0xe000).contains(&low) => Some(low),
                                        _ => {
                                            self.i = at;
                                            None
                                        }
                                    }
                                } else {
                                    None
                                };
                                code = match low {
                                    Some(low) => 0x10000 + ((unit - 0xd800) << 10) + (low - 0xdc00),
                                    None => 0xfffd,
                                };
                            }
                            let c = char::from_u32(code).unwrap_or('\u{fffd}');
                            out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                        }
                        _ => return None,
                    }
                }
                _ => out.push(byte),
            }
        }
        // (Whole UTF-8 sequences were copied: the text was a `str`, and its quotes and backslashes
        // are single bytes.)
        String::from_utf8(out).ok()
    }
}

// ---------------------------------------------------------------------------------------------
// Numbers
// ---------------------------------------------------------------------------------------------

/// `String(n)` / `${n}` / JSON.stringify's digits of a finite number.
pub fn number_to_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n == 0.0 {
        return "0".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    let sign = if n < 0.0 { "-" } else { "" };
    // The shortest digits that read back as the same double, as JavaScript picks them: Rust's `{:e}`.
    let exp_form = format!("{:e}", n.abs());
    let (mantissa, exponent) = exp_form.split_once('e').expect("an exponent");
    let mut digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    // Where the double lies exactly half way between two candidates of that length, V8 takes the one
    // with an even last digit and Rust the higher: 188.787384033203125 is "188.78738403320312".
    let exact = format!("{:.800e}", n.abs());
    let exact: String = exact.split_once('e').expect("an exponent").0.chars().filter(|c| *c != '.').collect();
    let exact = exact.trim_end_matches('0');
    if exact.len() == digits.len() + 1 && exact.ends_with('5') && exact[..digits.len()] != digits {
        let lower = &exact[..digits.len()];
        let even = (lower.as_bytes()[lower.len() - 1] - b'0') % 2 == 0;
        let reads_back = format!("{}.{}e{exponent}", &lower[..1], &lower[1..]).parse::<f64>() == Ok(n.abs());
        if even && reads_back {
            digits = lower.to_string();
        }
    }
    let k = digits.len() as i32;
    // The number is 0.d1d2..dk * 10^point.
    let point = exponent.parse::<i32>().expect("a number") + 1;
    let body = if k <= point && point <= 21 {
        format!("{digits}{}", "0".repeat((point - k) as usize))
    } else if 0 < point && point <= 21 {
        format!("{}.{}", &digits[..point as usize], &digits[point as usize..])
    } else if -6 < point && point <= 0 {
        format!("0.{}{digits}", "0".repeat((-point) as usize))
    } else {
        let e = point - 1;
        let e_sign = if e < 0 { '-' } else { '+' };
        if k == 1 {
            format!("{digits}e{e_sign}{}", e.abs())
        } else {
            format!("{}.{}e{e_sign}{}", &digits[..1], &digits[1..], e.abs())
        }
    };
    format!("{sign}{body}")
}

/// `parseInt(text, 10)`: white space, a sign, then digits as far as they go; NaN without a digit.
pub fn parse_int_10(text: &str) -> f64 {
    let rest = ppo_common::js::trim_start(text);
    let (negative, rest) = match rest.as_bytes().first() {
        Some(b'-') => (true, &rest[1..]),
        Some(b'+') => (false, &rest[1..]),
        _ => (false, rest),
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return f64::NAN;
    }
    // (As many digits as there are: the nearest double, as V8's.)
    let value: f64 = rest[..digits].parse().unwrap_or(f64::NAN);
    if negative {
        -value
    } else {
        value
    }
}

/// The keys of an object in the order `Object.keys` (and JSON) gives them when they were set in
/// this order: the keys that are array indexes (whole numbers below 2^32 - 1 as `String(n)` writes
/// them) first and by their number, then the others as they were set. A key set again keeps its
/// place, and `__proto__` is not a key (setting it sets the prototype).
pub fn own_keys_in_order(keys: &[String]) -> Vec<String> {
    let index_of = |key: &str| -> Option<u32> {
        if key.is_empty() || key.len() > 10 || !key.bytes().all(|b| b.is_ascii_digit()) || (key.len() > 1 && key.starts_with('0')) {
            return None;
        }
        key.parse::<u64>().ok().filter(|n| *n < u32::MAX as u64).map(|n| n as u32)
    };
    let mut indexes: Vec<u32> = Vec::new();
    let mut names: Vec<&String> = Vec::new();
    for key in keys {
        if key == "__proto__" {
            continue;
        }
        match index_of(key) {
            Some(index) => {
                if !indexes.contains(&index) {
                    indexes.push(index);
                }
            }
            None => {
                if !names.contains(&key) {
                    names.push(key);
                }
            }
        }
    }
    indexes.sort_unstable();
    indexes.iter().map(u32::to_string).chain(names.into_iter().cloned()).collect()
}

/// `Math.round(x)`: ppo-common's.
pub use ppo_common::js::math_round;

/// `Math.hypot(x, y)` as V8 computes it (scaled by the larger, Kahan-summed): not always the same
/// last digit as `sqrt(x*x + y*y)`.
pub fn math_hypot(x: f64, y: f64) -> f64 {
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let values = [x.abs(), y.abs()];
    let max = values[0].max(values[1]);
    if max == 0.0 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    let mut compensation = 0.0f64;
    for v in values {
        let n = v / max;
        let summand = n * n - compensation;
        let preliminary = sum + summand;
        compensation = (preliminary - sum) - summand;
        sum = preliminary;
    }
    sum.sqrt() * max
}

/// `Number.isInteger(v) && v >= min && v <= max ? v : null` of a JSON number.
pub fn integer_in(v: &Json, min: f64, max: f64) -> Option<i64> {
    match v {
        Json::Number(n) if n.is_finite() && n.fract() == 0.0 && *n >= min && *n <= max => Some(*n as i64),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// What the page gets (ppo_ipc::js tags) and JSON.stringify
// ---------------------------------------------------------------------------------------------

/// A number field of an answer: NaN, the infinities and -0 travel tagged, as the page's bridge
/// writes them (launcher/src/tauri/codec.ts), since JSON has no word for them and Electron's IPC
/// carried them.
pub fn ser_f64<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    let tagged = if value.is_nan() {
        Some("NaN")
    } else if *value == f64::INFINITY {
        Some("Infinity")
    } else if *value == f64::NEG_INFINITY {
        Some("-Infinity")
    } else if *value == 0.0 && value.is_sign_negative() {
        Some("-0")
    } else {
        None
    };
    match tagged {
        Some(text) => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry(ppo_ipc::js::TAG, "number")?;
            map.serialize_entry("v", text)?;
            map.end()
        }
        // A whole number is written as one ("12", not "12.0"): what is written is then also what
        // JSON.stringify writes.
        None if value.fract() == 0.0 && value.abs() < 9_007_199_254_740_992.0 => serializer.serialize_i64(*value as i64),
        None => serializer.serialize_f64(*value),
    }
}

/// [`ser_f64`] for a field that is `undefined` without a value.
pub fn ser_f64_or_undefined<S: Serializer>(value: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error> {
    match value {
        Some(v) => ser_f64(v, serializer),
        None => ppo_ipc::js::undefined_if_none(&None::<u8>, serializer),
    }
}

fn tag_of(value: &Value) -> Option<&str> {
    value.as_object()?.get(ppo_ipc::js::TAG)?.as_str()
}

/// `JSON.stringify(value)` of a value as it is serialized for the page: a field that is `undefined`
/// is left out (`null` in an array), NaN and the infinities are `null`, -0 is `0`, and numbers are
/// written JavaScript's way (`1e+21`, `12` for 12.0).
pub fn json_stringify(value: &Value) -> String {
    let mut out = String::new();
    write_json(value, &mut out, true);
    out
}

/// The value as the page's bridge would write it (`JSON.stringify(encode(value))`, codec.ts): the
/// tags stay. What the golden files of answers hold.
pub fn ipc_stringify(value: &Value) -> String {
    let mut out = String::new();
    write_json(value, &mut out, false);
    out
}

fn write_json(value: &Value, out: &mut String, resolve_tags: bool) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                out.push_str(&i.to_string());
            } else if let Some(u) = n.as_u64() {
                out.push_str(&number_to_string(u as f64));
            } else {
                out.push_str(&number_to_string(n.as_f64().unwrap_or(f64::NAN)));
            }
        }
        Value::String(s) => write_json_string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if resolve_tags && tag_of(item) == Some("undefined") {
                    out.push_str("null");
                } else {
                    write_json(item, out, resolve_tags);
                }
            }
            out.push(']');
        }
        Value::Object(map) => {
            if resolve_tags {
                match tag_of(value) {
                    Some("number") => {
                        // NaN, Infinity: null. -0: 0.
                        out.push_str(if map.get("v").and_then(Value::as_str) == Some("-0") { "0" } else { "null" });
                        return;
                    }
                    Some("undefined") => {
                        // (At the top: JSON.stringify(undefined) is undefined; nothing here asks.)
                        out.push_str("null");
                        return;
                    }
                    _ => {}
                }
            }
            out.push('{');
            let mut first = true;
            for (key, field) in map {
                if resolve_tags && tag_of(field) == Some("undefined") {
                    continue;
                }
                if !first {
                    out.push(',');
                }
                first = false;
                write_json_string(key, out);
                out.push(':');
                write_json(field, out, resolve_tags);
            }
            out.push('}');
        }
    }
}

fn write_json_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

// ---------------------------------------------------------------------------------------------
// Array.prototype.sort
// ---------------------------------------------------------------------------------------------

/// `array.sort(compare)` where `compare` answers a number that may be NaN (a difference of scores
/// that a damaged replay made NaN or infinite). V8 takes NaN as 0, and then the order it leaves
/// depends on how it sorts; Rust's own sort may refuse such a function. This is V8's sort
/// (third_party/v8/builtins/array-sort.tq) for an array of up to 63 items, where its minimum run is
/// the whole array: the run at the start, then a binary insertion sort. It is used for any length:
/// with a function that orders consistently every stable sort gives the same result, so it only
/// differs from V8's merges for 64 items or more whose function is not consistent (PORT_NOTES.md).
pub fn sort_by_number<T>(items: &mut Vec<T>, compare: impl Fn(&T, &T) -> f64) {
    let order = |a: &T, b: &T| -> Ordering {
        let v = compare(a, b);
        if v < 0.0 {
            Ordering::Less
        } else if v > 0.0 {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    };
    let n = items.len();
    if n < 2 {
        return;
    }
    // V8's CountAndMakeRun: the run at the start, reversed when it strictly descends.
    let mut run = 2;
    let descending = order(&items[1], &items[0]) == Ordering::Less;
    while run < n {
        let less = order(&items[run], &items[run - 1]) == Ordering::Less;
        if less != descending {
            break;
        }
        run += 1;
    }
    if descending {
        items[..run].reverse();
    }
    // V8's BinaryInsertionSort from the end of the run.
    for start in run..n {
        let mut left = 0;
        let mut right = start;
        while left < right {
            let mid = left + ((right - left) >> 1);
            if order(&items[start], &items[mid]) == Ordering::Less {
                right = mid;
            } else {
                left = mid + 1;
            }
        }
        items[left..=start].rotate_right(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_parse_reads_what_javascript_reads() {
        assert_eq!(json_parse(" [1, -0.5e1, true, null, \"a\\u00e9\\ud83d\\ude00\\n\"] "), Some(Json::Array(vec![
            Json::Number(1.0),
            Json::Number(-5.0),
            Json::Bool(true),
            Json::Null,
            Json::String("aé😀\n".into()),
        ])));
        let object = json_parse(r#"{"a":1,"b":{"c":[]},"a":2}"#).unwrap();
        assert_eq!(object.get("a"), &Json::Number(2.0));
        assert_eq!(object.get("b").get("c"), &Json::Array(vec![]));
        assert_eq!(object.get("missing"), &Json::Null);
        assert_eq!(json_parse("1e400"), Some(Json::Number(f64::INFINITY)));
        assert_eq!(json_parse(r#""\ud800x""#), Some(Json::String("\u{fffd}x".into())));
        for bad in ["", "01", "1.", ".5", "+1", "[1,]", "{\"a\":1,}", "'a'", "\"\t\"", "nul", "1 2", "\u{feff}1", "{a:1}", "\"\\x41\"", "NaN"] {
            assert_eq!(json_parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn json_parse_takes_any_depth() {
        let deep = format!("{{\"a\":{}1{},\"b\":2}}", "[".repeat(40_000), "]".repeat(40_000));
        assert_eq!(json_parse(&deep).unwrap().get("b"), &Json::Number(2.0));
        let deep = format!("{}{}", "[{\"k\":".repeat(20_000), "}]".repeat(20_000));
        assert_eq!(json_parse(&deep), None); // the innermost object has a key without a value
        let deep = format!("{}1{}", "[{\"k\":".repeat(20_000), "}]".repeat(20_000));
        assert!(json_parse(&deep).is_some());
        let unbalanced = format!("{}{}", "[".repeat(100), "]".repeat(99));
        assert_eq!(json_parse(&unbalanced), None);
    }

    #[test]
    fn numbers_are_written_as_javascript_writes_them() {
        for (n, text) in [
            (0.0, "0"),
            (-0.0, "0"),
            (12.0, "12"),
            (40.5, "40.5"),
            (1e21, "1e+21"),
            (1.5e-7, "1.5e-7"),
            (0.000001, "0.000001"),
            (123456789012345680000.0, "123456789012345680000"),
            (-1.25, "-1.25"),
            (0.1 + 0.2, "0.30000000000000004"),
        ] {
            assert_eq!(number_to_string(n), text);
        }
        assert_eq!([math_round(2.5), math_round(-2.5), math_round(0.49999999999999994), math_round(-0.2)], [3.0, -2.0, 0.0, -0.0]);
        assert!(math_round(-0.2).is_sign_negative());
        assert_eq!(math_hypot(24.0, 32.0), 40.0);
    }

    #[test]
    fn stringify_resolves_the_tags_as_json_stringify_would() {
        let value = serde_json::json!({
            "a": { "$ppo": "undefined" },
            "b": [1.0, { "$ppo": "undefined" }, { "$ppo": "number", "v": "NaN" }, { "$ppo": "number", "v": "-0" }],
            "c": 1e21,
            "d": "x\u{1}\"",
        });
        assert_eq!(json_stringify(&value), r#"{"b":[1,null,null,0],"c":1e+21,"d":"x\u0001\""}"#);
        assert_eq!(
            ipc_stringify(&value),
            r#"{"a":{"$ppo":"undefined"},"b":[1,{"$ppo":"undefined"},{"$ppo":"number","v":"NaN"},{"$ppo":"number","v":"-0"}],"c":1e+21,"d":"x\u0001\""}"#
        );
    }

    #[test]
    fn sort_keeps_equal_items_in_order_and_takes_nan_as_equal() {
        let mut items = vec![(3.0, 'a'), (1.0, 'b'), (3.0, 'c'), (2.0, 'd'), (1.0, 'e')];
        sort_by_number(&mut items, |a, b| b.0 - a.0);
        assert_eq!(items, vec![(3.0, 'a'), (3.0, 'c'), (2.0, 'd'), (1.0, 'b'), (1.0, 'e')]);
        let mut items = vec![1.0, f64::NAN, 3.0, 2.0];
        sort_by_number(&mut items, |a, b| b - a);
        assert_eq!(items.len(), 4);
    }
}
