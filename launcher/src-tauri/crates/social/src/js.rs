//! JavaScript's own behaviour that this module's results depend on, beyond what `ppo_common::js`
//! has. Not a file of the TypeScript.
// TODO(port): use ppo_common::js::... once it has these (JSON.stringify of a value, Number(string),
// String(value), Date.parse, a string cut at a UTF-16 length).

use ppo_common::js::{is_white_space, number_to_string};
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

/// `Number(s)` of a string: white space trimmed, "" is 0, decimal with an optional sign and
/// exponent, `Infinity`, `0x`/`0o`/`0b` without a sign; NaN for anything else.
pub fn number(s: &str) -> f64 {
    let s = s.trim_matches(is_white_space);
    if s.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
        if let Some(digits) = s.strip_prefix(prefix) {
            if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
                return f64::NAN;
            }
            return digits.chars().fold(0.0, |n, c| n * radix as f64 + c.to_digit(radix).unwrap() as f64);
        }
    }
    let (sign, body) = match s.as_bytes()[0] {
        b'+' => (1.0, &s[1..]),
        b'-' => (-1.0, &s[1..]),
        _ => (1.0, s),
    };
    if body == "Infinity" {
        return sign * f64::INFINITY;
    }
    // StrUnsignedDecimalLiteral: digits [. digits?] [exponent] | . digits [exponent]
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(at) => (&body[..at], Some(&body[at + 1..])),
        None => (body, None),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = |t: &str| t.bytes().all(|c| c.is_ascii_digit());
    if !digits(whole) || !digits(fraction) || (whole.is_empty() && fraction.is_empty()) {
        return f64::NAN;
    }
    if let Some(exponent) = exponent {
        let e = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        if e.is_empty() || !digits(e) {
            return f64::NAN;
        }
    }
    sign * body.parse::<f64>().unwrap_or(f64::NAN)
}

/// `s.slice(0, units)` where a lone surrogate would matter: `None` when the cut falls inside a
/// surrogate pair (the TypeScript's string then ends in half a character, which the chat cleaner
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

/// `Date.parse(s)` for the date-time format of the language (`YYYY-MM-DDTHH:mm:ss.sssZ` and its
/// shorter forms, as V8 reads them), in ms; NaN for anything else. V8 goes on to try older formats
/// ("Dec 2, 2026 20:00"), which the server never writes: those are NaN here (PORT_NOTES.md).
pub fn date_parse(s: &str) -> f64 {
    parse_iso(s).unwrap_or(f64::NAN)
}

fn parse_iso(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut at = 0;
    let digits = |at: &mut usize, n: usize| -> Option<i64> {
        let part = b.get(*at..*at + n)?;
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        *at += n;
        Some(part.iter().fold(0, |v, d| v * 10 + (d - b'0') as i64))
    };
    let year = match b.first()? {
        sign @ (b'+' | b'-') => {
            at = 1;
            let y = digits(&mut at, 6)?;
            if *sign == b'-' {
                if y == 0 {
                    return None;
                }
                -y
            } else {
                y
            }
        }
        _ => digits(&mut at, 4)?,
    };
    let (mut month, mut day) = (1, 1);
    if b.get(at) == Some(&b'-') {
        at += 1;
        month = digits(&mut at, 2)?;
        if b.get(at) == Some(&b'-') {
            at += 1;
            day = digits(&mut at, 2)?;
        }
    }
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (mut hour, mut minute, mut second, mut ms) = (0, 0, 0, 0);
    let mut offset: Option<i64> = None;
    let has_time = b.get(at) == Some(&b'T');
    if has_time {
        at += 1;
        hour = digits(&mut at, 2)?;
        if b.get(at) != Some(&b':') {
            return None;
        }
        at += 1;
        minute = digits(&mut at, 2)?;
        if b.get(at) == Some(&b':') {
            at += 1;
            second = digits(&mut at, 2)?;
            if b.get(at) == Some(&b'.') {
                at += 1;
                let start = at;
                while b.get(at).is_some_and(u8::is_ascii_digit) {
                    at += 1;
                }
                if at == start {
                    return None;
                }
                // The first three digits count.
                let mut frac = s[start..at.min(start + 3)].to_string();
                while frac.len() < 3 {
                    frac.push('0');
                }
                ms = frac.parse().ok()?;
            }
        }
        if hour > 24 || minute > 59 || second > 59 || (hour == 24 && (minute, second, ms) != (0, 0, 0)) {
            return None;
        }
        match b.get(at) {
            Some(b'Z') => {
                at += 1;
                offset = Some(0);
            }
            Some(sign @ (b'+' | b'-')) => {
                at += 1;
                let h = digits(&mut at, 2)?;
                if b.get(at) == Some(&b':') {
                    at += 1;
                }
                let m = digits(&mut at, 2)?;
                if h > 23 || m > 59 {
                    return None;
                }
                let minutes = h * 60 + m;
                offset = Some(if *sign == b'-' { -minutes } else { minutes });
            }
            _ => {}
        }
    }
    if at != b.len() {
        return None;
    }
    // Days from 1970 to the first of the month (a day past the month's end runs into the next).
    let (y, m) = (year - (month <= 2) as i64, month);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let local = days * 86_400_000 + hour * 3_600_000 + minute * 60_000 + second * 1000 + ms;
    let time = match offset {
        Some(minutes) => local - minutes * 60_000,
        // A date alone is UTC; a date and time without a zone is the computer's time.
        None if !has_time => local,
        None => local - local_offset_ms(local)?,
    };
    ((time as f64).abs() <= 8.64e15).then_some(time as f64)
}

/// The computer's zone offset for a local wall-clock time (ms since 1970 as if it were UTC).
fn local_offset_ms(local: i64) -> Option<i64> {
    use chrono::{Local, NaiveDateTime, Offset, TimeZone};
    let naive: NaiveDateTime = chrono::DateTime::from_timestamp_millis(local)?.naive_utc();
    let offset = match Local.from_local_datetime(&naive) {
        chrono::LocalResult::Single(t) | chrono::LocalResult::Ambiguous(t, _) => t.offset().fix(),
        // A time the clocks skipped: the zone as it was before.
        chrono::LocalResult::None => Local.offset_from_utc_datetime(&naive).fix(),
    };
    Some(offset.local_minus_utc() as i64 * 1000)
}

/// `Date.now()`.
pub fn date_now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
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
