//! Node 20's `util.formatWithOptions` and `util.inspect` (lib/internal/util/inspect.js, v20.19.1, the
//! Node of Electron 34) for the values a log line is made of: what is left of a log call's arguments
//! after electron-log has passed each through JSON (strings, numbers, booleans, null, arrays, plain
//! objects), plus `undefined`.

use crate::js::{pad_end, pad_start, parse_float, parse_int, string_to_number};
use ppo_common::js::{json_string, length, number_to_string};

/// A JavaScript value as `util.format` gets it from electron-log.
#[derive(Debug, Clone, PartialEq)]
pub enum Js {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Js>),
    /// A plain object: its own keys in JavaScript's order ([`Js::from_json`] puts them in it).
    Object(Vec<(String, Js)>),
    /// A value written as this text wherever it stands (a BigInt: `123n`).
    Raw(String),
}

/// Whether a key is an array index (which JavaScript lists first, in number order).
fn array_index(key: &str) -> Option<u32> {
    if key == "0" {
        return Some(0);
    }
    if key.is_empty() || key.starts_with('0') || !key.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    key.parse::<u32>().ok().filter(|n| *n != u32::MAX)
}

impl Js {
    /// A value read from JSON, as `JSON.parse` makes it: an object's index keys first, in number
    /// order, then the others as written; a key written twice keeps its first place and last value.
    pub fn from_json(value: &serde_json::Value) -> Js {
        use serde_json::Value;
        match value {
            Value::Null => Js::Null,
            Value::Bool(b) => Js::Bool(*b),
            Value::Number(n) => Js::Number(n.as_f64().unwrap_or(f64::NAN)),
            Value::String(s) => Js::String(s.clone()),
            Value::Array(items) => Js::Array(items.iter().map(Js::from_json).collect()),
            Value::Object(map) => Js::object(map.iter().map(|(k, v)| (k.clone(), Js::from_json(v))).collect()),
        }
    }

    /// An object from its entries as they were set one after another.
    pub fn object(entries: Vec<(String, Js)>) -> Js {
        let mut indices: Vec<(u32, String, Js)> = Vec::new();
        let mut others: Vec<(String, Js)> = Vec::new();
        for (key, value) in entries {
            match array_index(&key) {
                Some(index) => match indices.iter_mut().find(|(i, _, _)| *i == index) {
                    Some(entry) => entry.2 = value,
                    None => indices.push((index, key, value)),
                },
                None => match others.iter_mut().find(|(k, _)| *k == key) {
                    Some(entry) => entry.1 = value,
                    None => others.push((key, value)),
                },
            }
        }
        indices.sort_by_key(|(index, _, _)| *index);
        Js::Object(indices.into_iter().map(|(_, key, value)| (key, value)).chain(others).collect())
    }

