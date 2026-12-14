//! js-yaml 4's `load` (DEFAULT_SCHEMA) for feed files: block mappings and sequences (also the
//! compact `- key: value` form), flow collections, plain, quoted and block scalars, comments,
//! document markers, anchors and aliases, `!!str`; scalars typed as js-yaml types them (null,
//! booleans, integers in four bases, floats, timestamps as dates). A document js-yaml refuses is
//! refused here too, with this reader's own message (js-yaml's names the place and quotes the
//! lines: see PORT_NOTES.md, "Deviations"). Tags other than `!!str`, directives and merge keys are
//! not read.

use super::js_value::{JsObject, JsValue};
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

/// A refused document: `YAMLException`'s reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlError(pub String);

type R<T> = Result<T, YamlError>;

fn err<T>(message: impl Into<String>) -> R<T> {
    Err(YamlError(message.into()))
}

#[derive(Debug, Clone)]
struct Line {
    indent: usize,
    /// The line without its indentation (and without its line end).
    text: String,
}

fn non_printable(c: char) -> bool {
    matches!(c as u32, 0x00..=0x08 | 0x0B | 0x0C | 0x0E..=0x1F | 0x7F..=0x84 | 0x86..=0x9F | 0xFFFE | 0xFFFF)
}

/// `yaml.load(text)`.
pub fn load(text: &str) -> R<JsValue> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    if text.chars().any(non_printable) {
        return err("the stream contains non-printable characters");
    }
    if text.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r')) {
        return Ok(JsValue::Undefined);
    }
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<Line> = Vec::new();
    let mut started = false;
    let mut ended = false;
    // The pieces between line ends (none after the last line end).
    let mut pieces: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') {
        pieces.pop();
    }
    for raw in pieces {
        let trimmed_end = raw.trim_end_matches([' ', '\t']);
        if ended {
            if !trimmed_end.trim_start().is_empty() && !trimmed_end.trim_start().starts_with('#') {
                return err("expected a single document in the stream, but found more");
            }
            continue;
        }
        if trimmed_end == "---" || raw.starts_with("--- ") {
            if started || lines.iter().any(|l| !is_blank(&l.text)) {
                return err("expected a single document in the stream, but found more");
            }
            started = true;
            let rest = raw[3..].trim();
            if !rest.is_empty() {
                lines.push(Line { indent: 0, text: rest.to_string() });
            }
            continue;
        }
        if trimmed_end == "..." || raw.starts_with("... ") {
            ended = true;
            continue;
        }
        let indent = raw.chars().take_while(|c| *c == ' ').count();
        let rest = &raw[indent..];
        if rest.starts_with('\t') && !is_blank(rest) {
            return err("tab characters must not be used in indentation");
        }
        lines.push(Line { indent, text: rest.to_string() });
    }
    let mut parser = Parser { lines, pos: 0, anchors: HashMap::new() };
    parser.skip_blank();
    if parser.pos >= parser.lines.len() {
        return Ok(JsValue::Null);
    }
    let indent = parser.lines[parser.pos].indent;
    let value = parser.block(indent)?;
    parser.skip_blank();
    if parser.pos < parser.lines.len() {
        return err("end of the stream or a document separator is expected");
    }
    Ok(value)
}

fn is_blank(text: &str) -> bool {
    let t = text.trim_start_matches([' ', '\t']);
    t.is_empty() || t.starts_with('#')
}

struct Parser {
    lines: Vec<Line>,
    pos: usize,
    anchors: HashMap<String, JsValue>,
}

impl Parser {
    fn skip_blank(&mut self) {
        while self.pos < self.lines.len() && is_blank(&self.lines[self.pos].text) {
            self.pos += 1;
        }
    }

    /// The node whose first line is the current one, at `indent`.
    fn block(&mut self, indent: usize) -> R<JsValue> {
        let text = self.lines[self.pos].text.clone();
        if text == "-" || text.starts_with("- ") {
            return self.sequence(indent);
        }
        if text == "?" || text.starts_with("? ") || find_mapping_colon(&text).is_some() {
            return self.mapping(indent);
        }
        // A node alone: a scalar or a flow collection, possibly over several lines.
        self.pos += 1;
        self.inline_value(&text, indent, false)
    }

