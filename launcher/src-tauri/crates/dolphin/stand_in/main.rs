//! A stand-in for Dolphin (and EmissaryRecomp) in the tests: never the real program.
//!
//! Its own arguments come first and end at `--`; what follows is the launcher's and is only
//! recorded. The lines of a `stand-in.args` file next to the program come before them (a copy the
//! launcher starts as its Dolphin gets its arguments so):
//!
//! - `--out <file>`: writes `{ argv, env, cwd, cmdline }` there as JSON (`argv`: every argument after
//!   the program, `env`: the whole environment as `[name, value]` pairs in the order given,
//!   `cmdline`: the command line as the process got it, `GetCommandLineW` on Windows).
//! - `--stderr <text>`: writes the text to stderr (may be given several times; each is a write).
//! - `--version <text>`: prints the text and a line feed on stdout and exits 0 (Dolphin's `--version`
//!   is looked for anywhere in the launcher's arguments).
//! - `--online <dir>`: answers the launcher's quit-if-idle request there (`--answer closing`,
//!   `in-game` or `none`) and exits after answering `closing`.
//! - `--linger <file>`: runs until the file exists (or it is ended).
//! - `--sleep <ms>`: waits that long before exiting.
//! - `--exit <code>`: its exit code (0 by default).
//! - `--edit <file>` with `--from <text> --to <text>` (several): replaces those texts in the file
//!   when it starts, as Dolphin writes its settings.
//! - `--out` is not written by a run that answers `--version` (the launcher's version probe).
//! - `--play <file>`: a playback Dolphin, until the file exists: each new `commandId` of the comm
//!   file (`-i <comm>`, else `BRAWL_ONLINE_REPLAY_COMM`) is answered in `<comm>.status.json` with
//!   `{commandId, playing: true}`, or with `--refuse <error>`, `{commandId, needsPlayAnyway: true,
//!   error}` for an id that does not end in `+anyway`; with `--render ended|error`, a `render` request
//!   is answered `{commandId, state}` (`ended` writes "video" to its `output` first; `error` adds an
//!   `error` text); with `--status <text>`, every id is answered with that text as it is, each
//!   `$id` in it replaced by the id.
// A test's stand-in on the test's own drive: std's metadata calls are fine here (clippy.toml).
#![allow(clippy::disallowed_methods)]

