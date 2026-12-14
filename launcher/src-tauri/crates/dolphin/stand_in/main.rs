//! A stand-in for Dolphin (and EmissaryRecomp) in the tests: never the real program.
//!
//! Its own arguments come first and end at `--`; what follows is the launcher's and is only
//! recorded. The lines of a `stand-in.args` file next to the program come before them (a copy the
//! launcher starts as its Dolphin gets its arguments so):
//!
//! - `--out <file>`: writes `{ argv, env, cwd }` there as JSON (`argv`: every argument after
//!   the program, `env`: the whole environment as `[name, value]` pairs in the order given).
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
    own.extend(all[..split].iter().cloned());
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
            "--exit" => exit = value.parse().unwrap_or(0),
            "--version" => version = Some(value),
            "--edit" => edit = Some(value),
            "--from" => from.push(value),
            "--to" => to.push(value),
            _ => {}
        }
        i += 2;
    }
    if let Some(out) = out {
        let argv: Vec<String> = all.iter().map(|a| json_string(a)).collect();
        let env: Vec<String> = std::env::vars_os()
            .map(|(k, v)| format!("[{},{}]", json_string(&k.to_string_lossy()), json_string(&v.to_string_lossy())))
            .collect();
        let cwd = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let text = format!("{{\"argv\":[{}],\"env\":[{}],\"cwd\":{}}}", argv.join(","), env.join(","), json_string(&cwd));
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
    if let Some(linger) = linger {
        let started = Instant::now();
        while !Path::new(&linger).exists() && started.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    std::thread::sleep(Duration::from_millis(sleep_ms));
    std::process::exit(exit);
}
