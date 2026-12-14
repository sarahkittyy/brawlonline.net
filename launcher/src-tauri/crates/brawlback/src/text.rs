//! JavaScript's text behaviour the original's ini and Qt.ini code depends on: `split(/\r?\n/)`,
//! the `/^\s*\[(.*)\]\s*$/` section header and `toLowerCase`.

use ppo_common::js;

/// `text.split(/\r?\n/)`.
pub fn split_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            let end = if i > start && bytes[i - 1] == b'\r' { i - 1 } else { i };
            lines.push(&text[start..end]);
            start = i + 1;
        }
    }
    lines.push(&text[start..]);
    lines
}

/// What `/^\s*\[(.*)\]\s*$/` captures of a line, or `None` when it does not match (`.` takes no line
/// terminator; `\s` is JavaScript's white space and line terminators, as `trim`).
pub fn section_header(line: &str) -> Option<&str> {
    let t = js::trim(line);
    if t.len() < 2 || !t.starts_with('[') || !t.ends_with(']') {
        return None;
    }
    let inner = &t[1..t.len() - 1];
    if inner.chars().any(|c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')) {
        return None;
    }
    Some(inner)
}

/// `/^\s*\[.*\]\s*$/.test(line)`.
pub fn is_section_header(line: &str) -> bool {
    section_header(line).is_some()
}

/// `text.toLowerCase()`.
pub fn lower(text: &str) -> String {
    text.to_lowercase()
}
