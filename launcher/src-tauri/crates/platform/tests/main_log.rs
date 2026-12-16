//! main.log and the console, byte for byte against tests/golden/main_log.json, recorded from
//! electron-log 5.4.3 with the profile in a scratch folder and a fixed clock:
//!
//! - 110 log calls of the launcher's own: for each, the bytes added to main.log, the console's text
//!   and the console's text with terminal colours (every level, scopes, several arguments, Errors
//!   with stacks, every `util.format` placeholder, `%c` styles, objects and arrays of every depth
//!   and length, long texts, quoting, the 80 column break, the file's level filter);
//! - 19 messages as the page sends them (encoded with the bridge's codec), 7 error reports of the
//!   page (`cmd: "errorHandler"`) and 4 questions of the page (`invoke`);
//! - rotation: 25 lines with a size limit of 600 bytes, with main.log and main.old.log as they are
//!   left, and the same when main.old.log's name cannot be taken.
//!
//! The times in the file are those of the PC that recorded it; in another time zone the test
//! rewrites the expected time of the page's messages (they carry a moment, not a local time).

use ppo_platform::log::file::{archive_path, FileTransport, EOL};
use ppo_platform::log::format::{console_line, file_line};
use ppo_platform::log::renderer::{self, Outcome};
use ppo_platform::log::time::local_time;
use ppo_platform::log::{compare_levels, Arg, LocalTime, Log, LogOptions, Message, MAIN_SCOPE_LABEL_LENGTH};
use serde_json::Value;
use std::path::PathBuf;

fn golden() -> Value {
    serde_json::from_str(include_str!("golden/main_log.json")).expect("main_log.json")
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ppo-platform").join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    dir
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_else(|| panic!("{key} in {value}"))
}

fn time_of(value: &Value) -> LocalTime {
    let field = |name: &str| value[name].as_u64().unwrap() as u32;
    LocalTime {
        year: field("year") as i32,
        month: field("month"),
        day: field("day"),
        hour: field("hour"),
        minute: field("minute"),
        second: field("second"),
        millisecond: field("millisecond"),
    }
}

fn clock(t: &LocalTime) -> String {
    format!("{:02}:{:02}:{:02}.{:03}", t.hour, t.minute, t.second, t.millisecond)
}

fn stamp(t: &LocalTime) -> String {
    format!("[{}-{:02}-{:02} {}]", t.year, t.month, t.day, clock(t))
}

/// The golden file's text for this PC: its times were written in the time zone of the PC that made
/// it, the line ends are Windows's and the console's mark is Windows's `>`.
fn here(expected: &str, golden_time: &LocalTime, millis: i64, golden_eol: &str) -> String {
    let local = local_time(millis);
    let mut text = expected.to_string();
    if local != *golden_time {
        text = text.replace(&stamp(golden_time), &stamp(&local)).replace(&clock(golden_time), &clock(&local));
    }
    if let Some(body) = text.strip_suffix(golden_eol) {
        text = format!("{body}{EOL}");
    }
    text
}

fn console_here(expected: &str, golden_time: &LocalTime, millis: i64) -> String {
    let text = here(expected, golden_time, millis, "\u{0}");
    if cfg!(windows) {
        text
    } else {
        text.replacen(" >", " ›", 1)
    }
}

fn arg(value: &Value) -> Arg {
    match text(value, "$arg") {
        "undefined" => Arg::Undefined,
        "error" => Arg::Error(text(value, "stack").to_string()),
        "bigint" => Arg::BigInt(text(value, "v").to_string()),
        "json" => Arg::Json(value["v"].clone()),
        other => panic!("{other}"),
    }
}

fn differences(found: Vec<(String, String, String)>) {
    for (name, expected, actual) in &found {
        eprintln!("--- {name}\nexpected: {expected:?}\nactual:   {actual:?}\n\n{expected}\n{actual}");
    }
    assert!(found.is_empty(), "{} cases differ: {:?}", found.len(), found.iter().map(|d| &d.0).collect::<Vec<_>>());
}

