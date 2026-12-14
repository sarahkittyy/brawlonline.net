//! JavaScript's own behaviour where Rust's differs and the launcher's results depend on it: strings
//! are UTF-16 (`length`, `slice`, default `sort()`), `trim()` has its own idea of white space,
//! numbers print their own way. Not a file of the TypeScript: what its ports share.

use std::cmp::Ordering;
use std::time::Duration;

/// `s.length`: UTF-16 code units.
pub fn length(s: &str) -> usize {
    s.encode_utf16().count()
}

/// `s.slice(start, end)` by UTF-16 code units (negative indexes count from the end; `None` = to the
/// end). A surrogate pair cut in half becomes U+FFFD, since a Rust string cannot hold half of one.
pub fn slice(s: &str, start: i64, end: Option<i64>) -> String {
    let units: Vec<u16> = s.encode_utf16().collect();
    let len = units.len() as i64;
    let clamp = |i: i64| if i < 0 { (len + i).max(0) } else { i.min(len) } as usize;
    let from = clamp(start);
    let to = clamp(end.unwrap_or(len));
    if from >= to {
        return String::new();
    }
    String::from_utf16_lossy(&units[from..to])
}

/// What `\s` and `String.prototype.trim` take as white space: WhiteSpace and LineTerminator of the
/// language (Unicode's Space_Separator, tab, VT, FF, NBSP, the BOM, LF, CR, LS, PS). Unlike Rust's
/// `char::is_whitespace` it has U+FEFF and has not U+0085.
pub fn is_white_space(c: char) -> bool {
    matches!(
        c,
        '\u{0009}'..='\u{000D}'
            | '\u{0020}'
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

/// `s.trim()`.
pub fn trim(s: &str) -> &str {
    s.trim_matches(is_white_space)
}

/// `s.trimStart()`.
pub fn trim_start(s: &str) -> &str {
    s.trim_start_matches(is_white_space)
}

/// `s.trimEnd()`.
pub fn trim_end(s: &str) -> &str {
    s.trim_end_matches(is_white_space)
}

/// The order of `a < b` on strings and of `sort()` without a function: by UTF-16 code units (so
/// U+FF5E sorts before U+1F600, whose first unit is 0xD83D; Rust's `str` order has them the other way).
pub fn compare(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// The delay Node gives `setTimeout(f, ms)`: whole milliseconds, and 1 ms for anything outside
/// 1..=2^31-1 (0, negatives, NaN, too long).
pub fn timeout_duration(ms: f64) -> Duration {
    if ms >= 1.0 && ms <= 2_147_483_647.0 {
        Duration::from_millis(ms.trunc() as u64)
    } else {
        Duration::from_millis(1)
    }
}

/// `Date.now()`: milliseconds since 1970.
pub fn date_now() -> f64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(since) => since.as_millis() as f64,
        Err(before) => -(before.duration().as_millis() as f64),
    }
}

/// `String(n)` / `${n}` of a number.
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
    // The shortest digits that read back as the same double: Rust's `{:e}`, but for a tie.
    let exp_form = format!("{:e}", n.abs());
    let (mantissa, exponent) = exp_form.split_once('e').expect("an exponent");
    let mut digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    if let Some(lower) = tie_to_even(n.abs(), &digits, exponent) {
        digits = lower;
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

/// Where a double lies exactly half way between two shortest candidates that both read back as it,
/// V8 takes the one with an even last digit (bignum-dtoa.cc, "round to even") and Rust the higher:
/// 188.787384033203125 is "188.78738403320312" in JavaScript and 188.78738403320313 in Rust. This
/// answers the lower candidate's digits where JavaScript takes it. (Most such doubles were
/// single-precision values, or have few bits.)
fn tie_to_even(x: f64, digits: &str, exponent: &str) -> Option<String> {
    let k = digits.len();
    // Three digits more than Rust kept: a tie reads d1..dk-or-one-less, 5, 0, 0.
    let more = format!("{:.*e}", k + 2, x);
    let more: Vec<u8> = more.split_once('e')?.0.bytes().filter(|b| *b != b'.').collect();
    if more.len() != k + 3 || more[k] != b'5' || more[k + 1] != b'0' || more[k + 2] != b'0' || more[..k] == *digits.as_bytes() {
        return None;
    }
    let lower = &more[..k];
    if (lower[k - 1] - b'0') % 2 != 0 {
        return None;
    }
    // Exactly half way: the double's whole expansion ends with that 5 (it has at most 767 digits).
    let exact = format!("{x:.800e}");
    let exact = exact.split_once('e')?.0.as_bytes();
    if exact[k + 2..].iter().any(|b| *b != b'0') {
        return None;
    }
    // And the lower candidate is the same double (V8: both are inside the rounding interval).
    let lower = std::str::from_utf8(lower).ok()?;
    let reads_back = format!("{}.{}e{exponent}", &lower[..1], &lower[1..]).parse::<f64>() == Ok(x);
    reads_back.then(|| lower.to_string())
}

/// `n.toFixed(digits)`: the exact value rounded to `digits` decimals, halves away from zero
/// (Rust's `{:.N}` rounds halves to even: 0.5 is "0", 2.5 is "2"). `digits` up to 100.
pub fn to_fixed(n: f64, digits: usize) -> String {
    if !n.is_finite() || n.abs() >= 1e21 {
        return number_to_string(n);
    }
    let negative = n < 0.0 || (n == 0.0 && n.is_sign_negative());
    let x = n.abs();
    // The value's exact decimal expansion (a double has at most 1074 decimals).
    let exact = format!("{x:.1080}");
    let (int_part, frac_part) = exact.split_once('.').expect("a decimal point");
    let mut kept: Vec<u8> = int_part.bytes().chain(frac_part.bytes().take(digits)).map(|b| b - b'0').collect();
    let round_up = frac_part.as_bytes()[digits] >= b'5';
    if round_up {
        let mut i = kept.len();
        loop {
            if i == 0 {
                kept.insert(0, 1);
                break;
            }
            i -= 1;
            if kept[i] == 9 {
                kept[i] = 0;
            } else {
                kept[i] += 1;
                break;
            }
        }
    }
    let int_len = kept.len() - digits;
    let mut out = String::new();
    // -0 and values that round to zero: (-0.0001).toFixed(2) is "-0.00", (-0).toFixed(2) is "0.00".
    if negative && n != 0.0 {
        out.push('-');
    }
    out.extend(kept[..int_len].iter().map(|d| (b'0' + d) as char));
    if digits > 0 {
        out.push('.');
        out.extend(kept[int_len..].iter().map(|d| (b'0' + d) as char));
    }
    out
}

/// `Math.round(n)`: halves go up (towards +Infinity), also for negatives: -2.5 is -2.
pub fn math_round(n: f64) -> f64 {
    if !n.is_finite() {
        return n;
    }
    let floor = n.floor();
    if n - floor >= 0.5 {
        // -0.5 rounds to -0, as in JavaScript.
        (floor + 1.0).copysign(n)
    } else {
        floor
    }
}

/// `Number(s)` of a string: white space trimmed, "" is 0, decimal with an optional exponent,
/// `0x`/`0o`/`0b` whole numbers, `Infinity`; anything else NaN.
pub fn string_to_number(s: &str) -> f64 {
    let t = trim(s);
    if t.is_empty() {
        return 0.0;
    }
    for (prefixes, radix) in [(["0x", "0X"], 16u32), (["0o", "0O"], 8), (["0b", "0B"], 2)] {
        if let Some(digits) = t.strip_prefix(prefixes[0]).or_else(|| t.strip_prefix(prefixes[1])) {
            if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
                return f64::NAN;
            }
            // Exact while it fits 128 bits (then rounded once, as JavaScript does); longer ones are
            // far past any number the launcher reads.
            return match u128::from_str_radix(digits, radix) {
                Ok(n) => n as f64,
                Err(_) => digits.chars().fold(0.0, |acc, c| acc * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0))),
            };
        }
    }
    let (negative, body) = match t.as_bytes()[0] {
        b'-' => (true, &t[1..]),
        b'+' => (false, &t[1..]),
        _ => (false, t),
    };
    let magnitude = if body == "Infinity" {
        f64::INFINITY
    } else {
        // StrDecimalLiteral: digits [. [digits]] [exponent] or . digits [exponent].
        let bytes = body.as_bytes();
        let mut i = 0;
        let mut int_digits = 0;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            int_digits += 1;
        }
        let mut frac_digits = 0;
        if i < bytes.len() && bytes[i] == b'.' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
                frac_digits += 1;
            }
        }
        if int_digits == 0 && frac_digits == 0 {
            return f64::NAN;
        }
        if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
            i += 1;
            if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                i += 1;
            }
            let mut exp_digits = 0;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
                exp_digits += 1;
            }
            if exp_digits == 0 {
                return f64::NAN;
            }
        }
        if i != bytes.len() {
            return f64::NAN;
        }
        match body.parse::<f64>() {
            Ok(n) => n,
            Err(_) => return f64::NAN,
        }
    };
    if negative {
        -magnitude
    } else {
        magnitude
    }
}

