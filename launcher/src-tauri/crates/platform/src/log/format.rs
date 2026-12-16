//! A log line from a log call, in main.log's line format (electron-log 5.4.3's): the transforms of its file transport
//! (`removeStyles, format, concatFirstStringElements, toString`) and Node's `util.format`.

use super::inspect::{format_with_options, InspectOptions, Js};
use super::time::LocalTime;
use crate::js::pad_end;

/// One argument of a log call.
#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    /// `undefined`.
    Undefined,
    /// Anything JSON can say: a string, a number, a boolean, null, an array, a plain object. Inside
    /// it, write what electron-log's pass through JSON leaves of a JavaScript value: a Date as its
    /// ISO string, an Error as its stack, a Map as an object and a Set as an array, NaN and
    /// Infinity as null; leave out a key whose value is `undefined`.
    Json(serde_json::Value),
    /// An Error: its `stack` (`"Error: message\n    at ..."`). A Rust error has no JavaScript
    /// stack: give `"<name>: <message>"`, the stack's first line.
    Error(String),
    /// A BigInt, by its digits (written `123n`).
    BigInt(String),
}

impl Arg {
    pub fn text(text: impl Into<String>) -> Arg {
        Arg::Json(serde_json::Value::String(text.into()))
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Arg::Json(serde_json::Value::String(text)) => Some(text),
            _ => None,
        }
    }
}

impl From<&str> for Arg {
    fn from(text: &str) -> Arg {
        Arg::text(text)
    }
}

impl From<String> for Arg {
    fn from(text: String) -> Arg {
        Arg::text(text)
    }
}

impl From<serde_json::Value> for Arg {
    fn from(value: serde_json::Value) -> Arg {
        Arg::Json(value)
    }
}

const ANSI_COLORS: &[(&str, &str)] = &[
    ("unset", "\x1b[0m"),
    ("black", "\x1b[30m"),
    ("red", "\x1b[31m"),
    ("green", "\x1b[32m"),
    ("yellow", "\x1b[33m"),
    ("blue", "\x1b[34m"),
    ("magenta", "\x1b[35m"),
    ("cyan", "\x1b[36m"),
    ("white", "\x1b[37m"),
    ("gray", "\x1b[90m"),
];

/// electron-log's styleToAnsi: `color: red` is red's escape code, anything unknown is nothing.
fn style_to_ansi(style: &str) -> &'static str {
    // style.replace(/color:\s*(\w+).*/, '$1').toLowerCase()
    let color = match style.find("color:") {
        Some(at) => {
            let after = style[at + 6..].trim_start_matches(ppo_common::js::is_white_space);
            let word: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            if word.is_empty() {
                style.to_string()
            } else {
                // The rest of the line goes with the match; what stood before "color:" stays.
                let line_end = after.find(['\n', '\r', '\u{2028}', '\u{2029}']).map_or("", |end| &after[end..]);
                format!("{}{word}{line_end}", &style[..at])
            }
        }
        None => style.to_string(),
    }
    .to_lowercase();
    ANSI_COLORS.iter().find(|(name, _)| *name == color).map_or("", |(_, code)| code)
}

/// electron-log's transformStyles: a `%c` in a text takes the argument it stands for when that is a
/// text (a CSS style, as for the browser's console); the style goes, or becomes its ANSI colour.
pub fn transform_styles(data: Vec<Arg>, ansi: bool) -> Vec<Arg> {
    let mut found_styles = vec![false; data.len()];
    let mut result = Vec::with_capacity(data.len());
    for index in 0..data.len() {
        if found_styles[index] {
            continue;
        }
        let Some(item) = data[index].as_str() else {
            result.push(data[index].clone());
            continue;
        };
        let mut value_index = index;
        let mut style_applied = false;
        let mut out = String::with_capacity(item.len());
        let mut rest = item;
        // item.replace(/%[1cdfiOos]/g, ...)
        while let Some(at) = rest.find('%') {
            let directive = rest[at + 1..].chars().next().filter(|c| "1cdfiOos".contains(*c));
            let Some(directive) = directive else {
                out.push_str(&rest[..at + 1]);
                rest = &rest[at + 1..];
                continue;
            };
            out.push_str(&rest[..at]);
            rest = &rest[at + 2..];
            value_index += 1;
            let style = if directive == 'c' { data.get(value_index).and_then(Arg::as_str) } else { None };
            match style {
                Some(style) => {
                    found_styles[value_index] = true;
                    style_applied = true;
                    if ansi {
                        out.push_str(style_to_ansi(style));
                    }
                }
                None => {
                    out.push('%');
                    out.push(directive);
                }
            }
        }
        out.push_str(rest);
        if style_applied && ansi {
            out.push_str("\x1b[0m");
        }
        result.push(Arg::text(out));
    }
    result
}

