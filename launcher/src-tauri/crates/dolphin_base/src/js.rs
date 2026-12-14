//! JavaScript's own behaviour where the TypeScript's results depend on it (PORTING.md, "Rules of the
//! port"): `String(number)`, `Number(string)`, `trim()`, `Date.parse`, `toISOString()`, `Math.round`.
//!
//! TODO(port): use ppo_common's equivalents once that crate has them (see PORT_NOTES.md, "Needs from
//! others"); these are this crate's own copies until then.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// ECMAScript's WhiteSpace and LineTerminator: what `trim()` removes and `\s` matches. Not Rust's
/// `char::is_whitespace` (which has U+0085 and lacks U+FEFF).
pub fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\u{0009}' | '\u{000A}' | '\u{000B}' | '\u{000C}' | '\u{000D}' | '\u{0020}' | '\u{00A0}' | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}'
    )
}

/// `String.prototype.trim`.
pub fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

/// `String(x)` of a number (ECMAScript Number::toString, radix 10).
pub fn number_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if x < 0.0 {
        return format!("-{}", number_to_string(-x));
    }
    // The shortest digits that read back as x, and the exponent: d.ddd e E.
    let sci = format!("{x:e}");
    let (mantissa, exponent) = sci.split_once('e').expect("an exponent");
    let mut digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let n = exponent.parse::<i32>().expect("a number") + 1;
    if k == 17 {
        // Seventeen digits: the double's value rounded to them. JavaScript rounds a value exactly
        // half way to the even digit; Rust's shortest form rounds it up.
        let exact = format!("{x:.800e}");
        let exact: Vec<u8> = exact.split_once('e').expect("an exponent").0.bytes().filter(|c| *c != b'.').collect();
        let half = exact[17] == b'5' && exact[18..].iter().all(|c| *c == b'0');
        if half {
            let even = (exact[16] - b'0') % 2 == 0;
            let last = if even { exact[16] } else { exact[16] + 1 };
            if last <= b'9' {
                digits = format!("{}{}", String::from_utf8_lossy(&exact[..16]), last as char);
            }
        }
    }
    if k <= n && n <= 21 {
        return format!("{digits}{}", "0".repeat((n - k) as usize));
    }
    if 0 < n && n <= 21 {
        return format!("{}.{}", &digits[..n as usize], &digits[n as usize..]);
    }
    if -6 < n && n <= 0 {
        return format!("0.{}{digits}", "0".repeat((-n) as usize));
    }
    let e = n - 1;
    let sign = if e < 0 { '-' } else { '+' };
    if k == 1 {
        format!("{digits}e{sign}{}", e.abs())
    } else {
        format!("{}.{}e{sign}{}", &digits[..1], &digits[1..], e.abs())
    }
}