#[test]
fn the_launchers_own_lines_are_the_recorded_ones() {
    let golden = golden();
    assert_eq!(text(&golden, "electronLog"), "5.4.3");
    let time = time_of(&golden["time"]);
    let eol = text(&golden, "eol");
    let cases = golden["cases"].as_array().unwrap();
    assert!(cases.len() >= 100, "{} cases", cases.len());
    let mut found = Vec::new();
    let mut written = 0;
    for case in cases {
        let name = text(case, "name");
        let level = text(case, "level");
        let scope = case["scope"].as_str();
        let label_length = case["labelLength"].as_u64().unwrap() as usize;
        let args: Vec<Arg> = case["args"].as_array().unwrap().iter().map(arg).collect();

        // The file: the line, or nothing below the file's level.
        let expected = text(case, "file");
        let actual = if compare_levels(text(case, "fileLevel"), level) {
            written += 1;
            format!("{}{eol}", file_line(&time, level, scope, label_length, &args))
        } else {
            String::new()
        };
        if actual != expected {
            found.push((format!("{name} (file)"), expected.to_string(), actual));
        }

        // The console: every line.
        let expected = console_here(case["console"][0].as_str().unwrap(), &time, 0);
        let expected = expected.replace(&clock(&local_time(0)), &clock(&time));
        let actual = console_line(&time, level, scope, label_length, &args, false);
        if actual != expected {
            found.push((format!("{name} (console)"), expected, actual));
        }
        let expected = console_here(case["consoleAnsi"][0].as_str().unwrap(), &time, 0).replace(&clock(&local_time(0)), &clock(&time));
        let actual = console_line(&time, level, scope, label_length, &args, true);
        if actual != expected {
            found.push((format!("{name} (console on a terminal)"), expected, actual));
        }
    }
    assert!(written >= 100 && written < cases.len(), "{written} of {} cases are in the file", cases.len());
    differences(found);
}

fn log_in(dir: &std::path::Path) -> Log {
    let log = Log::new(&LogOptions { file: dir.join("logs").join("main.log"), write_file: true, file_level: ppo_core::log::Level::Info, console: false });
    assert_eq!(log.label_length(), MAIN_SCOPE_LABEL_LENGTH);
    log
}