use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The command line as the process got it.
#[cfg(windows)]
fn command_line() -> String {
    // SAFETY: GetCommandLineW gives the process's NUL-terminated command line, alive as long as it is.
    unsafe {
        let p = windows_sys::Win32::System::Environment::GetCommandLineW();
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
}

#[cfg(not(windows))]
fn command_line() -> String {
    std::env::args().collect::<Vec<_>>().join(" ")
}

fn main() {
    let all: Vec<String> = std::env::args().skip(1).collect();
    let split = all.iter().position(|a| a == "--").unwrap_or(all.len());
    // A copy started by the launcher itself gets no own arguments: they are the lines of
    // `stand-in.args` next to it, when there is one.
    let mut own: Vec<String> = std::env::current_exe()
        .ok()
        .and_then(|exe| std::fs::read_to_string(exe.with_file_name("stand-in.args")).ok())
        .map(|text| text.lines().map(str::to_owned).filter(|line| !line.is_empty()).collect())
        .unwrap_or_default();
    // (Without a `--`, a copy with such a file has only the launcher's arguments: `--version` among them is
    // the launcher's probe, not the stand-in's own option.)
    if split < all.len() || own.is_empty() {
        own.extend(all[..split].iter().cloned());
    }
    let own = &own[..];
    let mut out = None;
    let mut stderr = Vec::new();
    let mut online = None;
    let mut answer = "closing".to_owned();
    let mut linger = None;
    let mut sleep_ms = 0u64;
    let mut exit = 0i32;
    let mut version = None;
    let mut edit: Option<String> = None;
    let mut from: Vec<String> = Vec::new();
    let mut to: Vec<String> = Vec::new();
    let mut play: Option<String> = None;
    let mut refuse: Option<String> = None;
    let mut render: Option<String> = None;
    let mut status_text: Option<String> = None;
    let mut i = 0;
    while i + 1 < own.len() + 1 && i < own.len() {
        let value = own.get(i + 1).cloned().unwrap_or_default();
        match own[i].as_str() {
            "--out" => out = Some(value),
            "--stderr" => stderr.push(value),
            "--online" => online = Some(value),
            "--answer" => answer = value,
            "--linger" => linger = Some(value),
            "--sleep" => sleep_ms = value.parse().unwrap_or(0),
            // (A Windows exit code is a DWORD: 3221225477 is the process's 0xC0000005.)
            "--exit" => exit = value.parse::<i64>().map(|c| c as u32 as i32).unwrap_or(0),
            "--version" => version = Some(value),
            "--edit" => edit = Some(value),
            "--from" => from.push(value),
            "--to" => to.push(value),
            "--play" => play = Some(value),
            "--refuse" => refuse = Some(value),
            "--render" => render = Some(value),
            "--status" => status_text = Some(value),
            _ => {}
        }
        i += 2;
    }
    let probe = version.is_some() && all.iter().any(|a| a == "--version");
    if let Some(out) = out.filter(|_| !probe) {
        let argv: Vec<String> = all.iter().map(|a| json_string(a)).collect();
        let env: Vec<String> = std::env::vars_os()
            .map(|(k, v)| format!("[{},{}]", json_string(&k.to_string_lossy()), json_string(&v.to_string_lossy())))
            .collect();
        let cwd = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let text = format!(
            "{{\"argv\":[{}],\"env\":[{}],\"cwd\":{},\"cmdline\":{}}}",
            argv.join(","),
            env.join(","),
            json_string(&cwd),
            json_string(&command_line())
        );
        std::fs::write(out, text).unwrap();
    }
    if let Some(version) = version {
        if all.iter().any(|a| a == "--version") {
            println!("{version}");
            std::process::exit(0);
        }
    }
    // (As Dolphin saves its settings: before it goes.)
    if let Some(edit) = &edit {
        if let Ok(mut text) = std::fs::read_to_string(edit) {
            for (a, b) in from.iter().zip(&to) {
                text = text.replace(a.as_str(), b);
            }
            let _ = std::fs::write(edit, text);
        }
    }
    for text in &stderr {
        let mut err = std::io::stderr();
        let _ = err.write_all(text.as_bytes());
        let _ = err.flush();
        std::thread::sleep(Duration::from_millis(20));
    }
    if let Some(dir) = online {
        let request = Path::new(&dir).join("quit-if-idle.json");
        let answer_file = Path::new(&dir).join("quit-if-idle-answer.json");
        let started = Instant::now();
        loop {
            if let Ok(text) = std::fs::read_to_string(&request) {
                let id = text.split("\"id\":\"").nth(1).and_then(|rest| rest.split('"').next()).unwrap_or("").to_owned();
                let forced = text.contains("\"force\":true");
                let result = if answer == "in-game" && forced { "closing".to_owned() } else { answer.clone() };
                let _ = std::fs::remove_file(&request);
                if result != "none" {
                    let tmp = answer_file.with_extension("tmp");
                    let _ = std::fs::write(&tmp, format!("{{\"version\":1,\"id\":{},\"result\":{}}}", json_string(&id), json_string(&result)));
                    let _ = std::fs::rename(&tmp, &answer_file);
                }
                if result == "closing" {
                    std::thread::sleep(Duration::from_millis(sleep_ms));
                    std::process::exit(exit);
                }
            }
            if let Some(linger) = &linger {
                if Path::new(linger).exists() {
                    break;
                }
            }
            if started.elapsed() > Duration::from_secs(120) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        std::process::exit(exit);
    }
    if let Some(until) = play {
        // The comm file: `-i <file>` among the launcher's arguments, else BRAWL_ONLINE_REPLAY_COMM.
        let comm = all
            .iter()
            .position(|a| a == "-i")
            .and_then(|i| all.get(i + 1).cloned())
            .or_else(|| std::env::var("BRAWL_ONLINE_REPLAY_COMM").ok());
        let started = Instant::now();
        let mut answered = String::new();
        while !Path::new(&until).exists() && started.elapsed() < Duration::from_secs(120) {
            if let Some(comm) = &comm {
                let request = std::fs::read_to_string(comm)
                    .ok()
                    .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                    .unwrap_or_default();
                let id = request["commandId"].as_str().map(str::to_owned);
                if let Some(id) = id.filter(|id| *id != answered) {
                    let status = match &refuse {
                        _ if request["mode"] == "render" && render.is_some() => {
                            let state = render.clone().unwrap_or_default();
                            if state == "ended" {
                                if let Some(output) = request["output"].as_str() {
                                    let _ = std::fs::write(output, "video");
                                }
                                serde_json::json!({ "commandId": id, "state": state })
                            } else {
                                serde_json::json!({ "commandId": id, "state": state, "error": "The stand-in could not render it." })
                            }
                        }
                        Some(error) if !id.ends_with("+anyway") => {
                            serde_json::json!({ "commandId": id, "needsPlayAnyway": true, "error": error })
                        }
                        _ => serde_json::json!({ "commandId": id, "playing": true }),
                    };
                    let text = match &status_text {
                        Some(text) => text.replace("$id", &id),
                        None => status.to_string(),
                    };
                    let file = format!("{comm}.status.json");
                    let tmp = format!("{file}.tmp");
                    let _ = std::fs::write(&tmp, text);
                    let _ = std::fs::rename(&tmp, &file);
                    answered = id;
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        std::process::exit(exit);
    }
    if let Some(linger) = linger {
        let started = Instant::now();
        while !Path::new(&linger).exists() && started.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    std::thread::sleep(Duration::from_millis(sleep_ms));
    std::process::exit(exit);
}