/// What electron-log's `toString` transform hands `util.format` for one argument: the argument
/// after `JSON.parse(JSON.stringify(item, serializer))`.
fn simplify(arg: &Arg) -> Js {
    match arg {
        Arg::Undefined => Js::Undefined,
        Arg::Json(value) => Js::from_json(value),
        Arg::Error(stack) => Js::String(stack.clone()),
        // JSON.stringify refuses a BigInt, and the argument goes to util.format as it is.
        Arg::BigInt(digits) => Js::Raw(format!("{digits}n")),
    }
}

/// The text of a log call in main.log, after the line's date, level and scope: the arguments as
/// electron-log's file transport and `util.format` (`inspectOptions: { depth: 5 }`) write them.
///
/// A call with one text argument is that text. This is for the others:
/// `LOG.error(format_text(&["Could not close the netplay Dolphin on quit:".into(), Arg::Error(..)]))`
/// writes the line `log.error("Could not ...:", err)` wrote.
pub fn format_text(args: &[Arg]) -> String {
    let data = transform_styles(args.to_vec(), false);
    let simplified: Vec<Js> = data.iter().map(simplify).collect();
    format_with_options(InspectOptions { depth: 5, show_hidden: false }, &simplified)
}

/// The "(ipc)" line of what an endpoint's handler threw (`log.error(err)`): an Error as
/// its stack (here its first line: a Rust error has no JavaScript stack), an object or an array
/// as `util.inspect` writes it (`{ code: 'SQLITE_MISMATCH' }`), anything else as its text
/// (tests/golden/ipc_rejection.json).
pub fn ipc_rejection_line(err: &ppo_ipc::IpcError) -> String {
    if let Some(value) = &err.thrown {
        return format_text(&[Arg::Json(value.clone())]);
    }
    if err.name.is_empty() {
        return err.message.clone();
    }
    format_text(&[Arg::Error(err.js_string())])
}

fn date_and_time(t: &LocalTime) -> (String, String) {
    (
        format!("{}-{:02}-{:02}", t.year, t.month, t.day),
        format!("{:02}:{:02}:{:02}.{:03}", t.hour, t.minute, t.second, t.millisecond),
    )
}

/// electron-log's formatScope: ` (label)` padded to the longest label, or that many spaces for the
/// unscoped log.
fn scope_text(scope: Option<&str>, label_length: usize) -> String {
    match scope.filter(|label| !label.is_empty()) {
        None if label_length > 0 => " ".repeat(label_length + 3),
        None => String::new(),
        Some(label) => pad_end(&format!(" ({label})"), label_length + 3),
    }
}

/// What stands before a line's text in the file: `[{y}-{m}-{d} {h}:{i}:{s}.{ms}] [{level}]{scope}`,
/// the level's `]` padded to six characters.
pub fn file_prefix(time: &LocalTime, level: &str, scope: Option<&str>, label_length: usize) -> String {
    let (date, clock) = date_and_time(time);
    format!("[{date} {clock}] [{}{}", pad_end(&format!("{level}]"), 6), scope_text(scope, label_length))
}