    fn sequence(&mut self, indent: usize) -> R<JsValue> {
        let mut items = Vec::new();
        loop {
            self.skip_blank();
            if self.pos >= self.lines.len() {
                break;
            }
            let line = self.lines[self.pos].clone();
            if line.indent != indent || !(line.text == "-" || line.text.starts_with("- ")) {
                if line.indent > indent {
                    return err("bad indentation of a sequence entry");
                }
                break;
            }
            let rest = line.text[1..].trim_start_matches(' ');
            if is_blank(rest) {
                self.pos += 1;
                items.push(self.nested_value(indent, true)?);
            } else {
                // The item's content as a line of its own at its column.
                let column = indent + (line.text.len() - rest.len());
                self.lines[self.pos] = Line { indent: column, text: rest.to_string() };
                items.push(self.block(column)?);
            }
        }
        Ok(JsValue::Array(items))
    }

    fn mapping(&mut self, indent: usize) -> R<JsValue> {
        let mut object = JsObject::default();
        loop {
            self.skip_blank();
            if self.pos >= self.lines.len() {
                break;
            }
            let line = self.lines[self.pos].clone();
            if line.indent < indent {
                break;
            }
            if line.indent > indent {
                return err("bad indentation of a mapping entry");
            }
            let (key, rest) = if line.text == "?" || line.text.starts_with("? ") {
                // An explicit key; its value on the next line (": value").
                let key = self.inline_value(line.text[1..].trim(), indent, true)?;
                self.pos += 1;
                self.skip_blank();
                match self.lines.get(self.pos) {
                    Some(next) if next.indent == indent && (next.text == ":" || next.text.starts_with(": ")) => {
                        (key, next.text[1..].to_string())
                    }
                    _ => {
                        store(&mut object, key, JsValue::Null)?;
                        continue;
                    }
                }
            } else {
                let Some(colon) = find_mapping_colon(&line.text) else {
                    return err("end of the stream or a document separator is expected");
                };
                let key = self.inline_value(line.text[..colon].trim_end(), indent, true)?;
                (key, line.text[colon + 1..].to_string())
            };
            self.pos += 1;
            let rest = rest.trim_start_matches(' ');
            let value = if is_blank(rest) {
                self.nested_value(indent, false)?
            } else if rest == "-" || rest.starts_with("- ") {
                return err("bad indentation of a mapping entry");
            } else {
                self.inline_value(rest, indent, false)?
            };
            store(&mut object, key, value)?;
        }
        Ok(JsValue::Object(object))
    }

    /// The value of a key or item with nothing after its indicator: the lines below, if indented
    /// more (a sequence under a key may be at the key's own indentation).
    fn nested_value(&mut self, indent: usize, in_sequence: bool) -> R<JsValue> {
        self.skip_blank();
        let Some(next) = self.lines.get(self.pos) else { return Ok(JsValue::Null) };
        let next_indent = next.indent;
        if next_indent > indent {
            return self.block(next_indent);
        }
        if next_indent == indent && !in_sequence && (next.text == "-" || next.text.starts_with("- ")) {
            return self.sequence(indent);
        }
        Ok(JsValue::Null)
    }

