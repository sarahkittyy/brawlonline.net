//! `JSON.parse` and `JSON.stringify(value, null, 2)` as V8 does them: what electron-settings reads
//! the Settings file with and writes it with. Not a file of the TypeScript. (From ppo-settings' copy, moved here in work package 25.)
//!
//! * [`parse`] gives what `JSON.parse` gives (every number a double, `1e999` infinity, a repeated key
//!   once with its last value, index keys first) or its `SyntaxError`'s message, which the launcher
//!   shows when the Settings file is damaged.
//! * [`stringify_pretty`] writes the file's text: numbers as JavaScript writes them, a Date as its
//!   ISO text, `undefined` left out of an object and `null` in an array, NaN and infinities `null`.

use crate::js_value::{JsObject, JsValue};
use crate::js::{json_string, number_to_string};

/// Positions in a message count UTF-16 units, as JavaScript's strings do.
struct Parser<'a> {
    source: &'a [u16],
    at: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    Number,
    String,
    LBrace,
    RBrace,
    LBrack,
    RBrack,
    True,
    False,
    Null,
    Whitespace,
    Colon,
    Comma,
    Illegal,
    Eos,
}

fn token_of(c: u16) -> Token {
    match c {
        0x09 | 0x0A | 0x0D | 0x20 => Token::Whitespace,
        0x22 => Token::String,
        0x2D | 0x30..=0x39 => Token::Number,
        0x7B => Token::LBrace,
        0x7D => Token::RBrace,
        0x5B => Token::LBrack,
        0x5D => Token::RBrack,
        0x3A => Token::Colon,
        0x2C => Token::Comma,
        0x74 => Token::True,
        0x66 => Token::False,
        0x6E => Token::Null,
        _ => Token::Illegal,
    }
}

fn is_digit(c: Option<u16>) -> bool {
    c.is_some_and(|c| (0x30..=0x39).contains(&c))
}

/// A character that can go on in a number: a digit, `.`, `e`, `E`, `-`, `+`.
fn is_number_part(c: Option<u16>) -> bool {
    is_digit(c) || c.is_some_and(|c| matches!(c, 0x2E | 0x65 | 0x45 | 0x2D | 0x2B))
}

/// How many characters V8 shows on each side of the place.
const MAX_CONTEXT_CHARACTERS: usize = 10;
const MIN_ORIGINAL_SOURCE_LENGTH_FOR_CONTEXT: usize = MAX_CONTEXT_CHARACTERS * 2 + 1;

type Parsed<T> = Result<T, String>;