/// A line of the file transport, without its line end.
pub fn file_line(time: &LocalTime, level: &str, scope: Option<&str>, label_length: usize, data: &[Arg]) -> String {
    let prefix = file_prefix(time, level, scope, label_length);
    line_of(prefix, transform_styles(data.to_vec(), false), InspectOptions { depth: 5, show_hidden: false })
}

/// electron-log's concatFirstStringElements and `util.format` over a prefix and the arguments.
fn line_of(prefix: String, data: Vec<Arg>, options: InspectOptions) -> String {
    let mut args: Vec<Js> = Vec::with_capacity(data.len() + 1);
    let mut rest = data.iter();
    // The prefix and a first text argument become one text, unless the prefix itself holds a
    // placeholder (a scope's label could).
    let has_placeholder = prefix.match_indices('%').any(|(at, _)| prefix[at + 1..].chars().next().is_some_and(|c| "1cdfiOos".contains(c)));
    match data.first().and_then(Arg::as_str) {
        Some(first) if !has_placeholder => {
            args.push(Js::String(format!("{prefix} {first}")));
            rest.next();
        }
        _ => args.push(Js::String(prefix)),
    }
    args.extend(rest.map(simplify));
    format_with_options(options, &args)
}

/// What the console transport hands `console.info` and its like, as one text: the time, the scope,
/// `>` (`›` off Windows) and the arguments, as Node's console writes them (objects two levels deep).
/// With `ansi`, the time and scope are in the level's colour, as on a terminal.
pub fn console_line(time: &LocalTime, level: &str, scope: Option<&str>, label_length: usize, data: &[Arg], ansi: bool) -> String {
    let separator = if cfg!(windows) { ">" } else { "›" };
    let color = match level {
        "error" => "red",
        "warn" => "yellow",
        "info" => "cyan",
        "debug" | "silly" => "gray",
        _ => "unset",
    };
    let (_, clock) = date_and_time(time);
    // '%c{h}:{i}:{s}.{ms}{scope}%c > {text}', its two styles first among the arguments.
    let mut all = vec![
        Arg::text(format!("%c{clock}{}%c {separator}", scope_text(scope, label_length))),
        Arg::text(format!("color:{color}")),
        Arg::text("color:unset"),
    ];
    all.extend(data.iter().cloned());
    let mut styled = transform_styles(all, ansi).into_iter();
    let prefix = match styled.next() {
        Some(Arg::Json(serde_json::Value::String(prefix))) => prefix,
        _ => String::new(),
    };
    // The console transport passes the whole list through JSON: undefined becomes null.
    let data: Vec<Arg> = styled.map(|arg| if arg == Arg::Undefined { Arg::Json(serde_json::Value::Null) } else { arg }).collect();
    line_of(prefix, data, InspectOptions { depth: 2, show_hidden: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIME: LocalTime = LocalTime { year: 2026, month: 12, day: 13, hour: 10, minute: 4, second: 5, millisecond: 78 };

    #[test]
    fn a_line_has_its_date_level_and_padded_scope() {
        assert_eq!(
            file_line(&TIME, "warn", Some("dolphin/manager"), 28, &["Dolphin exit code: 0".into()]),
            "[2026-12-13 10:04:05.078] [warn]  (dolphin/manager)              Dolphin exit code: 0"
        );
        assert_eq!(
            file_line(&TIME, "error", None, 28, &["x".into()]),
            format!("[2026-12-13 10:04:05.078] [error]{} x", " ".repeat(31))
        );
        assert_eq!(file_line(&TIME, "info", None, 0, &["x".into()]), "[2026-12-13 10:04:05.078] [info]  x");
        assert_eq!(file_line(&TIME, "verbose", Some("a"), 0, &["x".into()]), "[2026-12-13 10:04:05.078] [verbose] (a) x");
    }

    #[test]
    fn one_text_is_written_as_it_is() {
        assert_eq!(format_text(&["100% done %s %d %%".into()]), "100% done %s %d %%");
        assert_eq!(format_text(&["a".into(), "b".into(), Arg::Undefined, Arg::Json(serde_json::json!(5))]), "a b undefined 5");
    }
}