    /// A value written after an indicator on the line (already consumed), with any lines it
    /// continues on (indented more than `indent`).
    fn inline_value(&mut self, text: &str, indent: usize, is_key: bool) -> R<JsValue> {
        let mut text = text.to_string();
        // Properties: an anchor and/or a tag.
        let mut anchor = None;
        let mut tag = None;
        loop {
            if let Some(rest) = text.strip_prefix('&') {
                let end = rest.find([' ', '\t']).unwrap_or(rest.len());
                anchor = Some(rest[..end].to_string());
                text = rest[end..].trim_start().to_string();
            } else if text.starts_with('!') {
                let end = text.find([' ', '\t']).unwrap_or(text.len());
                tag = Some(text[..end].to_string());
                text = text[end..].trim_start().to_string();
            } else {
                break;
            }
        }
        let value = if let Some(name) = text.strip_prefix('*') {
            let name = strip_comment(name).trim().to_string();
            match self.anchors.get(&name) {
                Some(v) => v.clone(),
                None => return err(format!("unidentified alias \"{name}\"")),
            }
        } else if is_blank(&text) && !is_key {
            if anchor.is_some() || tag.is_some() {
                self.nested_value(indent, false)?
            } else {
                JsValue::Null
            }
        } else if let Some(header) = text.strip_prefix('|').map(|h| (true, h)).or_else(|| text.strip_prefix('>').map(|h| (false, h))) {
            JsValue::String(self.block_scalar(header.0, header.1, indent)?)
        } else if text.starts_with('[') || text.starts_with('{') {
            let mut source = text.clone();
            loop {
                match flow_end(&source) {
                    Some(end) => {
                        if !is_blank(&source[end..]) {
                            return err("bad indentation of a mapping entry");
                        }
                        break;
                    }
                    None => {
                        let Some(next) = self.lines.get(self.pos) else {
                            return err("unexpected end of the stream within a flow collection");
                        };
                        source.push(' ');
                        source.push_str(next.text.trim());
                        self.pos += 1;
                    }
                }
            }
            let mut flow = Flow { chars: source.chars().collect(), pos: 0, anchors: &mut self.anchors };
            flow.node()?
        } else if text.starts_with('\'') || text.starts_with('"') {
            let mut source = text.clone();
            loop {
                match quoted_end(&source) {
                    Some(end) => {
                        if !is_blank(&source[end..]) && !(is_key && source[end..].trim().is_empty()) {
                            return err("bad indentation of a mapping entry");
                        }
                        source.truncate(end);
                        break;
                    }
                    None => {
                        let Some(next) = self.lines.get(self.pos) else {
                            return err(if text.starts_with('\'') {
                                "unexpected end of the stream within a single quoted scalar"
                            } else {
                                "unexpected end of the stream within a double quoted scalar"
                            });
                        };
                        source.push('\n');
                        source.push_str(&" ".repeat(next.indent));
                        source.push_str(&next.text);
                        self.pos += 1;
                    }
                }
            }
            JsValue::String(unquote(&source)?)
        } else {
            // A plain scalar, folded with the more indented lines after it.
            let first = strip_comment(&text).trim_end().to_string();
            if !is_key && find_mapping_colon(&first).is_some() {
                return err("bad indentation of a mapping entry");
            }
            let mut parts = vec![first];
            let mut ends_in_comment = strip_comment(&text).len() != text.len();
            while !is_key && !ends_in_comment {
                let Some(next) = self.lines.get(self.pos) else { break };
                if is_blank(&next.text) && !next.text.trim_start().starts_with('#') {
                    // An empty line inside the scalar is a line break (if more text follows).
                    let mut k = self.pos;
                    while k < self.lines.len() && self.lines[k].text.trim().is_empty() {
                        k += 1;
                    }
                    if k < self.lines.len() && self.lines[k].indent > indent && !self.lines[k].text.starts_with('#') {
                        for _ in self.pos..k {
                            parts.push(String::new());
                        }
                        self.pos = k;
                        continue;
                    }
                    break;
                }
                if next.indent <= indent || next.text.starts_with('#') {
                    break;
                }
                let piece = strip_comment(&next.text);
                ends_in_comment = piece.len() != next.text.len();
                let piece = piece.trim().to_string();
                if find_mapping_colon(&piece).is_some() {
                    return err("bad indentation of a mapping entry");
                }
                parts.push(piece);
                self.pos += 1;
            }
            let joined = fold_lines(&parts);
            if tag.as_deref() == Some("!!str") {
                JsValue::String(joined)
            } else {
                resolve_plain(&joined)
            }
        };
        let value = match tag.as_deref() {
            None | Some("!!str") | Some("!") => match (tag.as_deref(), value) {
                (Some("!!str"), JsValue::Number(n)) => JsValue::String(ppo_common::js::number_to_string(n)),
                (_, v) => v,
            },
            Some(other) => return err(format!("unknown tag !<{other}>")),
        };
        if let Some(name) = anchor {
            self.anchors.insert(name, value.clone());
        }
        Ok(value)
    }