impl Parser<'_> {
    fn current(&self) -> Option<u16> {
        self.source.get(self.at).copied()
    }

    /// Moves on one character and gives the one now under the cursor.
    fn next(&mut self) -> Option<u16> {
        self.at += 1;
        self.current()
    }

    fn peek(&self) -> Token {
        self.current().map_or(Token::Eos, token_of)
    }

    fn skip_whitespace(&mut self) {
        while self.peek() == Token::Whitespace {
            self.at += 1;
        }
    }

    fn text(&self, from: usize, to: usize) -> String {
        String::from_utf16_lossy(&self.source[from.min(self.source.len())..to.min(self.source.len())])
    }

    /// " at position N (line L column C)" of the cursor.
    fn place(&self) -> String {
        let mut line = 1;
        let mut last_line_break = 0;
        let mut i = 0;
        let end = self.at.min(self.source.len());
        while i < end {
            // \r\n counts as a single line terminator.
            if self.source[i] == 0x0D && i + 1 < end && self.source[i + 1] == 0x0A {
                i += 1;
            }
            if self.source[i] == 0x0D || self.source[i] == 0x0A {
                line += 1;
                last_line_break = i + 1;
            }
            i += 1;
        }
        format!(" in JSON at position {} (line {line} column {})", self.at, 1 + self.at - last_line_break)
    }

    fn fail<T>(&self, what: &str) -> Parsed<T> {
        Err(format!("{what}{}", self.place()))
    }

    fn is_special_string(&self) -> bool {
        ["NaN", "Infinity", "undefined", "[object Object]"].iter().any(|s| s.encode_utf16().eq(self.source.iter().copied()))
    }

    /// The message for a token that cannot be where the cursor is.
    fn unexpected<T>(&self, token: Token) -> Parsed<T> {
        match token {
            Token::Eos => Err("Unexpected end of JSON input".into()),
            Token::Number => self.fail("Unexpected number"),
            Token::String => self.fail("Unexpected string"),
            _ => {
                let length = self.source.len();
                if self.is_special_string() {
                    return Err(format!("\"{}\" is not valid JSON", self.text(0, length)));
                }
                let pos = self.at;
                let c = self.text(pos, pos + 1);
                Err(if length < MIN_ORIGINAL_SOURCE_LENGTH_FOR_CONTEXT {
                    format!("Unexpected token '{c}', \"{}\" is not valid JSON", self.text(0, length))
                } else if pos < MAX_CONTEXT_CHARACTERS {
                    format!("Unexpected token '{c}', \"{}\"... is not valid JSON", self.text(0, pos + MAX_CONTEXT_CHARACTERS))
                } else if pos < length - MAX_CONTEXT_CHARACTERS {
                    format!(
                        "Unexpected token '{c}', ...\"{}\"... is not valid JSON",
                        self.text(pos - MAX_CONTEXT_CHARACTERS, pos + MAX_CONTEXT_CHARACTERS)
                    )
                } else {
                    format!("Unexpected token '{c}', ...\"{}\" is not valid JSON", self.text(pos - MAX_CONTEXT_CHARACTERS, length))
                })
            }
        }
    }

    fn unexpected_here<T>(&self) -> Parsed<T> {
        self.unexpected(self.peek())
    }

    fn value(&mut self) -> Parsed<JsValue> {
        self.skip_whitespace();
        match self.peek() {
            Token::String => {
                self.at += 1;
                self.string().map(JsValue::String)
            }
            Token::Number => self.number(),
            Token::LBrace => {
                self.at += 1;
                self.object()
            }
            Token::LBrack => {
                self.at += 1;
                self.array()
            }
            Token::True => self.literal("true", JsValue::Bool(true)),
            Token::False => self.literal("false", JsValue::Bool(false)),
            Token::Null => self.literal("null", JsValue::Null),
            _ => self.unexpected_here(),
        }
    }

    fn object(&mut self) -> Parsed<JsValue> {
        let mut object = JsObject::new();
        self.skip_whitespace();
        if self.peek() == Token::RBrace {
            self.at += 1;
            return Ok(JsValue::Object(object));
        }
        let mut first = true;
        loop {
            self.skip_whitespace();
            if self.peek() != Token::String {
                return self.fail(if first { "Expected property name or '}'" } else { "Expected double-quoted property name" });
            }
            first = false;
            self.at += 1;
            let key = self.string()?;
            self.skip_whitespace();
            if self.peek() != Token::Colon {
                return self.fail("Expected ':' after property name");
            }
            self.at += 1;
            let value = self.value()?;
            object.set(&key, value);
            self.skip_whitespace();
            match self.peek() {
                Token::Comma => self.at += 1,
                Token::RBrace => {
                    self.at += 1;
                    return Ok(JsValue::Object(object));
                }
                _ => return self.fail("Expected ',' or '}' after property value"),
            }
        }
    }

    fn array(&mut self) -> Parsed<JsValue> {
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Token::RBrack {
            self.at += 1;
            return Ok(JsValue::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_whitespace();
            match self.peek() {
                Token::Comma => self.at += 1,
                Token::RBrack => {
                    self.at += 1;
                    return Ok(JsValue::Array(items));
                }
                _ => return self.fail("Expected ',' or ']' after array element"),
            }
        }
    }

    fn literal(&mut self, word: &str, value: JsValue) -> Parsed<JsValue> {
        let word: Vec<u16> = word.encode_utf16().collect();
        let remaining = self.source.len() - self.at;
        if remaining >= word.len() && self.source[self.at..self.at + word.len()] == word[..] {
            self.at += word.len();
            return Ok(value);
        }
        self.at += 1;
        for expected in &word[1..] {
            match self.current() {
                None => break,
                Some(c) if c == *expected => self.at += 1,
                Some(_) => return self.unexpected_here(),
            }
        }
        self.unexpected(Token::Eos)
    }

    fn number(&mut self) -> Parsed<JsValue> {
        let start = self.at;
        let negative = self.current() == Some(0x2D);
        if negative {
            self.at += 1;
        }
        if self.current() == Some(0x30) {
            // Prefix zero is only allowed if it's the only digit before a decimal point or exponent.
            let c = self.next();
            if is_digit(c) {
                return self.unexpected(Token::Number);
            }
        } else {
            let digits = self.at;
            while is_digit(self.current()) {
                self.at += 1;
            }
            if self.at == digits {
                return self.fail("No number after minus sign");
            }
        }
        if is_number_part(self.current()) {
            if self.current() == Some(0x2E) {
                if !is_digit(self.next()) {
                    return self.fail("Unterminated fractional number");
                }
                while is_digit(self.current()) {
                    self.at += 1;
                }
            }
            if matches!(self.current(), Some(0x65 | 0x45)) {
                let mut c = self.next();
                if matches!(c, Some(0x2D | 0x2B)) {
                    c = self.next();
                }
                if !is_digit(c) {
                    return self.fail("Exponent part is missing a number");
                }
                while is_digit(self.current()) {
                    self.at += 1;
                }
            }
        }
        let text = self.text(start, self.at);
        // (Rust reads a decimal text to the nearest double, an overflow as infinity: as V8 does.)
        Ok(JsValue::Number(text.parse::<f64>().unwrap_or(f64::NAN)))
    }

    /// The string whose opening quote was just passed.
    fn string(&mut self) -> Parsed<String> {
        let mut units: Vec<u16> = Vec::new();
        loop {
            let Some(c) = self.current() else {
                return self.fail("Unterminated string");
            };
            match c {
                0x22 => {
                    self.at += 1;
                    return Ok(String::from_utf16_lossy(&units));
                }
                0x5C => {
                    let escape = self.next();
                    let unit = match escape {
                        Some(0x22) => 0x22,
                        Some(0x5C) => 0x5C,
                        Some(0x2F) => 0x2F,
                        Some(0x62) => 0x08,
                        Some(0x66) => 0x0C,
                        Some(0x6E) => 0x0A,
                        Some(0x72) => 0x0D,
                        Some(0x74) => 0x09,
                        Some(0x75) => {
                            let mut value: u16 = 0;
                            for _ in 0..4 {
                                let digit = self.next().and_then(|c| char::from_u32(u32::from(c))).and_then(|c| c.to_digit(16));
                                match digit {
                                    Some(digit) => value = value * 16 + digit as u16,
                                    None => return self.fail("Bad Unicode escape"),
                                }
                            }
                            value
                        }
                        // (Outside Latin-1, or the text's end: told as any character that cannot be there.)
                        None => return self.unexpected(Token::Eos),
                        Some(c) if c > 0xFF => return self.unexpected(Token::Illegal),
                        Some(_) => return self.fail("Bad escaped character"),
                    };
                    units.push(unit);
                    self.at += 1;
                }
                c if c < 0x20 => return self.fail("Bad control character in string literal"),
                c => {
                    units.push(c);
                    self.at += 1;
                }
            }
        }
    }
}