/// `Number(text)` (ECMAScript StringToNumber).
pub fn string_to_number(text: &str) -> f64 {
    let s = js_trim(text);
    if s.is_empty() {
        return 0.0;
    }
    let radix = |prefix: &str| -> Option<u32> {
        match prefix {
            "0x" | "0X" => Some(16),
            "0o" | "0O" => Some(8),
            "0b" | "0B" => Some(2),
            _ => None,
        }
    };
    if s.len() > 2 && s.is_char_boundary(2) {
        if let Some(radix) = radix(&s[..2]) {
            let mut value = 0f64;
            for c in s[2..].chars() {
                match c.to_digit(radix) {
                    Some(d) => value = value * radix as f64 + d as f64,
                    None => return f64::NAN,
                }
            }
            if radix == 16 {
                // (Correctly rounded for what fits a u128; the sum above is for longer ones.)
                if let Ok(exact) = u128::from_str_radix(&s[2..], 16) {
                    return exact as f64;
                }
            }
            return value;
        }
    }
    let (negative, rest) = match s.as_bytes()[0] {
        b'+' => (false, &s[1..]),
        b'-' => (true, &s[1..]),
        _ => (false, s),
    };
    if rest == "Infinity" {
        return if negative { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    // StrUnsignedDecimalLiteral: digits [. [digits]] [exponent] | . digits [exponent]
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let int = &rest[..i];
    let mut frac = "";
    if i < bytes.len() && bytes[i] == b'.' {
        let start = i + 1;
        i = start;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        frac = &rest[start..i];
    }
    if int.is_empty() && frac.is_empty() {
        return f64::NAN;
    }
    let mut exp = "0";
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let start = i + 1;
        i = start;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let digits = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == digits {
            return f64::NAN;
        }
        exp = &rest[start..i];
    }
    if i != bytes.len() {
        return f64::NAN;
    }
    let exp = exp.strip_prefix('+').unwrap_or(exp);
    let value = format!("{}.{}e{exp}", if int.is_empty() { "0" } else { int }, if frac.is_empty() { "0" } else { frac })
        .parse::<f64>()
        .unwrap_or(f64::NAN);
    if negative {
        -value
    } else {
        value
    }
}

/// `Math.round`: halves go up, also for negatives (-2.5 is -2).
pub fn math_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let floor = x.floor();
    if x - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/// `Number.isInteger`.
pub fn is_integer(x: f64) -> bool {
    x.is_finite() && x.trunc() == x
}

/// `Date.now()`.
pub fn date_now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// `new Date(ms).toISOString()` (years 0000 to 9999).
pub fn to_iso_string(ms: i64) -> String {
    match chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms) {
        Some(date) => date.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
        None => "Invalid Date".into(),
    }
}

/// `Date.parse(text)` for ECMAScript's date-time string format (what `toISOString` and the game
/// write: `YYYY-MM-DDTHH:mm:ss.sssZ`, with its shorter forms and `±HH:mm` offsets). NaN for anything
/// else. A form without `Z` or an offset is UTC when it is a date only and local time otherwise.
///
/// V8 also reads other spellings ("Oct 12 2026", "2026-10-12 10:00", "2026-1-1") with its own older
/// parser; of those only a lower-case `t` / `z` and an offset without its colon are read here, the
/// rest are NaN (PORT_NOTES.md).
pub fn date_parse(text: &str) -> f64 {
    fn digits(b: &[u8], at: &mut usize, count: usize) -> Option<i64> {
        if *at + count > b.len() || !b[*at..*at + count].iter().all(u8::is_ascii_digit) {
            return None;
        }
        let value = b[*at..*at + count].iter().fold(0i64, |a, d| a * 10 + (d - b'0') as i64);
        *at += count;
        Some(value)
    }
    fn parse(b: &[u8]) -> Option<f64> {
        let mut at = 0;
        let year = if !b.is_empty() && (b[0] == b'+' || b[0] == b'-') {
            let negative = b[0] == b'-';
            at = 1;
            let y = digits(b, &mut at, 6)?;
            if negative && y == 0 {
                return None;
            }
            if negative {
                -y
            } else {
                y
            }
        } else {
            digits(b, &mut at, 4)?
        };
        let (mut month, mut day) = (1, 1);
        if at < b.len() && b[at] == b'-' {
            at += 1;
            month = digits(b, &mut at, 2)?;
            if at < b.len() && b[at] == b'-' {
                at += 1;
                day = digits(b, &mut at, 2)?;
            }
        }
        let (mut hour, mut minute, mut second, mut milli) = (0, 0, 0, 0);
        let mut has_time = false;
        if at < b.len() && (b[at] == b'T' || b[at] == b't') {
            at += 1;
            has_time = true;
            hour = digits(b, &mut at, 2)?;
            if at >= b.len() || b[at] != b':' {
                return None;
            }
            at += 1;
            minute = digits(b, &mut at, 2)?;
            if at < b.len() && b[at] == b':' {
                at += 1;
                second = digits(b, &mut at, 2)?;
                if at < b.len() && b[at] == b'.' {
                    at += 1;
                    let start = at;
                    while at < b.len() && b[at].is_ascii_digit() {
                        at += 1;
                    }
                    if at == start {
                        return None;
                    }
                    // Milliseconds: the first three digits, the rest dropped.
                    let mut scale = 100;
                    for d in b[start..at].iter().take(3) {
                        milli += (d - b'0') as i64 * scale;
                        scale /= 10;
                    }
                }
            }
        }
        let mut offset_minutes: Option<i64> = None;
        if at < b.len() && (b[at] == b'Z' || b[at] == b'z') {
            at += 1;
            offset_minutes = Some(0);
        } else if has_time && at < b.len() && (b[at] == b'+' || b[at] == b'-') {
            let negative = b[at] == b'-';
            at += 1;
            let h = digits(b, &mut at, 2)?;
            // (`+02:00`; V8 also reads `+0200`.)
            if at < b.len() && b[at] == b':' {
                at += 1;
            }
            let m = digits(b, &mut at, 2)?;
            if h > 23 || m > 59 {
                return None;
            }
            offset_minutes = Some(if negative { -(h * 60 + m) } else { h * 60 + m });
        }
        if at != b.len() {
            return None;
        }
        let hour_ok = hour < 24 || (hour == 24 && minute == 0 && second == 0 && milli == 0);
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) || !hour_ok || minute > 59 || second > 59 {
            return None;
        }
        // Days from the civil date (the month's length is not checked, as in V8: 02-31 is March 3).
        let days = days_from_civil(year, month, day);
        let wall = days * 86_400_000 + hour * 3_600_000 + minute * 60_000 + second * 1000 + milli;
        let ms = match offset_minutes {
            Some(offset) => wall - offset * 60_000,
            None if !has_time => wall,
            None => {
                use chrono::TimeZone;
                let naive = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(wall)?.naive_utc();
                match chrono::Local.from_local_datetime(&naive) {
                    chrono::LocalResult::Single(t) => t.timestamp_millis(),
                    chrono::LocalResult::Ambiguous(first, _) => first.timestamp_millis(),
                    chrono::LocalResult::None => return None,
                }
            }
        };
        if ms.abs() > 8_640_000_000_000_000 {
            return None;
        }
        Some(ms as f64)
    }
    parse(text.as_bytes()).unwrap_or(f64::NAN)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A JavaScript number in JSON, written as `JSON.stringify` writes it: a whole number without a