    fn block_scalar(&mut self, literal: bool, header: &str, indent: usize) -> R<String> {
        let header = strip_comment(header).trim();
        let mut chomp = 'c';
        let mut explicit = None;
        for c in header.chars() {
            match c {
                '-' | '+' => chomp = c,
                '1'..='9' => explicit = Some(c as usize - '0' as usize),
                _ => return err("repeat of an indentation width identifier"),
            }
        }
        let mut raw: Vec<Line> = Vec::new();
        let mut block_indent = explicit.map(|e| indent + e);
        while let Some(line) = self.lines.get(self.pos) {
            let empty = line.text.trim().is_empty();
            match block_indent {
                None if !empty => {
                    if line.indent <= indent {
                        break;
                    }
                    block_indent = Some(line.indent);
                }
                Some(b) if !empty && line.indent < b => break,
                _ => {}
            }
            raw.push(line.clone());
            self.pos += 1;
        }
        let b = block_indent.unwrap_or(indent + 1);
        let lines: Vec<String> = raw
            .iter()
            .map(|l| if l.text.trim().is_empty() && l.indent <= b { String::new() } else { format!("{}{}", " ".repeat(l.indent - b.min(l.indent)), l.text) })
            .collect();
        let last_content = lines.iter().rposition(|l| !l.is_empty());
        let (body, trailing) = match last_content {
            Some(i) => (&lines[..=i], lines.len() - i - 1),
            None => (&lines[..0], lines.len()),
        };
        let mut out = String::new();
        if literal {
            out = body.join("\n");
        } else {
            let mut prev_more = false;
            let mut pending_breaks = 0;
            for (i, line) in body.iter().enumerate() {
                if line.is_empty() {
                    pending_breaks += 1;
                    continue;
                }
                let more = line.starts_with(' ');
                if i > 0 {
                    if pending_breaks > 0 {
                        out.push_str(&"\n".repeat(if more || prev_more { pending_breaks + 1 } else { pending_breaks }));
                    } else if more || prev_more {
                        out.push('\n');
                    } else {
                        out.push(' ');
                    }
                } else {
                    out.push_str(&"\n".repeat(pending_breaks));
                }
                pending_breaks = 0;
                out.push_str(line);
                prev_more = more;
            }
        }
        match chomp {
            '-' => {}
            '+' => {
                if last_content.is_some() {
                    out.push('\n');
                }
                out.push_str(&"\n".repeat(trailing));
            }
            _ => {
                if last_content.is_some() {
                    out.push('\n');
                }
            }
        }
        Ok(out)
    }
}