/// `JSON.parse(text)`; the error is the `SyntaxError`'s message.
pub fn parse(text: &str) -> Result<JsValue, String> {
    let source: Vec<u16> = text.encode_utf16().collect();
    let mut parser = Parser { source: &source, at: 0 };
    let value = parser.value()?;
    parser.skip_whitespace();
    if parser.peek() != Token::Eos {
        return parser.fail("Unexpected non-whitespace character after JSON").map_err(|message: String| {
            // (This one is worded "after JSON at position", not "in JSON at position".)
            message.replacen(" in JSON at position", " at position", 1)
        });
    }
    Ok(value)
}

/// `new Date(ms).toISOString()`, or `None` for an invalid date (whose `toJSON` is null).
pub fn date_to_iso_string(ms: f64) -> Option<String> {
    if !ms.is_finite() || ms.abs() > 8.64e15 {
        return None;
    }
    let ms = ms.trunc() as i64;
    let days = ms.div_euclid(86_400_000);
    let in_day = ms.rem_euclid(86_400_000);
    // Days since 1970-01-01 to a date of the proleptic Gregorian calendar.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let year_text = if (0..=9999).contains(&year) {
        format!("{year:04}")
    } else {
        format!("{}{:06}", if year < 0 { '-' } else { '+' }, year.abs())
    };
    Some(format!(
        "{year_text}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        in_day / 3_600_000,
        in_day / 60_000 % 60,
        in_day / 1000 % 60,
        in_day % 1000
    ))
}

