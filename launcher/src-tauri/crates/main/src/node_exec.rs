//! Node's `child_process.execFile(file, args, options, callback)` as the main module uses it: the
//! program's output as text, and the error Node makes of a failed start, an exit code, the time
//! limit and too much output. Not a file of the TypeScript.

use ppo_common::node_error::code_of;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;

#[derive(Debug, Clone, Default)]
pub struct ExecOptions {
    /// `timeout`: the program is ended after this long (0: never).
    pub timeout_ms: u64,
    /// `maxBuffer`: the most output read from either pipe.
    pub max_buffer: usize,
    /// `windowsHide`: no console window on Windows.
    pub windows_hide: bool,
}

/// What the callback gets: `err?.message`, `stdout`, `stderr`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOutcome {
    pub error: Option<String>,
    pub stdout: String,
    pub stderr: String,
}

/// Reads `pipe` to its end, or to `max` bytes: true when there was more.
async fn read_capped(pipe: &mut (impl AsyncReadExt + Unpin), out: &mut Vec<u8>, max: usize) -> bool {
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        match pipe.read(&mut buffer).await {
            Ok(0) | Err(_) => return false,
            Ok(n) => {
                if out.len() + n > max {
                    out.extend_from_slice(&buffer[..max - out.len()]);
                    return true;
                }
                out.extend_from_slice(&buffer[..n]);
            }
        }
    }
}

/// `child.kill()`: SIGTERM, or the process ended on Windows.
fn kill(child: &mut tokio::process::Child) {
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        // SAFETY: a signal to a child that has not been waited for.
        unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        return;
    }
    let _ = child.start_kill();
}

pub async fn exec_file(file: &str, args: &[String], options: ExecOptions) -> ExecOutcome {
    let mut command = tokio::process::Command::new(file);
    command.args(args);
    let mut command_line = file.to_string();
    if !args.is_empty() {
        command_line.push(' ');
        command_line.push_str(&args.join(" "));
    }
    run(command, file, command_line, options).await
}

/// `execFile(command, { shell: true, ...options })`: the command line as the shell reads it
/// (`cmd.exe /d /s /c "<command>"` on Windows, `/bin/sh -c <command>` elsewhere).
pub async fn exec_shell(command_line: &str, options: ExecOptions) -> ExecOutcome {
    #[cfg(windows)]
    let (shell, command) = {
        // process.env.comspec || "cmd.exe"
        let shell = std::env::var("comspec").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "cmd.exe".to_string());
        let mut command = tokio::process::Command::new(&shell);
        // (windowsVerbatimArguments: the line is not quoted again.)
        command.raw_arg(format!("/d /s /c \"{command_line}\""));
        (shell, command)
    };
    #[cfg(not(windows))]
    let (shell, command) = {
        let shell = "/bin/sh".to_string();
        let mut command = tokio::process::Command::new(&shell);
        command.arg("-c").arg(command_line);
        (shell, command)
    };
    run(command, &shell, command_line.to_string(), options).await
}

/// Runs `command`; `file` is the program named when it cannot start, `command_line` the text of "Command failed".
async fn run(mut command: tokio::process::Command, file: &str, command_line: String, options: ExecOptions) -> ExecOutcome {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(windows)]
    if options.windows_hide {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            return ExecOutcome { error: Some(format!("spawn {file} {}", code_of(&err))), stdout: String::new(), stderr: String::new() }
        }
    };
    // (Node leaves the program's input open until it ends.)
    let stdin = child.stdin.take();
    let mut stdout_pipe = child.stdout.take().expect("a piped stdout");
    let mut stderr_pipe = child.stderr.take().expect("a piped stderr");
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let mut overflow: Option<&'static str> = None;
    let mut stopped = false;
    {
        let read_both = async {
            let out = read_capped(&mut stdout_pipe, &mut stdout, options.max_buffer);
            let err = read_capped(&mut stderr_pipe, &mut stderr, options.max_buffer);
            tokio::pin!(out, err);
            let (mut out_over, mut err_over) = (None, None);
            // Either pipe past the limit ends the run at once.
            while (out_over.is_none() || err_over.is_none()) && out_over != Some(true) && err_over != Some(true) {
                tokio::select! {
                    over = &mut out, if out_over.is_none() => out_over = Some(over),
                    over = &mut err, if err_over.is_none() => err_over = Some(over),
                }
            }
            (out_over == Some(true), err_over == Some(true))
        };
        let limited = async {
            if options.timeout_ms > 0 {
                tokio::time::timeout(Duration::from_millis(options.timeout_ms), read_both).await.ok()
            } else {
                Some(read_both.await)
            }
        };
        match limited.await {
            Some((true, _)) => overflow = Some("stdout"),
            Some((_, true)) => overflow = Some("stderr"),
            Some(_) => {}
            None => stopped = true,
        }
    }
    if overflow.is_some() || stopped {
        kill(&mut child);
    }
    let status = child.wait().await;
    drop(stdin);
    let stdout = String::from_utf8_lossy(&stdout).into_owned();
    let stderr = String::from_utf8_lossy(&stderr).into_owned();
    let error = if let Some(stream) = overflow {
        Some(format!("{stream} maxBuffer length exceeded"))
    } else if !stopped && matches!(&status, Ok(status) if status.success()) {
        None
    } else {
        Some(format!("Command failed: {command_line}\n{stderr}"))
    };
    ExecOutcome { error, stdout, stderr }
}