/// Where the `:` of `key: value` (or `key:` at the end) is, outside quotes and brackets; plain
/// keys only.
fn find_mapping_colon(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = 0;
    if let Some(q) = text.chars().next().filter(|c| *c == '\'' || *c == '"') {
        let end = quoted_end(text)?;
        let _ = q;
        let rest = &text[end..];
        let trimmed = rest.trim_start_matches(' ');
        return (trimmed == ":" || trimmed.starts_with(": ")).then(|| end + (rest.len() - trimmed.len()));
    }
    if text.starts_with('[') || text.starts_with('{') || text.starts_with('#') {
        return None;
    }
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'#' && i > 0 && (bytes[i - 1] == b' ' || bytes[i - 1] == b'\t') {
            return None;
        }
        if c == b':' && (i + 1 == bytes.len() || bytes[i + 1] == b' ' || bytes[i + 1] == b'\t') {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// The text before a ` #` comment.
fn strip_comment(text: &str) -> &str {
    let bytes = text.as_bytes();
    if text.starts_with('#') {
        return "";
    }
    for i in 1..bytes.len() {
        if bytes[i] == b'#' && (bytes[i - 1] == b' ' || bytes[i - 1] == b'\t') {
            return &text[..i];
        }
    }
    text
}

/// The end (byte after the closing quote) of the quoted scalar `text` starts with.
fn quoted_end(text: &str) -> Option<usize> {
    let q = text.chars().next()?;
    let mut chars = text.char_indices().skip(1).peekable();
    while let Some((i, c)) = chars.next() {
        if q == '\'' && c == '\'' {
            if chars.peek().map(|(_, n)| *n) == Some('\'') {
                chars.next();
                continue;
            }
            return Some(i + 1);
        }
        if q == '"' {
            if c == '\\' {
                chars.next();
                continue;
            }
            if c == '"' {
                return Some(i + 1);
            }
        }
    }
    None
}

/// Folds the lines of a multi-line scalar: a line break is a space, an empty line a line break.
fn fold_lines(parts: &[String]) -> String {
    let mut out = String::new();
    let mut breaks = 0;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() && i > 0 {
            breaks += 1;
            continue;
        }
        if i > 0 {
            if breaks > 0 {
                out.push_str(&"\n".repeat(breaks));
            } else {
                out.push(' ');
            }
        }
        breaks = 0;
        out.push_str(part);
    }
    out
}

fn unquote(source: &str) -> R<String> {
    let q = source.chars().next().unwrap_or('"');
    let inner = &source[1..source.len() - 1];
    // Fold the line breaks first (each line's surrounding white space goes).
    let mut lines: Vec<String> = Vec::new();
    let raw: Vec<&str> = inner.split('\n').collect();
    let mut escaped_break = vec![false; raw.len()];
    for (i, line) in raw.iter().enumerate() {
        let mut l = line.to_string();
        if i > 0 {
            l = l.trim_start_matches([' ', '\t']).to_string();
        }
        if i + 1 < raw.len() {
            if q == '"' && l.ends_with('\\') && !l.ends_with("\\\\") {
                l.pop();
                escaped_break[i] = true;
            } else {
                l = l.trim_end_matches([' ', '\t']).to_string();
            }
        }
        lines.push(l);
    }
    let mut folded = String::new();
    let mut breaks = 0;
    for (i, line) in lines.iter().enumerate() {
        if i > 0 && line.is_empty() && i + 1 < lines.len() {
            breaks += 1;
            continue;
        }
        if i > 0 {
            if escaped_break[i - 1] {
            } else if breaks > 0 {
                folded.push_str(&"\n".repeat(breaks));
            } else {
                folded.push(' ');
            }
        }
        breaks = 0;
        folded.push_str(line);
    }
    if q == '\'' {
        return Ok(folded.replace("''", "'"));
    }
    let mut out = String::new();
    let mut chars = folded.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(e) = chars.next() else { return err("unexpected end of the stream within a double quoted scalar") };
        let simple = match e {
            '0' => Some('\0'),
            'a' => Some('\x07'),
            'b' => Some('\x08'),
            't' | '\t' => Some('\t'),
            'n' => Some('\n'),
            'v' => Some('\x0B'),
            'f' => Some('\x0C'),
            'r' => Some('\r'),
            'e' => Some('\x1B'),
            ' ' => Some(' '),
            '"' => Some('"'),
            '/' => Some('/'),
            '\\' => Some('\\'),
            'N' => Some('\u{85}'),
            '_' => Some('\u{A0}'),
            'L' => Some('\u{2028}'),
            'P' => Some('\u{2029}'),
            _ => None,
        };
        if let Some(s) = simple {
            out.push(s);
            continue;
        }
        let len = match e {
            'x' => 2,
            'u' => 4,
            'U' => 8,
            _ => return err("unknown escape sequence"),
        };
        let hex: String = chars.by_ref().take(len).collect();
        let code = u32::from_str_radix(&hex, 16).map_err(|_| YamlError("expected hexadecimal character".into()))?;
        out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
    }
    Ok(out)
}

/// The index after the flow collection `text` starts with, or None if it goes on.
fn flow_end(text: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '[' | '{' => depth += 1,
            ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            '\'' | '"' => {
                let end = quoted_end(&text[i..])?;
                while chars.peek().is_some_and(|(j, _)| *j < i + end) {
                    chars.next();
                }
            }
            _ => {}
        }
    }
    None
}

struct Flow<'a> {
    chars: Vec<char>,
    pos: usize,
    anchors: &'a mut HashMap<String, JsValue>,
}