fn write(out: &mut String, value: &JsValue, indent: usize, depth: usize) {
    let pad = |out: &mut String, depth: usize| out.extend(std::iter::repeat_n(' ', indent * depth));
    match value {
        // (Only inside an array: an object's undefined properties are left out, by the caller.)
        JsValue::Undefined | JsValue::Null => out.push_str("null"),
        JsValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        JsValue::Number(n) => out.push_str(&if n.is_finite() { number_to_string(*n) } else { "null".into() }),
        JsValue::String(s) => out.push_str(&json_string(s)),
        JsValue::Date(ms) => match date_to_iso_string(*ms) {
            Some(text) => out.push_str(&json_string(&text)),
            None => out.push_str("null"),
        },
        JsValue::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                out.push_str(if i == 0 { "\n" } else { ",\n" });
                pad(out, depth + 1);
                write(out, item, indent, depth + 1);
            }
            out.push('\n');
            pad(out, depth);
            out.push(']');
        }
        JsValue::Object(object) => {
            let mut any = false;
            for (key, item) in object.iter().filter(|(_, item)| !item.is_undefined()) {
                out.push_str(if any { ",\n" } else { "{\n" });
                any = true;
                pad(out, depth + 1);
                out.push_str(&json_string(key));
                out.push_str(": ");
                write(out, item, indent, depth + 1);
            }
            if any {
                out.push('\n');
                pad(out, depth);
                out.push('}');
            } else {
                out.push_str("{}");
            }
        }
        // A Boolean, Number or String object is written as its primitive.
        JsValue::Other(_) if crate::js_payload::wrapped(value).is_some_and(|inner| !crate::js_payload::is_bigint(&inner)) => {
            write(out, &crate::js_payload::wrapped(value).expect("a wrapper"), indent, depth)
        }
        // A Map, a Set, an Error or a RegExp has no properties of its own to write.
        JsValue::Other(_) => out.push_str("{}"),
    }
}

/// `JSON.stringify(value, null, indent)` (`indent` 1 to 10 spaces). `None` where JavaScript gives
/// `undefined` (the value itself is `undefined`).
pub fn stringify_pretty(value: &JsValue, indent: usize) -> Option<String> {
    if value.is_undefined() {
        return None;
    }
    let mut out = String::new();
    write(&mut out, value, indent, 0);
    Some(out)
}

/// `JSON.stringify(value)` (no indent). `None` where JavaScript gives `undefined`.
pub fn stringify(value: &JsValue) -> Option<String> {
    if value.is_undefined() {
        return None;
    }
    let mut out = String::new();
    write_compact(&mut out, value);
    Some(out)
}

fn write_compact(out: &mut String, value: &JsValue) {
    match value {
        JsValue::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i != 0 {
                    out.push(',');
                }
                write_compact(out, item);
            }
            out.push(']');
        }
        JsValue::Object(object) => {
            out.push('{');
            for (i, (key, item)) in object.iter().filter(|(_, item)| !item.is_undefined()).enumerate() {
                if i != 0 {
                    out.push(',');
                }
                out.push_str(&json_string(key));
                out.push(':');
                write_compact(out, item);
            }
            out.push('}');
        }
        // Scalars are written as the indented form writes them.
        other => write(out, other, 0, 0),
    }
}

