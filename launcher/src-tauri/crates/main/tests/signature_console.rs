//! The update's signature check shows no console window (bug report #786: cmd.exe opened a blank
//! one over a Ranked game). The launcher has no console, so the test lets go of its own first and
//! then runs the check's command with the stand-in program (ppo-common's node_probe, built as this
//! crate's `ppo-main-probe`) as powershell.exe in a folder put first in PATH: the console it ends up
//! in has no window. One test in its own binary: it leaves its console and changes PATH.

#![cfg(windows)]

use ppo_common::node_probe;
use ppo_main::update_signature::run_in_shell;
use std::path::{Path, PathBuf};

#[link(name = "kernel32")]
extern "system" {
    fn FreeConsole() -> i32;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_signature_check_shows_no_console_window() {
    let base = std::env::var("PPO_SPAWN_SCRATCH").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let dir = base.join(format!("main-signature-console-{}", std::process::id()));
    let bin = dir.join("bin");
    let exe = bin.join("powershell.exe");
    node_probe::install(Path::new(env!("CARGO_BIN_EXE_ppo-main-probe")), &exe, &[("stdout", "{}")]);
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    std::env::set_var("PATH", format!("{};{root}\\System32;{root}", bin.to_string_lossy()));
    // As an installed launcher: no console of its own for cmd.exe to share.
    // SAFETY: no arguments; the test's output goes on through its handles or is dropped.
    unsafe { FreeConsole() };
    let args = ["-NoProfile", "-NonInteractive", "-InputFormat", "None", "-Command", "\"Get-AuthenticodeSignature -LiteralPath 'x.exe'\""];
    let answer = run_in_shell(
        "set \"PSModulePath=\" & chcp 65001 >NUL & powershell.exe".to_owned(),
        args.iter().map(|a| a.to_string()).collect(),
        30_000,
    )
    .await;
    let seen = node_probe::take_seen(&exe);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!((answer.error, answer.stdout), (None, "{}".to_owned()));
    // (`window`, not `visible`: where Windows Terminal hosts new consoles, a console's own window is
    // a hidden stand-in and the one shown is Terminal's.)
    assert_eq!(seen["console"]["window"], false, "{}", seen["console"]);
}
