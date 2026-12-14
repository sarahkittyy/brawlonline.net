//! JavaScript's regular expression classes spelled for the `regex` crate, whose own `\s`, `\d`, `\w`
//! and `\b` follow Unicode's tables instead. Not a file of the TypeScript.

/// `\s`: ECMAScript's WhiteSpace and LineTerminator.
pub const S: &str = r"[\t\n\x0B\x0C\r \u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}]";
/// `\S`.
pub const NOT_S: &str = r"[^\t\n\x0B\x0C\r \u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}]";
/// `\d`.
pub const D: &str = "[0-9]";
/// `\w`.
pub const W: &str = "[0-9A-Za-z_]";
/// `.` without the `s` flag: anything but a line terminator.
pub const DOT: &str = r"[^\n\r\u{2028}\u{2029}]";
/// `[\s\S]`: any character.
pub const ANY: &str = r"(?s:.)";

/// `\s` for one character.
pub fn is_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0B' | '\x0C' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// `\w` for one character.
pub fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}
