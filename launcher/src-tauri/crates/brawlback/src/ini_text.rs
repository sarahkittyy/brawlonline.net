//! Dolphin's ini files as text: single values and whole sections read and changed in place, every
//! other line kept as it is (Brawlback's Dolphin keeps settings of its own in the same files).
//! The port of `ini_text.ts`.

use ppo_common::js;

use crate::text::{is_section_header, lower, section_header, split_lines};

/// `[Section] -> Key -> value` in the order the original's object literal writes them.
pub type IniValues<'a> = [(&'a str, &'a [(&'a str, &'a str)])];

fn newline_of(contents: &str) -> &'static str {
    if contents.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

fn lines_of(contents: &str) -> Vec<String> {
    let mut lines: Vec<String> =
        if contents.is_empty() { Vec::new() } else { split_lines(contents).into_iter().map(String::from).collect() };
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines
}

/// `line.split("=")[0]`.
fn before_equals(line: &str) -> &str {
    line.split('=').next().unwrap_or("")
}

/// The `[Section] Key = value` lines of an ini, changed or added in place; everything else is kept.
pub fn set_ini_values(contents: &str, values: &IniValues<'_>) -> String {
    let newline = newline_of(contents);
    let mut lines = lines_of(contents);
    for (section, keys) in values {
        let header = format!("[{section}]");
        let header_lower = lower(&header);
        let mut start = lines.iter().position(|line| lower(js::trim(line)) == header_lower);
        if start.is_none() {
            if lines.last().is_some_and(|l| !js::trim(l).is_empty()) {
                lines.push(String::new());
            }
            lines.push(header.clone());
            start = Some(lines.len() - 1);
        }
        let start = start.unwrap();
        for (key, value) in keys.iter() {
            let end = lines.iter().enumerate().position(|(index, line)| index > start && is_section_header(line));
            let end = end.unwrap_or(lines.len());
            let key_lower = lower(key);
            let at = lines.iter().enumerate().position(|(index, line)| {
                index > start
                    && index < end
                    && lower(js::trim(before_equals(line))) == key_lower
                    && line.contains('=')
            });
            match at {
                Some(at) => lines[at] = format!("{key} = {value}"),
                None => lines.insert(end, format!("{key} = {value}")),
            }
        }
    }
    lines.join(newline) + newline
}

/// One `[Section] Key` of an ini, or `None`.
pub fn read_ini_value(contents: &str, section: &str, key: &str) -> Option<String> {
    let mut in_section = false;
    let section = lower(section);
    let key = lower(key);
    for line in split_lines(contents) {
        if let Some(header) = section_header(line) {
            in_section = lower(header) == section;
        } else if in_section {
            if let Some(at) = line.find('=') {
                if at > 0 && lower(js::trim(&line[..at])) == key {
                    return Some(js::trim(&line[at + 1..]).to_string());
                }
            }
        }
    }
    None
}

/// The lines of one `[Section]` (without its header and blank lines), or `None` when the ini has none.
pub fn read_ini_section(contents: &str, section: &str) -> Option<Vec<String>> {
    let mut body: Option<Vec<String>> = None;
    let mut in_section = false;
    let section = lower(section);
    for line in split_lines(contents) {
        if let Some(header) = section_header(line) {
            in_section = lower(header) == section;
            if in_section {
                body.get_or_insert_with(Vec::new);
            }
        } else if in_section && !js::trim(line).is_empty() {
            if let Some(body) = body.as_mut() {
                body.push(line.to_string());
            }
        }
    }
    body
}

/// One `[Section]` given these lines instead of its own (added when the ini has none; `None` takes it out).
pub fn set_ini_section(contents: &str, section: &str, body: Option<&[String]>) -> String {
    let newline = newline_of(contents);
    let lines = lines_of(contents);
    let section_lower = lower(section);
    let mut kept: Vec<String> = Vec::new();
    let mut in_section = false;
    for line in lines {
        if let Some(header) = section_header(&line) {
            in_section = lower(header) == section_lower;
        }
        if !in_section {
            kept.push(line);
        }
    }
    if let Some(body) = body {
        kept.push(format!("[{section}]"));
        kept.extend(body.iter().cloned());
    }
    if kept.is_empty() {
        String::new()
    } else {
        kept.join(newline) + newline
    }
}