/// fraction (`5`, where serde_json writes an `f64` as `5.0`), every other one with JavaScript's
/// digits. NaN and the infinities are `null`.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct JsNumber(pub f64);

impl JsNumber {
    pub fn get(self) -> f64 {
        self.0
    }
}

impl From<f64> for JsNumber {
    fn from(x: f64) -> Self {
        Self(x)
    }
}

impl From<i32> for JsNumber {
    fn from(x: i32) -> Self {
        Self(x as f64)
    }
}

impl From<i64> for JsNumber {
    fn from(x: i64) -> Self {
        Self(x as f64)
    }
}

impl From<u32> for JsNumber {
    fn from(x: u32) -> Self {
        Self(x as f64)
    }
}

impl Serialize for JsNumber {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let x = self.0;
        if !x.is_finite() {
            serializer.serialize_unit()
        } else if x.trunc() == x && x.abs() <= 9.007_199_254_740_992e15 {
            serializer.serialize_i64(x as i64)
        } else {
            // serde_json writes a few doubles another way than JavaScript does (0.000005 as `5e-6`,
            // 1e21 as `1e21`): those are written with JavaScript's text. (Only serde_json's own
            // serializers know such a raw number; they are all the launcher's JSON goes through.)
            let js = number_to_string(x);
            match serde_json::to_string(&x) {
                Ok(rust) if rust == js => serializer.serialize_f64(x),
                _ => match serde_json::value::RawValue::from_string(js) {
                    Ok(raw) => raw.serialize(serializer),
                    Err(_) => serializer.serialize_f64(x),
                },
            }
        }
    }
}

impl<'de> Deserialize<'de> for JsNumber {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        f64::deserialize(deserializer).map(JsNumber)
    }
}

/// `JSON.stringify(value)`: serde_json's compact form is the same text for the values this crate
/// writes (strings escaped alike, keys in the order written).
pub fn json_stringify<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).expect("a value that serializes")
}