/// ToInt32: what a number is to `&`, `|`, `>>`: its whole part modulo 2^32, as a signed 32-bit value.
pub fn to_int32(n: f64) -> i32 {
    if !n.is_finite() {
        return 0;
    }
    let wrapped = n.trunc().rem_euclid(4_294_967_296.0);
    (wrapped as u32) as i32
}

/// ToUint32: what a number is to `>>>`.
pub fn to_uint32(n: f64) -> u32 {
    to_int32(n) as u32
}

/// `Number.isInteger(n)`.
pub fn is_integer(n: f64) -> bool {
    n.is_finite() && n.fract() == 0.0
}

/// `JSON.stringify(s)` of a string.
pub fn json_string(s: &str) -> String {
    serde_json::to_string(s).expect("a string is JSON")
}

// ---- From ppo-replays' copy: parseInt, the order of an object's keys, Math.hypot, sort with a
// comparator that answers numbers (NaN included). ----

/// `parseInt(text, 10)`: white space, a sign, then digits as far as they go; NaN without a digit.
pub fn parse_int_10(text: &str) -> f64 {
    let rest = trim_start(text);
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

// ---- From ppo-dolphin-base's copy ----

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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn strings_are_utf16() {
        assert_eq!(length("abc"), 3);
        assert_eq!(length("é😀"), 3);
        assert_eq!(slice("a😀b", 1, Some(3)), "😀");
        assert_eq!(slice("abcdef", -2, None), "ef");
        assert_eq!(slice("abcdef", 2, Some(-1)), "cde");
        assert_eq!(slice("abcdef", 4, Some(2)), "");
        assert_eq!(slice("abc", 0, Some(99)), "abc");
        assert_eq!(compare("\u{FF5E}", "😀"), Ordering::Greater);
        assert_eq!("\u{FF5E}".cmp("😀"), Ordering::Less);
        assert_eq!(compare("a", "ab"), Ordering::Less);
        assert_eq!(compare("B", "a"), Ordering::Less);
    }

    #[test]
    fn trim_takes_javascripts_white_space() {
        assert_eq!(trim(" \t\r\n\u{FEFF}\u{00A0}a b\u{3000}\u{2028}"), "a b");
        assert_eq!(trim("\u{0085}a\u{0085}"), "\u{0085}a\u{0085}");
        assert_eq!(trim("\u{200B}a"), "\u{200B}a");
        assert_eq!(trim_start("  a  "), "a  ");
        assert_eq!(trim_end("  a  "), "  a");
    }

    #[test]
    fn timeouts_are_nodes() {
        assert_eq!(timeout_duration(0.0), Duration::from_millis(1));
        assert_eq!(timeout_duration(-5.0), Duration::from_millis(1));
        assert_eq!(timeout_duration(f64::NAN), Duration::from_millis(1));
        assert_eq!(timeout_duration(200.0), Duration::from_millis(200));
        assert_eq!(timeout_duration(1.9), Duration::from_millis(1));
        assert_eq!(timeout_duration(3e9), Duration::from_millis(1));
    }

    /// tests/golden/js.json, made by js.golden.ts from JavaScript itself.
    #[test]
    fn golden_js() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/js.json")).unwrap();
        let bits = |v: &Value| f64::from_bits(u64::from_str_radix(v.as_str().unwrap(), 16).unwrap());
        let mut count = 0;
        for case in golden["numberToString"].as_array().unwrap() {
            assert_eq!(number_to_string(bits(&case["bits"])), case["text"].as_str().unwrap(), "{case}");
            count += 1;
        }
        for case in golden["toFixed"].as_array().unwrap() {
            let digits = case["digits"].as_u64().unwrap() as usize;
            assert_eq!(to_fixed(bits(&case["bits"]), digits), case["text"].as_str().unwrap(), "{case}");
            count += 1;
        }
        for case in golden["round"].as_array().unwrap() {
            let rounded = math_round(bits(&case["bits"]));
            assert_eq!(format!("{:016x}", rounded.to_bits()), case["rounded"].as_str().unwrap(), "{case}");
            count += 1;
        }
        for case in golden["strings"].as_array().unwrap() {
            let s = case["s"].as_str().unwrap();
            assert_eq!(length(s) as u64, case["length"].as_u64().unwrap(), "{case}");
            assert_eq!(trim(s), case["trim"].as_str().unwrap(), "{case}");
            assert_eq!(s.to_lowercase(), case["lower"].as_str().unwrap(), "{case}");
            assert_eq!(s.to_uppercase(), case["upper"].as_str().unwrap(), "{case}");
            assert_eq!(json_string(s), case["json"].as_str().unwrap(), "{case}");
            assert_eq!(slice(s, 1, Some(-1)), case["slice"].as_str().unwrap(), "{case}");
            count += 1;
        }
        for case in golden["stringToNumber"].as_array().unwrap() {
            let n = string_to_number(case["s"].as_str().unwrap());
            assert_eq!(format!("{:016x}", n.to_bits()), case["bits"].as_str().unwrap(), "{case}");
            count += 1;
        }
        for case in golden["toInt32"].as_array().unwrap() {
            let n = bits(&case["bits"]);
            assert_eq!(i64::from(to_int32(n)), case["int32"].as_i64().unwrap(), "{case}");
            assert_eq!(u64::from(to_uint32(n)), case["uint32"].as_u64().unwrap(), "{case}");
            assert_eq!(is_integer(n), case["isInteger"].as_bool().unwrap(), "{case}");
            count += 1;
        }
        let sorted: Vec<&str> = golden["sorted"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        let mut mine: Vec<&str> = golden["strings"].as_array().unwrap().iter().map(|c| c["s"].as_str().unwrap()).collect();
        mine.sort_by(|a, b| compare(a, b));
        assert_eq!(mine, sorted);
        assert!(count > 2000, "{count} cases");
    }

    /// tests/golden/js_numbers.txt.gz, made by js_numbers.golden.ts: `String(n)` of 150,000 doubles
    /// (any bits, decimals, single-precision values, halves, powers, subnormals, the edges of the
    /// exponent notation) and 30,000 `toFixed`.
    #[test]
    fn golden_js_numbers() {
        use std::io::Read;
        let mut text = String::new();
        flate2::read::GzDecoder::new(&include_bytes!("../tests/golden/js_numbers.txt.gz")[..]).read_to_string(&mut text).unwrap();
        let mut lines = text.lines();
        let heading: Vec<&str> = lines.next().unwrap().split(' ').collect();
        assert_eq!(&heading[..2], ["#", "String"]);
        let count: usize = heading[2].parse().unwrap();
        assert!(count >= 150_000);
        let mut sum = 0u64;
        let mut wrong = Vec::new();
        for _ in 0..count {
            let line = lines.next().unwrap();
            // The shortest text that reads back as the double is the double's text.
            let n: f64 = line.parse().unwrap();
            sum = sum.wrapping_add(n.to_bits());
            let mine = number_to_string(n);
            if mine != line {
                wrong.push(format!("{line} is {mine}"));
            }
        }
        assert_eq!(format!("{sum:016x}"), heading[3], "the doubles are the script's");
        assert!(wrong.is_empty(), "{} of {count} differ: {:?}", wrong.len(), &wrong[..wrong.len().min(10)]);

        let heading: Vec<&str> = lines.next().unwrap().split(' ').collect();
        assert_eq!(&heading[..2], ["#", "toFixed"]);
        let count: usize = heading[2].parse().unwrap();
        assert!(count >= 30_000);
        for _ in 0..count {
            let line = lines.next().unwrap();
            let parts: Vec<&str> = line.split(' ').collect();
            let n: f64 = parts[0].parse().unwrap();
            assert_eq!(to_fixed(n, parts[1].parse().unwrap()), parts[2], "{line}");
        }
        assert_eq!(lines.next(), None);
    }
}