    fn is_number(&self) -> bool {
        matches!(self, Js::Number(_))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct InspectOptions {
    /// `depth`: how many levels of nesting are written out.
    pub depth: usize,
    /// `showHidden`: an array's `length` is listed too (`%o`).
    pub show_hidden: bool,
}

struct Ctx {
    depth: usize,
    show_hidden: bool,
    indentation_lvl: usize,
    current_depth: usize,
}

const BREAK_LENGTH: usize = 80;
const COMPACT: usize = 3;
const MAX_ARRAY_LENGTH: usize = 100;
const MAX_STRING_LENGTH: usize = 10000;
const K_MIN_LINE_LENGTH: usize = 16;

/// `util.inspect(value, options)`.
pub fn inspect(value: &Js, options: InspectOptions) -> String {
    let mut ctx = Ctx { depth: options.depth, show_hidden: options.show_hidden, indentation_lvl: 0, current_depth: 0 };
    format_value(&mut ctx, value, 0)
}

/// `String(n)` for a number that may be -0 (which `util.inspect` writes as "-0").
fn format_number(n: f64) -> String {
    if n == 0.0 && n.is_sign_negative() {
        "-0".to_string()
    } else {
        number_to_string(n)
    }
}

fn add_quotes(text: &str, quotes: i32) -> String {
    match quotes {
        -1 => format!("\"{text}\""),
        -2 => format!("`{text}`"),
        _ => format!("'{text}'"),
    }
}

/// Escape control characters, single quotes and the backslash.
fn str_escape(text: &str) -> String {
    let mut single_quote = 39;
    // Check for double quotes. If not present, do not escape single quotes and
    // instead wrap the text in double quotes. If double quotes exist, check for
    // backticks. If they do not exist, use those as fallback instead of the
    // double quotes.
    if text.contains('\'') {
        if !text.contains('"') {
            single_quote = -1;
        } else if !text.contains('`') && !text.contains("${") {
            single_quote = -2;
        }
    }
    let mut result = String::with_capacity(text.len());
    for c in text.chars() {
        let point = c as u32;
        match c {
            '\'' if single_quote == 39 => result.push_str("\\'"),
            '\\' => result.push_str("\\\\"),
            '\u{8}' => result.push_str("\\b"),
            '\t' => result.push_str("\\t"),
            '\n' => result.push_str("\\n"),
            '\u{c}' => result.push_str("\\f"),
            '\r' => result.push_str("\\r"),
            _ if point < 0x20 || (0x7f..=0x9f).contains(&point) => result.push_str(&format!("\\x{point:02X}")),
            _ => result.push(c),
        }
    }
    add_quotes(&result, single_quote)
}

fn format_string(ctx: &Ctx, value: &str) -> String {
    let units: Vec<u16> = value.encode_utf16().collect();
    let mut trailer = String::new();
    let shown: String;
    let mut value = value;
    if units.len() > MAX_STRING_LENGTH {
        let remaining = units.len() - MAX_STRING_LENGTH;
        shown = String::from_utf16_lossy(&units[..MAX_STRING_LENGTH]);
        value = &shown;
        trailer = format!("... {remaining} more character{}", if remaining > 1 { "s" } else { "" });
    }
    let value_length = length(value) as i64;
    if value_length > K_MIN_LINE_LENGTH as i64 && value_length > BREAK_LENGTH as i64 - ctx.indentation_lvl as i64 - 4 {
        // Split after every line break: /(?<=\n)/.
        let lines: Vec<String> = value.split_inclusive('\n').map(str_escape).collect();
        return lines.join(&format!(" +\n{}", " ".repeat(ctx.indentation_lvl + 2))) + &trailer;
    }
    str_escape(value) + &trailer
}

fn format_value(ctx: &mut Ctx, value: &Js, recurse_times: usize) -> String {
    match value {
        Js::Undefined => "undefined".to_string(),
        Js::Null => "null".to_string(),
        Js::Bool(b) => b.to_string(),
        Js::Number(n) => format_number(*n),
        Js::String(s) => format_string(ctx, s),
        Js::Raw(text) => text.clone(),
        Js::Array(_) | Js::Object(_) => format_raw(ctx, value, recurse_times),
    }
}

fn format_key(key: &str) -> String {
    let mut chars = key.chars();
    let identifier = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if key == "__proto__" {
        "['__proto__']".to_string()
    } else if identifier {
        key.to_string()
    } else {
        str_escape(key)
    }
}

fn format_raw(ctx: &mut Ctx, value: &Js, recurse_times: usize) -> String {
    let (is_array, braces) = match value {
        Js::Array(items) => {
            if items.is_empty() && !ctx.show_hidden {
                return "[]".to_string();
            }
            (true, ["[", "]"])
        }
        Js::Object(entries) => {
            if entries.is_empty() {
                return "{}".to_string();
            }
            (false, ["{", "}"])
        }
        _ => unreachable!("only arrays and objects are formatted raw"),
    };
    if recurse_times > ctx.depth {
        return if is_array { "[Array]".to_string() } else { "[Object]".to_string() };
    }
    let recurse_times = recurse_times + 1;
    ctx.current_depth = recurse_times;
    let mut output: Vec<String> = Vec::new();
    match value {
        Js::Array(items) => {
            let len = items.len().min(MAX_ARRAY_LENGTH);
            for item in &items[..len] {
                ctx.indentation_lvl += 2;
                output.push(format_value(ctx, item, recurse_times));
                ctx.indentation_lvl -= 2;
            }
            let remaining = items.len() - len;
            if remaining > 0 {
                output.push(format!("... {remaining} more item{}", if remaining > 1 { "s" } else { "" }));
            }
            if ctx.show_hidden {
                output.push(format!("[length]: {}", items.len()));
            }
        }
        Js::Object(entries) => {
            for (key, item) in entries {
                ctx.indentation_lvl += 2;
                let text = format_value(ctx, item, recurse_times);
                ctx.indentation_lvl -= 2;
                output.push(format!("{}: {text}", format_key(key)));
            }
        }
        _ => {}
    }
    reduce_to_single_string(ctx, output, braces, is_array, recurse_times, value)
}

fn is_below_break_length(output: &[String], start: usize) -> bool {
    let mut total_length = output.len() + start;
    if total_length + output.len() > BREAK_LENGTH {
        return false;
    }
    for entry in output {
        total_length += length(entry);
        if total_length > BREAK_LENGTH {
            return false;
        }
    }
    true
}

fn reduce_to_single_string(ctx: &mut Ctx, output: Vec<String>, braces: [&str; 2], is_array: bool, recurse_times: usize, value: &Js) -> String {
    let entries = output.len();
    let mut output = output;
    if is_array && entries > 6 {
        output = group_array_elements(ctx, output, value);
    }
    if ctx.current_depth - recurse_times < COMPACT && entries == output.len() {
        // This function is called with the output of formatProperty which takes care of the
        // entries' own line breaks: single-line entries that fit go on one line.
        let start = output.len() + ctx.indentation_lvl + braces[0].len() + 10;
        if is_below_break_length(&output, start) {
            let joined_output = output.join(", ");
            if !joined_output.contains('\n') {
                return format!("{} {joined_output} {}", braces[0], braces[1]);
            }
        }
    }
    let indentation = format!("\n{}", " ".repeat(ctx.indentation_lvl));
    format!("{}{indentation}  {}{indentation}{}", braces[0], output.join(&format!(",{indentation}  ")), braces[1])
}

/// The columns a text takes in a terminal: Node's `getStringWidth` without ICU's tables (wide East
/// Asian characters and emoji are two, combining marks none).
fn string_width(text: &str) -> usize {
    if text.is_ascii() {
        return text.len();
    }
    text.chars()
        .map(|c| {
            let code = c as u32;
            let full_width = code >= 0x1100
                && (code <= 0x115f
                    || code == 0x2329
                    || code == 0x232a
                    || (0x2e80..=0x3247).contains(&code) && code != 0x303f
                    || (0x3250..=0x4dbf).contains(&code)
                    || (0x4e00..=0xa4c6).contains(&code)
                    || (0xa960..=0xa97c).contains(&code)
                    || (0xac00..=0xd7a3).contains(&code)
                    || (0xf900..=0xfaff).contains(&code)
                    || (0xfe10..=0xfe19).contains(&code)
                    || (0xfe30..=0xfe6b).contains(&code)
                    || (0xff01..=0xff60).contains(&code)
                    || (0xffe0..=0xffe6).contains(&code)
                    || (0x1b000..=0x1b001).contains(&code)
                    || (0x1f200..=0x1f251).contains(&code)
                    || (0x1f300..=0x1f64f).contains(&code)
                    || (0x20000..=0x3fffd).contains(&code));
            let zero_width = code <= 0x1f
                || (0x7f..=0x9f).contains(&code)
                || (0x300..=0x36f).contains(&code)
                || (0x200b..=0x200f).contains(&code)
                || (0x20d0..=0x20ff).contains(&code)
                || (0xfe00..=0xfe0f).contains(&code)
                || (0xfe20..=0xfe2f).contains(&code)
                || (0xe0100..=0xe01ef).contains(&code);
            if full_width {
                2
            } else if zero_width {
                0
            } else {
                1
            }
        })
        .sum()
}

fn group_array_elements(ctx: &Ctx, output: Vec<String>, value: &Js) -> Vec<String> {
    let Js::Array(items) = value else { return output };
    let mut total_length = 0usize;
    let mut max_length = 0usize;
    let mut output_length = output.len();
    // With showHidden the output also holds "[length]: n", which Node counts as an entry here too.
    let has_more = MAX_ARRAY_LENGTH < output.len();
    if has_more {
        // This makes sure the "... n more items" part is not taken into account.
        output_length -= 1;
    }
    let separator_space = 2; // Add 1 for the space and 1 for the separator.
    let mut data_len = vec![0usize; output_length];
    // Calculate the total length of all output entries and the individual max
    // entries length of all output entries.
    for i in 0..output_length {
        let len = string_width(&output[i]);
        data_len[i] = len;
        total_length += len + separator_space;
        max_length = max_length.max(len);
    }
    // Add two to `maxLength` as we add a single whitespace character plus a comma
    // in-between two entries.
    let actual_max = max_length + separator_space;
    // Check if at least three entries fit next to each other and prevent grouping
    // of arrays that contains entries of very different length (i.e., if a single
    // entry is longer than 1/5 of all other entries combined). Otherwise the
    // space in-between small entries would be enormous.
    if actual_max * 3 + ctx.indentation_lvl < BREAK_LENGTH && (total_length as f64 / actual_max as f64 > 5.0 || max_length <= 6) {
        let approx_char_heights = 2.5;
        let average_bias = (actual_max as f64 - total_length as f64 / output.len() as f64).sqrt();
        let biased_max = (actual_max as f64 - 3.0 - average_bias).max(1.0);
        // Dynamically check how many columns seem possible.
        let columns = [
            // Ideally a square should be drawn. We expect a character to be about 2.5
            // times as high as wide. This is the area formula to calculate a square
            // which contains n rectangles of size `actualMax * approxCharHeights`.
            // Divide that by `actualMax` to receive the correct number of columns.
            // The added bias increases the columns for short entries.
            ppo_common::js::math_round((approx_char_heights * biased_max * output_length as f64).sqrt() / biased_max),
            // Do not exceed the breakLength.
            ((BREAK_LENGTH - ctx.indentation_lvl) as f64 / actual_max as f64).floor(),
            // Limit array grouping for small `compact` modes as the user requested
            // minimal grouping.
            (COMPACT * 4) as f64,
            // Limit the columns to a maximum of fifteen.
            15.0,
        ]
        .into_iter()
        .fold(f64::INFINITY, f64::min);
        // Return with the original output if no grouping should happen.
        if columns <= 1.0 || columns.is_nan() {
            return output;
        }
        let columns = columns as usize;
        let mut tmp: Vec<String> = Vec::new();
        let mut max_line_length: Vec<usize> = Vec::new();
        for i in 0..columns {
            let mut line_max_length = 0;
            let mut j = i;
            while j < output.len() {
                if let Some(len) = data_len.get(j) {
                    line_max_length = line_max_length.max(*len);
                }
                j += columns;
            }
            max_line_length.push(line_max_length + separator_space);
        }
        // Numbers are set to the right of their column, everything else to the left.
        let pad_numbers = (0..output.len()).all(|i| items.get(i).is_some_and(Js::is_number));
        // Each iteration creates a single line of grouped entries.
        let mut i = 0;
        while i < output_length {
            // The last lines may contain less entries than columns.
            let max = (i + columns).min(output_length);
            let mut line = String::new();
            let mut j = i;
            while j < max - 1 {
                let padding = max_line_length[j - i] + length(&output[j]) - data_len[j];
                let cell = format!("{}, ", output[j]);
                line.push_str(&if pad_numbers { pad_start(&cell, padding) } else { pad_end(&cell, padding) });
                j += 1;
            }
            if pad_numbers {
                let padding = max_line_length[j - i] + length(&output[j]) - data_len[j] - separator_space;
                line.push_str(&pad_start(&output[j], padding));
            } else {
                line.push_str(&output[j]);
            }
            tmp.push(line);
            i += columns;
        }
        if has_more {
            tmp.push(output[output_length].clone());
        }
        return tmp;
    }
    output
}

/// `String(value)`.
pub(crate) fn to_js_string(value: &Js) -> String {
    match value {
        Js::Undefined => "undefined".to_string(),
        Js::Null => "null".to_string(),
        Js::Bool(b) => b.to_string(),
        Js::Number(n) => number_to_string(*n),
        Js::String(s) => s.clone(),
        Js::Raw(text) => text.trim_end_matches('n').to_string(),
        Js::Array(items) => items
            .iter()
            .map(|item| if matches!(item, Js::Null | Js::Undefined) { String::new() } else { to_js_string(item) })
            .collect::<Vec<_>>()
            .join(","),
        Js::Object(_) => "[object Object]".to_string(),
    }
}

/// `Number(value)`.
fn to_number(value: &Js) -> f64 {
    match value {
        Js::Undefined | Js::Object(_) => f64::NAN,
        Js::Null => 0.0,
        Js::Bool(b) => f64::from(u8::from(*b)),
        Js::Number(n) => *n,
        Js::String(_) | Js::Array(_) | Js::Raw(_) => string_to_number(&to_js_string(value)),
    }
}

/// `JSON.stringify(value)`; `undefined` for what has no JSON.
pub(crate) fn json_stringify(value: &Js) -> Option<String> {
    Some(match value {
        Js::Undefined => return None,
        Js::Null => "null".to_string(),
        Js::Bool(b) => b.to_string(),
        Js::Number(n) if n.is_finite() => number_to_string(*n),
        Js::Number(_) => "null".to_string(),
        Js::String(s) => json_string(s),
        Js::Raw(text) => text.clone(),
        Js::Array(items) => {
            format!("[{}]", items.iter().map(|item| json_stringify(item).unwrap_or_else(|| "null".into())).collect::<Vec<_>>().join(","))
        }
        Js::Object(entries) => format!(
            "{{{}}}",
            entries
                .iter()
                .filter_map(|(key, item)| json_stringify(item).map(|text| format!("{}:{text}", json_string(key))))
                .collect::<Vec<_>>()
                .join(",")
        ),
    })
}

/// `util.formatWithOptions(inspectOptions, ...args)`.
pub fn format_with_options(options: InspectOptions, args: &[Js]) -> String {
    let mut a = 0;
    let mut out = String::new();
    let mut join = "";

    if let Some(Js::String(first)) = args.first() {
        if args.len() == 1 {
            return first.clone();
        }
        // The original walks UTF-16 code units; "%" and the letters after it are single bytes in
        // UTF-8 too, and never part of another character's bytes.
        let bytes = first.as_bytes();
        let mut last_pos = 0;
        let mut i = 0;
        while i + 1 < bytes.len() {
            if bytes[i] == b'%' {
                i += 1;
                let next_char = bytes[i];
                if a + 1 != args.len() {
                    let temp: String = match next_char {
                        b's' => {
                            a += 1;
                            match &args[a] {
                                Js::Number(n) => format_number(*n),
                                arg @ (Js::Array(_) | Js::Object(_)) => inspect(arg, InspectOptions { depth: 0, show_hidden: options.show_hidden }),
                                Js::Raw(text) => text.clone(),
                                arg => to_js_string(arg),
                            }
                        }
                        b'j' => {
                            a += 1;
                            json_stringify(&args[a]).unwrap_or_else(|| "undefined".to_string())
                        }
                        b'd' => {
                            a += 1;
                            match &args[a] {
                                Js::Raw(text) => text.clone(),
                                arg => format_number(to_number(arg)),
                            }
                        }
                        b'O' => {
                            a += 1;
                            inspect(&args[a], options)
                        }
                        b'o' => {
                            a += 1;
                            inspect(&args[a], InspectOptions { depth: 4, show_hidden: true })
                        }
                        b'i' => {
                            a += 1;
                            match &args[a] {
                                Js::Raw(text) => text.clone(),
                                arg => format_number(parse_int(&to_js_string(arg))),
                            }
                        }
                        b'f' => {
                            a += 1;
                            format_number(parse_float(&to_js_string(&args[a])))
                        }
                        b'c' => {
                            a += 1;
                            String::new()
                        }
                        b'%' => {
                            out.push_str(&first[last_pos..i]);
                            last_pos = i + 1;
                            i += 1;
                            continue;
                        }
                        // Any other character is not a correct placeholder
                        _ => {
                            i += 1;
                            continue;
                        }
                    };
                    if last_pos != i - 1 {
                        out.push_str(&first[last_pos..i - 1]);
                    }
                    out.push_str(&temp);
                    last_pos = i + 1;
                } else if next_char == b'%' {
                    out.push_str(&first[last_pos..i]);
                    last_pos = i + 1;
                }
            }
            i += 1;
        }
        if last_pos != 0 {
            a += 1;
            join = " ";
            if last_pos < first.len() {
                out.push_str(&first[last_pos..]);
            }
        }
    }

    while a < args.len() {
        out.push_str(join);
        match &args[a] {
            Js::String(text) => out.push_str(text),
            value => out.push_str(&inspect(value, options)),
        }
        join = " ";
        a += 1;
    }
    out
}