/// `JSON.stringify(value, null, indent)` with `indent` spaces.
pub fn json_stringify_pretty<T: Serialize>(value: &T, indent: usize) -> String {
    let spaces = " ".repeat(indent);
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(spaces.as_bytes());
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    value.serialize(&mut serializer).expect("a value that serializes");
    String::from_utf8(out).expect("JSON is UTF-8")
}

/// How JavaScript's default `sort()` orders two strings: by UTF-16 code units.
pub fn cmp_utf16(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// `JSON.stringify(value, null, indent)` of parsed JSON (`JSON.parse`'s value written again): the
/// keys in their order, the numbers as JavaScript writes its doubles (`1`, not `1.0`).
pub fn json_stringify_value_pretty(value: &serde_json::Value, indent: usize) -> String {
    let mut out = String::new();
    write_value(value, indent, 0, &mut out);
    out
}

/// `JSON.stringify(value)` of parsed JSON.
pub fn json_stringify_value(value: &serde_json::Value) -> String {
    let mut out = String::new();
    write_value(value, 0, 0, &mut out);
    out
}

fn write_value(value: &serde_json::Value, indent: usize, depth: usize, out: &mut String) {
    use serde_json::Value;
    let newline = |out: &mut String, depth: usize| {
        if indent > 0 {
            out.push('\n');
            out.push_str(&" ".repeat(indent * depth));
        }
    };
    match value {
        Value::Number(n) => {
            let x = n.as_f64().unwrap_or(f64::NAN);
            out.push_str(&if x.is_finite() { number_to_string(x) } else { "null".to_string() });
        }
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
                write_value(item, indent, depth + 1, out);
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
                out.push_str(&serde_json::to_string(key).expect("a string"));
                out.push(':');
                if indent > 0 {
                    out.push(' ');
                }
                write_value(item, indent, depth + 1, out);
            }
            newline(out, depth);
            out.push('}');
        }
        other => out.push_str(&serde_json::to_string(other).expect("a JSON value")),
    }
}

/// `x.toString(16)`, as V8 writes it (DoubleToRadixCString): the double's own hexadecimal digits,
/// whole and fraction ("f800000", "ff.c", "-0.8"). (Only base 16, which game_data.ts uses: in a
/// base that is not a power of two V8's digits past 2^53 are neither the number's nor zeros.)
pub fn number_to_string_hex(x: f64) -> String {
    if !x.is_finite() {
        return number_to_string(x);
    }
    if x == 0.0 {
        return "0".to_string();
    }
    const CHARS: &[u8] = b"0123456789abcdef";
    let radix = 16.0;
    let negative = x < 0.0;
    let value = x.abs();
    let mut integer = value.floor();
    let mut fraction = value - integer;
    let next = f64::from_bits(value.to_bits() + 1);
    let mut delta = (0.5 * (next - value)).max(f64::from_bits(1));
    let mut fraction_digits: Vec<u8> = Vec::new();
    if fraction >= delta {
        loop {
            fraction *= radix;
            delta *= radix;
            let digit = fraction as u32;
            fraction_digits.push(digit as u8);
            fraction -= digit as f64;
            if (fraction > 0.5 || (fraction == 0.5 && digit & 1 == 1)) && fraction + delta > 1.0 {
                // Round up, carrying into the digits before.
                loop {
                    match fraction_digits.pop() {
                        None => {
                            integer += 1.0;
                            break;
                        }
                        Some(last) => {
                            if last + 1 < 16 {
                                fraction_digits.push(last + 1);
                                break;
                            }
                        }
                    }
                }
                break;
            }
            if fraction < delta {
                break;
            }
        }
    }
    // (Dividing a double by 16 is exact, so these are the integer's own digits at any size.)
    let mut integer_digits: Vec<u8> = Vec::new();
    loop {
        let remainder = integer % radix;
        integer_digits.push(remainder as u8);
        integer = (integer - remainder) / radix;
        if integer <= 0.0 {
            break;
        }
    }
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.extend(integer_digits.iter().rev().map(|d| CHARS[*d as usize] as char));
    if !fraction_digits.is_empty() {
        out.push('.');
        out.extend(fraction_digits.iter().map(|d| CHARS[*d as usize] as char));
    }
    out
}