fn read(path: &std::path::Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

#[test]
fn the_pages_messages_are_written_as_the_main_process_wrote_them() {
    let golden = golden();
    let eol = text(&golden, "eol");
    let dir = scratch("page-messages");
    let log = log_in(&dir);
    let file = log.file().unwrap().path().to_path_buf();
    let cases = golden["rendererCases"].as_array().unwrap();
    assert!(cases.len() >= 15);
    let mut found = Vec::new();
    for case in cases {
        let name = text(case, "name");
        let millis = case["millis"].as_i64().unwrap();
        let time = time_of(&case["time"]);
        log.file().unwrap().set_level(text(case, "fileLevel"));
        let before = read(&file);
        assert_eq!(log.renderer_message(&case["message"]), Outcome::Logged, "{name}");
        let after = read(&file);
        assert_eq!(log.label_length(), case["labelLength"].as_u64().unwrap() as usize, "{name}");
        let actual = after[before.len()..].to_string();
        let expected = here(text(case, "file"), &time, millis, eol);
        if actual != expected {
            found.push((format!("{name} (file)"), expected, actual));
        }

        let (message, _) = renderer::log_message(&case["message"], 0).unwrap();
        assert_eq!(message.date, millis, "{name}");
        let data = message.console_data.as_ref().unwrap_or(&message.data);
        let actual = console_line(&local_time(millis), &message.level, message.scope.as_deref(), log.label_length(), data, false);
        let expected = console_here(case["console"][0].as_str().unwrap(), &time, millis);
        if actual != expected {
            found.push((format!("{name} (console)"), expected, actual));
        }
    }
    differences(found);
    let _ = std::fs::remove_dir_all(dir);
}

/// A line without its date, which for these is the moment the launcher got the message.
fn undated(lines: &str) -> String {
    assert!(lines.starts_with('[') && lines.as_bytes()[24] == b']', "{lines}");
    lines[25..].to_string()
}

#[test]
fn the_pages_error_reports_are_written_as_the_main_process_wrote_them() {
    let golden = golden();
    let eol = text(&golden, "eol");
    let dir = scratch("page-errors");
    let log = log_in(&dir);
    log.file().unwrap().set_level("silly");
    // The golden file's run had logged under this scope by then.
    log.note_scope("a_scope_longer_than_any_of_the_main_process");
    let file = log.file().unwrap().path().to_path_buf();
    let mut found = Vec::new();
    for case in golden["errorCases"].as_array().unwrap() {
        let name = text(case, "name");
        let before = read(&file);
        assert_eq!(log.renderer_message(&case["message"]), Outcome::Logged, "{name}");
        let actual = undated(&read(&file)[before.len()..]);
        let expected = undated(&here(text(case, "file"), &LocalTime { year: 0, month: 0, day: 0, hour: 0, minute: 0, second: 0, millisecond: 0 }, 0, eol));
        if actual != expected {
            found.push((name.to_string(), expected, actual));
        }
    }
    differences(found);

    // With showDialog the app is told to show the error box; not for a rejection.
    let mut message = golden["errorCases"][0]["message"].clone();
    message["showDialog"] = Value::Bool(true);
    assert_eq!(
        log.renderer_message(&message),
        Outcome::ErrorBox { title: "A JavaScript error occurred in the renderer process".into(), content: "Error: boom\n    at page.js:1:1".into() }
    );
    let mut message = golden["errorCases"][1]["message"].clone();
    message["showDialog"] = Value::Bool(true);
    assert_eq!(log.renderer_message(&message), Outcome::Logged);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_full_log_becomes_the_old_log() {
    let golden = golden();
    let eol = text(&golden, "eol");
    let time = time_of(&golden["time"]);
    let millis = golden["fixedMillis"].as_i64().unwrap();
    let rotation = &golden["rotation"];
    let dir = scratch("rotation");
    let path = dir.join("rotation").join("main.log");
    let transport = FileTransport::with_max_size(path.clone(), "silly", rotation["maxSize"].as_u64().unwrap());
    let label_length = rotation["labelLength"].as_u64().unwrap() as usize;
    for line in rotation["lines"].as_array().unwrap() {
        let message = Message { level: "info".into(), scope: Some("dolphin/manager".into()), date: millis, data: vec![Arg::text(line.as_str().unwrap())], console_data: None, page: None };
        transport.write(&message, label_length, &|problem, error| panic!("{problem}: {error:?}"));
    }
    let localize = |expected: &str| {
        let local = local_time(millis);
        expected.replace(&stamp(&time), &stamp(&local)).replace(eol, EOL)
    };
    assert_eq!(read(&path), localize(text(rotation, "main")));
    assert_eq!(read(&archive_path(&path)), localize(text(rotation, "old")));
    assert_eq!(archive_path(&path).file_name().unwrap(), "main.old.log");
    let _ = std::fs::remove_dir_all(dir);
}

// Windows' answer: the golden file was made on Windows, and the end that is kept is the file's last
// bytes, so with one-byte line ends it starts two bytes earlier in the text (packaging/linux/README.md).
#[cfg(windows)]
#[test]
fn a_log_that_cannot_take_its_old_name_keeps_its_end() {
    let golden = golden();
    let eol = text(&golden, "eol");
    let time = time_of(&golden["time"]);
    let millis = golden["fixedMillis"].as_i64().unwrap();
    let dir = scratch("blocked");
    let path = dir.join("blocked").join("main.log");
    // main.old.log's name is a folder with something in it.
    std::fs::create_dir_all(archive_path(&path).join("inside")).unwrap();
    let transport = FileTransport::with_max_size(path.clone(), "silly", golden["blocked"]["maxSize"].as_u64().unwrap());
    let label_length = golden["rotation"]["labelLength"].as_u64().unwrap() as usize;
    let reports = std::cell::RefCell::new(Vec::new());
    for line in golden["rotation"]["lines"].as_array().unwrap() {
        let message = Message::new("info", Some("dolphin/manager".into()), millis, vec![Arg::text(line.as_str().unwrap())]);
        transport.write(&message, label_length, &|problem, _| reports.borrow_mut().push(problem.to_string()));
    }
    let expected = text(&golden["blocked"], "main").replace(&stamp(&time), &stamp(&local_time(millis))).replace(eol, EOL);
    assert_eq!(read(&path), expected);
    assert!(!reports.borrow().is_empty());
    assert!(reports.borrow().iter().all(|problem| problem == "Could not rotate log"), "{:?}", reports.borrow());
    assert!(archive_path(&path).is_dir());
    let _ = std::fs::remove_dir_all(dir);
}

// The same with main.old.log a file another program (a log viewer) holds open shared for delete:
// libuv's rename (MoveFileExW, ppo-common's `node_fs::rename_sync`) cannot replace it, so the log
// keeps its end as above. Rust's rename (POSIX semantics) replaced it.
#[cfg(windows)]
#[test]
fn a_log_whose_old_log_another_program_has_open_keeps_its_end() {
    use std::os::windows::fs::OpenOptionsExt;
    let golden = golden();
    let eol = text(&golden, "eol");
    let time = time_of(&golden["time"]);
    let millis = golden["fixedMillis"].as_i64().unwrap();
    let dir = scratch("old-held");
    let path = dir.join("old-held").join("main.log");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(archive_path(&path), "an older log").unwrap();
    // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
    let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2 | 4).open(archive_path(&path)).unwrap();
    let transport = FileTransport::with_max_size(path.clone(), "silly", golden["blocked"]["maxSize"].as_u64().unwrap());
    let label_length = golden["rotation"]["labelLength"].as_u64().unwrap() as usize;
    let reports = std::cell::RefCell::new(Vec::new());
    for line in golden["rotation"]["lines"].as_array().unwrap() {
        let message = Message::new("info", Some("dolphin/manager".into()), millis, vec![Arg::text(line.as_str().unwrap())]);
        transport.write(&message, label_length, &|problem, _| reports.borrow_mut().push(problem.to_string()));
    }
    drop(held);
    let expected = text(&golden["blocked"], "main").replace(&stamp(&time), &stamp(&local_time(millis))).replace(eol, EOL);
    assert_eq!(read(&path), expected);
    assert!(!reports.borrow().is_empty());
    assert!(reports.borrow().iter().all(|problem| problem == "Could not rotate log"), "{:?}", reports.borrow());
    assert_eq!(read(&archive_path(&path)), "an older log");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_pages_question_is_answered_as_the_main_process_answered_it() {
    let golden = golden();
    let eol = text(&golden, "eol");
    let dir = scratch("page-question");
    let log = log_in(&dir);
    log.file().unwrap().set_level("silly");
    log.note_scope("a_scope_longer_than_any_of_the_main_process");
    let file = log.file().unwrap().path().to_path_buf();
    let invokes = golden["invokes"].as_array().unwrap();
    assert_eq!(invokes.len(), 4);
    for case in invokes {
        let before = read(&file);
        let answer = log.renderer_invoke(&case["payload"]);
        assert_eq!(serde_json::to_string(&answer).unwrap(), serde_json::to_string(&case["answer"]).unwrap(), "{}", case["payload"]);
        let written = read(&file)[before.len()..].to_string();
        let expected = text(case, "file");
        if expected.is_empty() {
            assert_eq!(written, "");
        } else {
            assert_eq!(undated(&written), undated(&expected.replace(eol, EOL)));
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_log_is_where_every_scope_writes() {
    use ppo_core::log::{Level, Line, Sink};
    let dir = scratch("sink");
    // A released launcher's file takes warnings and errors.
    let options = LogOptions { file: dir.join("logs").join("main.log"), write_file: true, file_level: ppo_platform::log::file_level(false, false), console: false };
    let log = Log::new(&options);
    let file = log.file().unwrap().path().to_path_buf();
    assert!(!file.exists(), "the file is made with its first line");
    log.write(&Line { level: Level::Info, scope: "accounts", text: "not in the file".into() });
    // The file is made when a line first passes the level.
    assert!(!file.exists());
    let before = local_time(ppo_platform::log::time::now_millis());
    log.write(&Line { level: Level::Warn, scope: "dolphin/manager", text: "Dolphin exit code: 0".into() });
    log.write(&Line { level: Level::Error, scope: "", text: "Could not clear temp folder on startup due to:\n      EBUSY".into() });
    let text = read(&file);
    // Two lines, each ended by the system's line end. (Split at the first line end and the last,
    // not at every one: on macOS and Linux the line break inside the second text is one too.)
    let (first, second) = text.split_once(EOL).unwrap_or_else(|| panic!("{text:?}"));
    let second = second.strip_suffix(EOL).unwrap_or_else(|| panic!("{text:?}"));
    assert_eq!(&first[25..], " [warn]  (dolphin/manager)              Dolphin exit code: 0");
    // A line break inside a text is written as it is; only the line's own end is the system's.
    assert_eq!(&second[25..], format!(" [error]{} Could not clear temp folder on startup due to:\n      EBUSY", " ".repeat(31)));
    assert_eq!(&first[..12], &stamp(&before)[..12]);

    // An error nothing caught, as the error handler writes it.
    log.unhandled("Unhandled", "Error: index out of bounds\n    at crates/x/src/lib.rs:10:5");
    let last = read(&file)[text.len()..].to_string();
    let last = last.strip_suffix(EOL).unwrap_or_else(|| panic!("{last:?}"));
    assert_eq!(&last[25..], format!(" [error]{} Unhandled Error: index out of bounds\n    at crates/x/src/lib.rs:10:5", " ".repeat(31)));

    // A log that writes no file: the console only.
    let quiet = Log::new(&LogOptions { file: dir.join("quiet").join("main.log"), write_file: false, ..options });
    assert!(quiet.file().is_none());
    quiet.write(&Line { level: Level::Error, scope: "accounts", text: "nowhere".into() });
    assert!(!dir.join("quiet").exists());
    let _ = std::fs::remove_dir_all(dir);
}