/// A plain JSON value (no bridge tags) as the JavaScript value `JSON.parse` would have made of its
/// text: every number a double, an object's index keys first.
fn from_plain(value: &serde_json::Value) -> JsValue {
    use serde_json::Value;
    match value {
        Value::Null => JsValue::Null,
        Value::Bool(b) => JsValue::Bool(*b),
        Value::Number(n) => JsValue::Number(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => JsValue::String(s.clone()),
        Value::Array(items) => JsValue::Array(items.iter().map(from_plain).collect()),
        Value::Object(map) => JsValue::Object(map.iter().map(|(key, item)| (key.clone(), from_plain(item))).collect()),
    }
}

/// `JSON.stringify(value)` of a plain JSON value: numbers as JavaScript writes its doubles (`1`
/// where serde_json writes an `f64` 1 as `1.0`, `0.000005` where it writes `5e-6`), whatever kind
/// serde_json holds them as. For a file, a request body or a log line made of a `serde_json::Value`.
pub fn stringify_value(value: &serde_json::Value) -> String {
    stringify(&from_plain(value)).unwrap_or_default()
}

/// `JSON.stringify(value, null, indent)` of a plain JSON value (`indent` 1 to 10 spaces).
pub fn stringify_value_pretty(value: &serde_json::Value, indent: usize) -> String {
    stringify_pretty(&from_plain(value), indent).unwrap_or_default()
}

/// Whether `text` is what `JSON.stringify(value, null, indent)` (`indent` 0: no indent) writes of
/// the value it reads as: for tests of files and request bodies whose golden holds the parsed value.
/// Comparing parsed values loses a number's text (`5e-6` and `0.000005` read as the same double);
/// a text that passes this and reads as the golden's value is the original's text.
pub fn is_stringify_text(text: &str, indent: usize) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return false;
    };
    text == if indent == 0 { stringify_value(&value) } else { stringify_value_pretty(&value, indent) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{golden, wire_text};

    #[test]
    fn dates_are_written_as_iso_text() {
        assert_eq!(date_to_iso_string(0.0).unwrap(), "1970-01-01T00:00:00.000Z");
        assert_eq!(date_to_iso_string(1734048000123.0).unwrap(), "2024-12-13T00:00:00.123Z");
        assert_eq!(date_to_iso_string(-1.0).unwrap(), "1969-12-31T23:59:59.999Z");
        assert_eq!(date_to_iso_string(951782400000.0).unwrap(), "2000-02-29T00:00:00.000Z");
        assert_eq!(date_to_iso_string(253402300800000.0).unwrap(), "+010000-01-01T00:00:00.000Z");
        assert_eq!(date_to_iso_string(-62198755200000.0).unwrap(), "-000001-01-01T00:00:00.000Z");
        assert_eq!(date_to_iso_string(f64::NAN), None);
        assert_eq!(date_to_iso_string(8.64e15 + 1.0), None);
    }

    /// A plain value whose numbers serde_json holds as doubles, written as Node writes the same
    /// object (`node -e "console.log(JSON.stringify({b:[1,null,-0,0.5],'2':'x',a:{c:1e21,d:5e-7,e:' q\"'},g:[]}))"`).
    #[test]
    fn a_plain_value_is_written_with_javascripts_numbers() {
        let value = serde_json::json!({ "b": [1.0, null, -0.0, 0.5], "2": "x", "a": { "c": 1e21, "d": 5e-7, "e": "\u{2028}q\"" }, "g": [] });
        assert_eq!(serde_json::to_string(&value).unwrap(), "{\"b\":[1.0,null,-0.0,0.5],\"2\":\"x\",\"a\":{\"c\":1e+21,\"d\":5e-7,\"e\":\"\u{2028}q\\\"\"},\"g\":[]}");
        assert_eq!(stringify_value(&value), "{\"2\":\"x\",\"b\":[1,null,0,0.5],\"a\":{\"c\":1e+21,\"d\":5e-7,\"e\":\"\u{2028}q\\\"\"},\"g\":[]}");
        assert_eq!(
            stringify_value_pretty(&value, 2),
            "{\n  \"2\": \"x\",\n  \"b\": [\n    1,\n    null,\n    0,\n    0.5\n  ],\n  \"a\": {\n    \"c\": 1e+21,\n    \"d\": 5e-7,\n    \"e\": \"\u{2028}q\\\"\"\n  },\n  \"g\": []\n}"
        );
        let mut object = JsObject::new();
        object.set("u", JsValue::Undefined);
        object.set("n", JsValue::Array(vec![JsValue::Undefined, JsValue::Number(f64::NAN)]));
        assert_eq!(stringify(&JsValue::Object(object)).as_deref(), Some("{\"n\":[null,null]}"));
        assert_eq!(stringify(&JsValue::Undefined), None);
        assert!(is_stringify_text(&stringify_value(&value), 0) && is_stringify_text(&stringify_value_pretty(&value, 2), 2));
        assert!(!is_stringify_text(&serde_json::to_string(&value).unwrap(), 0));
        assert!(!is_stringify_text(r#"{"a":5e-6}"#, 0) && is_stringify_text(r#"{"a":0.000005}"#, 0));
        assert!(!is_stringify_text(r#"{"a":1}"#, 2) && !is_stringify_text("{", 0));
    }

    /// js_json.json.gz (tests/golden/js_json.golden.ts): texts through `JSON.parse`, each with what it
    /// gave (in the bridge's form, and written again with `JSON.stringify(value, null, 2)`) or its
    /// error's message; and values through `JSON.stringify(value, null, 2)`.
    #[test]
    fn js_json_golden() {
        let golden = golden("js_json.json.gz");
        let parses = golden["parse"].as_array().unwrap();
        assert!(parses.len() > 300);
        let mut wrong = Vec::new();
        for case in parses {
            let text = case["text"].as_str().unwrap();
            let expected = match case.get("error") {
                Some(error) => format!("error: {}", error.as_str().unwrap()),
                None => format!("{}\n{}", wire_text(&case["value"]), case["pretty"].as_str().unwrap()),
            };
            // (The value as text: the keys' order too.)
            let got = match parse(text) {
                Ok(value) => format!("{}\n{}", serde_json::to_string(&value.to_wire()).unwrap(), stringify_pretty(&value, 2).unwrap()),
                Err(message) => format!("error: {message}"),
            };
            if got != expected {
                wrong.push(format!("{text:?}\n   port: {got}\n   original: {expected}"));
            }
        }
        assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), parses.len(), wrong.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
        let writes = golden["stringify"].as_array().unwrap();
        assert!(writes.len() > 40);
        for case in writes {
            let value = JsValue::from_wire(&case["value"]);
            assert_eq!(stringify_pretty(&value, 2), case["pretty"].as_str().map(str::to_owned), "{}", case["value"]);
        }
    }
}
