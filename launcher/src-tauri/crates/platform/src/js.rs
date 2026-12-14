//! JavaScript's own conversions, where this crate's results depend on them (`parseInt`, `Number`,
//! `padEnd`). The shared ones are in `ppo_common::js`.

use ppo_common::js as common;

fn skip_white_space(s: &str) -> &str {
    s.trim_start_matches(common::is_white_space)
}

/// `parseInt(s, 10)`.
pub fn parse_int(s: &str) -> f64 {
    let s = skip_white_space(s);
    let (negative, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let digits: &str = &rest[..rest.bytes().take_while(u8::is_ascii_digit).count()];
    if digits.is_empty() {
        return f64::NAN;
    }
    // Rust reads a run of digits as the nearest double, as JavaScript does for radix 10.
    let n: f64 = digits.parse().unwrap_or(f64::NAN);
    if negative {
        -n
    } else {
        n
    }
}

/// The longest prefix of `s` that is a StrDecimalLiteral (no sign), in bytes.
fn decimal_prefix(s: &str) -> usize {
    let b = s.as_bytes();
    let mut i = 0;
    let int_digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
    i += int_digits;
    let mut frac_digits = 0;
    if b.get(i) == Some(&b'.') {
        frac_digits = b[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
        if int_digits == 0 && frac_digits == 0 {
            return 0;
        }
        i += 1 + frac_digits;
    }
    if int_digits == 0 && frac_digits == 0 {
        return 0;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let exp_digits = b[j..].iter().take_while(|c| c.is_ascii_digit()).count();
        if exp_digits > 0 {
            i = j + exp_digits;
        }
    }
    i
}

/// `parseFloat(s)`.
pub fn parse_float(s: &str) -> f64 {
    let s = skip_white_space(s);
    let (sign, rest) = match s.as_bytes().first() {
        Some(b'-') => (-1.0, &s[1..]),
        Some(b'+') => (1.0, &s[1..]),
        _ => (1.0, s),
    };
    if rest.starts_with("Infinity") {
        return sign * f64::INFINITY;
    }
    let len = decimal_prefix(rest);
    if len == 0 {
        return f64::NAN;
    }
    sign * rest[..len].parse::<f64>().unwrap_or(f64::NAN)
}

/// `Number(s)` for a string.
pub fn string_to_number(s: &str) -> f64 {
    let s = common::trim(s);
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
    let (sign, rest) = match s.as_bytes().first() {
        Some(b'-') => (-1.0, &s[1..]),
        Some(b'+') => (1.0, &s[1..]),
        _ => (1.0, s),
    };
    if rest == "Infinity" {
        return sign * f64::INFINITY;
    }
    if rest.is_empty() || decimal_prefix(rest) != rest.len() {
        return f64::NAN;
    }
    sign * rest.parse::<f64>().unwrap_or(f64::NAN)
}

/// `s.padEnd(length)`: lengths are UTF-16 code units.
pub fn pad_end(s: &str, length: usize) -> String {
    let have = common::length(s);
    let mut out = String::from(s);
    out.extend(std::iter::repeat_n(' ', length.saturating_sub(have)));
    out
}

/// `s.padStart(length)`.
pub fn pad_start(s: &str, length: usize) -> String {
    let have = common::length(s);
    let mut out: String = std::iter::repeat_n(' ', length.saturating_sub(have)).collect();
    out.push_str(s);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_as_javascript_does() {
        assert_eq!(parse_int("123"), 123.0);
        assert_eq!(parse_int("  -12px"), -12.0);
        assert_eq!(parse_int("+7.9"), 7.0);
        assert!(parse_int("").is_nan());
        assert!(parse_int("abc").is_nan());
        assert!(parse_int("-").is_nan());
        assert_eq!(parse_float("3.5e2x"), 350.0);
        assert_eq!(parse_float(".5"), 0.5);
        assert_eq!(parse_float("5."), 5.0);
        assert_eq!(parse_float("1e"), 1.0);
        assert_eq!(parse_float("-Infinityx"), f64::NEG_INFINITY);
        assert!(parse_float(".").is_nan());
        assert_eq!(string_to_number(""), 0.0);
        assert_eq!(string_to_number(" 42 "), 42.0);
        assert_eq!(string_to_number("0x1F"), 31.0);
        assert_eq!(string_to_number("1e3"), 1000.0);
        assert!(string_to_number("12px").is_nan());
        assert!(string_to_number("-0x1").is_nan());
        assert_eq!(pad_end("ab", 4), "ab  ");
        assert_eq!(pad_end("abcdef", 4), "abcdef");
        assert_eq!(pad_start("ab", 4), "  ab");
    }
}