impl Flow<'_> {
    fn skip_ws(&mut self) {
        while self.pos < self.chars.len() && matches!(self.chars[self.pos], ' ' | '\t' | '\n') {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn node(&mut self) -> R<JsValue> {
        self.skip_ws();
        match self.peek() {
            Some('[') => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_ws();
                    if self.peek() == Some(']') {
                        self.pos += 1;
                        return Ok(JsValue::Array(items));
                    }
                    let item = self.node()?;
                    self.skip_ws();
                    let item = if self.peek() == Some(':') {
                        self.pos += 1;
                        let value = self.node()?;
                        let mut o = JsObject::default();
                        store(&mut o, item, value)?;
                        JsValue::Object(o)
                    } else {
                        item
                    };
                    items.push(item);
                    self.skip_ws();
                    match self.peek() {
                        Some(',') => self.pos += 1,
                        Some(']') => {}
                        _ => return err("missed comma between flow collection entries"),
                    }
                }
            }
            Some('{') => {
                self.pos += 1;
                let mut object = JsObject::default();
                loop {
                    self.skip_ws();
                    if self.peek() == Some('}') {
                        self.pos += 1;
                        return Ok(JsValue::Object(object));
                    }
                    let key = self.node()?;
                    self.skip_ws();
                    let value = if self.peek() == Some(':') {
                        self.pos += 1;
                        self.node()?
                    } else {
                        JsValue::Null
                    };
                    store(&mut object, key, value)?;
                    self.skip_ws();
                    match self.peek() {
                        Some(',') => self.pos += 1,
                        Some('}') => {}
                        _ => return err("missed comma between flow collection entries"),
                    }
                }
            }
            Some(q @ ('\'' | '"')) => {
                let rest: String = self.chars[self.pos..].iter().collect();
                let end = quoted_end(&rest).ok_or_else(|| YamlError(format!("unexpected end of the stream within a {} quoted scalar", if q == '\'' { "single" } else { "double" })))?;
                let text = &rest[..end];
                self.pos += text.chars().count();
                Ok(JsValue::String(unquote(text)?))
            }
            Some('*') => {
                self.pos += 1;
                let start = self.pos;
                while self.peek().is_some_and(|c| !matches!(c, ',' | ']' | '}' | ' ')) {
                    self.pos += 1;
                }
                let name: String = self.chars[start..self.pos].iter().collect();
                self.anchors.get(&name).cloned().ok_or_else(|| YamlError(format!("unidentified alias \"{name}\"")))
            }
            _ => {
                let start = self.pos;
                while let Some(c) = self.peek() {
                    if matches!(c, ',' | '[' | ']' | '{' | '}') {
                        break;
                    }
                    if c == ':' && self.chars.get(self.pos + 1).is_none_or(|n| matches!(n, ' ' | ',' | ']' | '}' | '\n')) {
                        break;
                    }
                    self.pos += 1;
                }
                let text: String = self.chars[start..self.pos].iter().collect();
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if text.is_empty() {
                    return Ok(JsValue::Null);
                }
                Ok(resolve_plain(&text))
            }
        }
    }
}

/// js-yaml's `storeMappingPair` for a plain object: the key as text, a duplicate refused.
fn store(object: &mut JsObject, key: JsValue, value: JsValue) -> R<()> {
    let key = match &key {
        JsValue::Array(items) => {
            if items.iter().any(|i| matches!(i, JsValue::Array(_))) {
                return err("nested arrays are not supported inside keys");
            }
            key.to_js_string()
        }
        other => other.to_js_string(),
    };
    if object.has(&key) {
        return err("duplicated mapping key");
    }
    object.set(key, value);
    Ok(())
}

/// js-yaml's implicit types of a plain scalar, in DEFAULT_SCHEMA's order.
pub fn resolve_plain(text: &str) -> JsValue {
    match text {
        "~" | "null" | "Null" | "NULL" | "" => return JsValue::Null,
        "true" | "True" | "TRUE" => return JsValue::Bool(true),
        "false" | "False" | "FALSE" => return JsValue::Bool(false),
        _ => {}
    }
    if let Some(n) = resolve_int(text) {
        return JsValue::Number(n);
    }
    if let Some(n) = resolve_float(text) {
        return JsValue::Number(n);
    }
    if let Some(t) = resolve_timestamp(text) {
        return JsValue::Date(t);
    }
    JsValue::String(text.to_string())
}

fn parse_int_radix(digits: &str, radix: u32) -> f64 {
    digits.chars().fold(0.0, |acc, c| acc * radix as f64 + c.to_digit(radix).unwrap_or(0) as f64)
}

fn resolve_int(data: &str) -> Option<f64> {
    let (sign, body) = match data.as_bytes().first()? {
        b'-' => (-1.0, &data[1..]),
        b'+' => (1.0, &data[1..]),
        _ => (1.0, data),
    };
    if body == "0" {
        return Some(0.0);
    }
    let value = if let Some(d) = body.strip_prefix("0b") {
        (!d.is_empty() && d.bytes().all(|b| b == b'0' || b == b'1')).then(|| parse_int_radix(d, 2))?
    } else if let Some(d) = body.strip_prefix("0x") {
        (!d.is_empty() && d.bytes().all(|b| b.is_ascii_hexdigit())).then(|| parse_int_radix(d, 16))?
    } else if let Some(d) = body.strip_prefix("0o") {
        (!d.is_empty() && d.bytes().all(|b| (b'0'..=b'7').contains(&b))).then(|| parse_int_radix(d, 8))?
    } else {
        if body.is_empty() || !body.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        // parseInt(value, 10): correctly rounded.
        body.parse::<f64>().ok()?
    };
    value.is_finite().then_some(sign * value)
}

