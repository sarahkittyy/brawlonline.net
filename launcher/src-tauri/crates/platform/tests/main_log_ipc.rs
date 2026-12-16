//! The log's `ipc` transport: what it sends the pages, against the messages recorded from
//! electron-log 5.4.3 (tests/golden/main_log.json, the `ipc` of each case and `ipcCases`: messages
//! of the page that are not its logger's, a `__proto__` key, falsy values, index keys, data deeper
//! than the transport's depth 3, and a call below the file's level).

use ppo_platform::log::{ipc, Arg, Log, LogOptions, Message};
use serde_json::Value;
use std::sync::{Arc, Mutex};

fn golden() -> Value {
    serde_json::from_str(include_str!("golden/main_log.json")).expect("main_log.json")
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_else(|| panic!("{key} in {value}"))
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

/// A log that keeps what its ipc transport sends.
fn capturing() -> (Log, Arc<Mutex<Vec<Value>>>) {
    let log = Log::new(&LogOptions { file: "unused".into(), write_file: false, file_level: ppo_core::log::Level::Info, console: false });
    let sent = Arc::new(Mutex::new(Vec::new()));
    let keep = sent.clone();
    log.set_ipc(Some(Arc::new(move |value| keep.lock().unwrap().push(value))));
    (log, sent)
}

fn take(sent: &Arc<Mutex<Vec<Value>>>) -> Vec<Value> {
    std::mem::take(&mut *sent.lock().unwrap())
}

/// The date of messages the launcher dated when it got them (the recording's clock was fixed).
fn dated(mut values: Vec<Value>, millis: i64) -> Vec<Value> {
    for value in &mut values {
        value["date"]["v"] = Value::from(millis);
    }
    values
}

fn check(found: &mut Vec<String>, name: &str, expected: &Value, actual: Vec<Value>) {
    let actual = Value::Array(actual);
    // Key order included: the page's logger reads the message's keys as they were sent.
    if let Some(difference) = ppo_common::testing::json_difference(&actual, expected) {
        found.push(format!("--- {name}: {difference}\nexpected: {expected}\nactual:   {actual}"));
    }
}

#[test]
fn the_pages_are_sent_the_recorded_messages() {
    let golden = golden();
    let fixed = golden["fixedMillis"].as_i64().unwrap();
    let (log, sent) = capturing();
    let mut found = Vec::new();

    // Every call of the launcher's own, whatever the file's level.
    let cases = golden["cases"].as_array().unwrap();
    for case in cases {
        let level = text(case, "level");
        let args: Vec<Arg> = case["args"].as_array().unwrap().iter().map(arg).collect();
        log.process_message(&Message::new(level, case["scope"].as_str().map(String::from), fixed, args), level);
        check(&mut found, text(case, "name"), &case["ipc"], take(&sent));
    }
    assert!(cases.iter().all(|case| case["ipc"].as_array().unwrap().len() == 1));

    // The page's own messages are not sent back.
    for case in golden["rendererCases"].as_array().unwrap() {
        log.renderer_message(&case["message"]);
        check(&mut found, text(case, "name"), &case["ipc"], take(&sent));
    }

    // The page's error reports are logged by the launcher, and sent.
    for case in golden["errorCases"].as_array().unwrap() {
        log.renderer_message(&case["message"]);
        check(&mut found, text(case, "name"), &case["ipc"], dated(take(&sent), fixed));
    }

    for case in golden["ipcCases"].as_array().unwrap() {
        let name = text(case, "name");
        match case.get("page") {
            Some(page) => {
                log.renderer_message(page);
                let actual = take(&sent);
                // A message without a date is dated when it arrives.
                let actual = if page.get("date").is_some() { actual } else { dated(actual, fixed) };
                check(&mut found, name, &case["ipc"], actual);
            }
            None => {
                let level = text(case, "level");
                let args: Vec<Arg> = case["args"].as_array().unwrap().iter().map(arg).collect();
                log.process_message(&Message::new(level, case["scope"].as_str().map(String::from), fixed, args), level);
                check(&mut found, name, &case["ipc"], take(&sent));
            }
        }
    }

    // The page's question: an unknown one is logged, and sent.
    for case in golden["invokes"].as_array().unwrap() {
        log.renderer_invoke(&case["payload"]);
        check(&mut found, &case["payload"].to_string(), &case["ipc"], dated(take(&sent), fixed));
    }

    for difference in &found {
        eprintln!("{difference}");
    }
    assert!(found.is_empty(), "{} cases differ", found.len());

    // Off: nothing is sent.
    log.set_ipc(None);
    log.process_message(&Message::new("info", None, fixed, vec!["x".into()]), "info");
    assert!(take(&sent).is_empty());
}

#[test]
fn the_transport_is_on_unpackaged_outside_development() {
    assert!(ipc::transport_on(false, false));
    assert!(!ipc::transport_on(true, false));
    assert!(!ipc::transport_on(false, true));
    assert_eq!(ipc::CHANNEL, "__ELECTRON_LOG_IPC__");
}