fn resolve_float(data: &str) -> Option<f64> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(r"^(?:[-+]?(?:[0-9]+)(?:\.[0-9]*)?(?:[eE][-+]?[0-9]+)?|\.[0-9]+(?:[eE][-+]?[0-9]+)?|[-+]?\.(?:inf|Inf|INF)|\.(?:nan|NaN|NAN))$").expect("a pattern")
    });
    if !pattern.is_match(data) {
        return None;
    }
    let lower = data.to_ascii_lowercase();
    let (sign, body) = match lower.as_bytes()[0] {
        b'-' => (-1.0, &lower[1..]),
        b'+' => (1.0, &lower[1..]),
        _ => (1.0, &lower[..]),
    };
    match body {
        ".inf" => Some(sign * f64::INFINITY),
        ".nan" => Some(f64::NAN),
        _ => {
            let v: f64 = body.parse().ok()?;
            v.is_finite().then_some(sign * v)
        }
    }
}

/// `Date.UTC(year, month, day, h, m, s, ms)` with JavaScript's carrying of out-of-range fields.
fn date_utc(year: f64, month: f64, day: f64, h: f64, mi: f64, s: f64, ms: f64) -> f64 {
    let y = year + (month / 12.0).floor();
    let m = month.rem_euclid(12.0);
    // Days from 1970-01-01 to the first of the month (Howard Hinnant's days_from_civil).
    let (yy, mm) = if m < 2.0 { (y - 1.0, m + 13.0) } else { (y, m + 1.0) };
    let era = (yy / 400.0).floor();
    let yoe = yy - era * 400.0;
    let doy = ((153.0 * (mm - 3.0) + 2.0) / 5.0).floor();
    let doe = yoe * 365.0 + (yoe / 4.0).floor() - (yoe / 100.0).floor() + doy;
    let days = era * 146097.0 + doe - 719468.0 + day - 1.0;
    days * 86400000.0 + h * 3600000.0 + mi * 60000.0 + s * 1000.0 + ms
}

fn resolve_timestamp(data: &str) -> Option<f64> {
    static DATE: OnceLock<Regex> = OnceLock::new();
    static STAMP: OnceLock<Regex> = OnceLock::new();
    let date = DATE.get_or_init(|| Regex::new(r"^([0-9][0-9][0-9][0-9])-([0-9][0-9])-([0-9][0-9])$").expect("a pattern"));
    let stamp = STAMP.get_or_init(|| {
        Regex::new(r"^([0-9][0-9][0-9][0-9])-([0-9][0-9]?)-([0-9][0-9]?)(?:[Tt]|[ \t]+)([0-9][0-9]?):([0-9][0-9]):([0-9][0-9])(?:\.([0-9]*))?(?:[ \t]*(Z|([-+])([0-9][0-9]?)(?::([0-9][0-9]))?))?$").expect("a pattern")
    });
    let num = |s: &str| s.parse::<f64>().unwrap_or(0.0);
    if let Some(c) = date.captures(data) {
        return Some(date_utc(num(&c[1]), num(&c[2]) - 1.0, num(&c[3]), 0.0, 0.0, 0.0, 0.0));
    }
    let c = stamp.captures(data)?;
    let mut fraction = 0.0;
    if let Some(f) = c.get(7).map(|m| m.as_str()).filter(|f| !f.is_empty()) {
        let mut f: String = f.chars().take(3).collect();
        while f.len() < 3 {
            f.push('0');
        }
        fraction = num(&f);
    }
    let mut t = date_utc(num(&c[1]), num(&c[2]) - 1.0, num(&c[3]), num(&c[4]), num(&c[5]), num(&c[6]), fraction);
    if let Some(sign) = c.get(9) {
        let delta = (num(&c[10]) * 60.0 + c.get(11).map(|m| num(m.as_str())).unwrap_or(0.0)) * 60000.0;
        t -= if sign.as_str() == "-" { -delta } else { delta };
    }
    Some(t)
}
