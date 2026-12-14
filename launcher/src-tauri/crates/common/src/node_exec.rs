//! Node 20's `child_process.execFile(file, args, options, callback)` (lib/child_process.js), on
//! [`crate::node_spawn`]: the program started as libuv starts it, its output collected as the
//! streams deliver it (decoded as `setEncoding` decodes, counted against `maxBuffer` as Node
//! counts), `timeout` and `signal` ending it with `killSignal` (an abort with SIGTERM: execFile does
//! not hand its `killSignal` to spawn), and the error object the callback gets, field for field:
//! `Command failed: <cmd>\n<stderr>` with `code`, `killed`, `signal` and `cmd`; the RangeError of
//! too much output; the AbortError; a failed start's errno error. What `execFile` throws itself
//! (a failed start that Node does not emit, a batch file) is the `Err`.
//!
//! [`exec_file`] and [`exec_shell`] are the narrower calls ppo-main was written against.

use crate::abort::AbortSignal;
use crate::node_error::code_of;
use crate::node_spawn::{self, NodeShell, NodeSpawnOptions, NodeStdio};
use std::time::Duration;
use tokio::io::AsyncReadExt;

/// `encoding`: `"utf8"` (the default) or `"buffer"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExecEncoding {
    #[default]
    Utf8,
    Buffer,
}

/// execFile's options (those the launcher uses).
#[derive(Clone)]
pub struct ExecFileOptions {
    /// `env`: `[name, value]` pairs in the object's order; `None`: `process.env`.
    pub env: Option<Vec<(String, String)>>,
    pub cwd: Option<String>,
    /// `timeout` in ms (0: none).
    pub timeout_ms: u64,
    /// `maxBuffer` (Node's default: 1024 * 1024); `usize::MAX` for Infinity.
    pub max_buffer: usize,
    /// `killSignal` (default SIGTERM).
    pub kill_signal: String,
    pub windows_hide: bool,
    pub windows_verbatim_arguments: bool,
    /// `shell`: `None` for false.
    pub shell: Option<NodeShell>,
    pub encoding: ExecEncoding,
    pub signal: Option<AbortSignal>,
}

impl Default for ExecFileOptions {
    fn default() -> Self {
        Self {
            env: None,
            cwd: None,
            timeout_ms: 0,
            max_buffer: 1024 * 1024,
            kill_signal: "SIGTERM".to_owned(),
            windows_hide: false,
            windows_verbatim_arguments: false,
            shell: None,
            encoding: ExecEncoding::Utf8,
            signal: None,
        }
    }
}

/// The callback's `stdout` or `stderr`: text, or bytes with `encoding: "buffer"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecData {
    Text(String),
    Bytes(Vec<u8>),
}

impl ExecData {
    /// `String(stdout)`.
    pub fn text(&self) -> String {
        match self {
            ExecData::Text(text) => text.clone(),
            ExecData::Bytes(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            ExecData::Text(text) => text.is_empty(),
            ExecData::Bytes(bytes) => bytes.is_empty(),
        }
    }
}

/// An error's `code`: a number (an exit code), a text (`ENOENT`, `ABORT_ERR`, ...) or null.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorCode {
    Number(i64),
    Text(String),
    Null,
}

/// The error the callback gets. A field that is `None` is absent from Node's object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecFileError {
    /// `err.name`: Error, RangeError or AbortError.
    pub name: String,
    pub message: String,
    pub code: Option<ErrorCode>,
    /// Only on "Command failed".
    pub killed: Option<bool>,
    /// Only on "Command failed": `Some(None)` is null.
    pub signal: Option<Option<String>>,
    pub cmd: String,
    /// A failed start's.
    pub errno: Option<i64>,
    pub syscall: Option<String>,
    pub path: Option<String>,
    pub spawnargs: Option<Vec<String>>,
}

/// What the callback is called with, and the child's own state then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecFileResult {
    pub error: Option<ExecFileError>,
    pub stdout: ExecData,
    pub stderr: ExecData,
    /// `child.pid` (none when it did not start).
    pub pid: Option<u32>,
    /// `child.exitCode` and `child.signalCode` when the callback is called.
    pub exit_code: Option<i64>,
    pub signal_code: Option<String>,
}

/// What `execFile` throws (spawn's own throw: a failed start other than the emitted ones, a batch
/// file without `shell`): `spawn <CODE>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecFileThrown {
    pub message: String,
    pub code: String,
    pub errno: i64,
    pub syscall: String,
}

/// A stream's text as Node's `setEncoding("utf8")` (string_decoder) decodes it: a character cut
/// between two pieces waits for the rest; anything not UTF-8 is U+FFFD as in a whole decode; one
/// cut off by the end is one U+FFFD.
#[derive(Default)]
pub struct Utf8Stream {
    pending: Vec<u8>,
}

impl Utf8Stream {
    pub fn push(&mut self, bytes: &[u8]) -> String {
        let mut buf = std::mem::take(&mut self.pending);
        buf.extend_from_slice(bytes);
        let mut out = String::new();
        let mut rest: &[u8] = &buf;
        loop {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    out.push_str(text);
                    break;
                }
                Err(e) => {
                    let (good, bad) = rest.split_at(e.valid_up_to());
                    out.push_str(std::str::from_utf8(good).unwrap_or_default());
                    match e.error_len() {
                        Some(n) => {
                            out.push('\u{FFFD}');
                            rest = &bad[n..];
                        }
                        None => {
                            self.pending = bad.to_vec();
                            break;
                        }
                    }
                }
            }
        }
        out
    }

    pub fn end(&mut self) -> String {
        if std::mem::take(&mut self.pending).is_empty() {
            String::new()
        } else {
            "\u{FFFD}".to_string()
        }
    }
}

/// The first `units` UTF-16 units of `text` (`String.prototype.slice(0, units)`; half of a pair
/// becomes U+FFFD, as it would when Node writes it out).
pub fn utf16_prefix(text: &str, units: usize) -> String {
    let cut: Vec<u16> = text.encode_utf16().take(units).collect();
    String::from_utf16_lossy(&cut)
}

/// One output stream of the child as execFile collects it.
struct Collected {
    encoding: ExecEncoding,
    decoder: Utf8Stream,
    text: String,
    bytes: Vec<u8>,
    length: usize,
}

impl Collected {
    fn new(encoding: ExecEncoding) -> Self {
        Self { encoding, decoder: Utf8Stream::default(), text: String::new(), bytes: Vec::new(), length: 0 }
    }

    /// A piece the pipe gave (or the decoder's end, `None`): true when it passed `max`.
    fn data(&mut self, piece: Option<&[u8]>, max: usize) -> bool {
        match self.encoding {
            ExecEncoding::Utf8 => {
                let chunk = match piece {
                    Some(bytes) => self.decoder.push(bytes),
                    None => self.decoder.end(),
                };
                if chunk.is_empty() {
                    return false;
                }
                // Buffer.byteLength(chunk, "utf8"), and a slice in UTF-16 units.
                let length = chunk.len();
                self.length = self.length.saturating_add(length);
                if self.length > max {
                    let truncated = max - (self.length - length);
                    self.text.push_str(&utf16_prefix(&chunk, truncated));
                    return true;
                }
                self.text.push_str(&chunk);
                false
            }
            ExecEncoding::Buffer => {
                let Some(chunk) = piece else { return false };
                let length = chunk.len();
                self.length = self.length.saturating_add(length);
                if self.length > max {
                    let truncated = max - (self.length - length);
                    self.bytes.extend_from_slice(&chunk[..truncated]);
                    return true;
                }
                self.bytes.extend_from_slice(chunk);
                false
            }
        }
    }

    fn data_value(self) -> ExecData {
        match self.encoding {
            ExecEncoding::Utf8 => ExecData::Text(self.text),
            ExecEncoding::Buffer => ExecData::Bytes(self.bytes),
        }
    }
}

enum Event {
    Out(usize, Option<Vec<u8>>),
}

/// `execFile(file, args, options, callback)`: resolves when the callback would be called.
pub async fn exec_file_node(file: &str, args: &[String], options: &ExecFileOptions) -> Result<ExecFileResult, ExecFileThrown> {
    let (spawn_file, spawn_args, verbatim) = match &options.shell {
        Some(shell) => node_spawn::shell_command(file, args, shell, options.windows_verbatim_arguments),
        None => (file.to_owned(), args.to_vec(), options.windows_verbatim_arguments),
    };
    // cmd: the file execFile was given, and its arguments when there are any.
    let mut cmd = file.to_owned();
    if !args.is_empty() {
        cmd.push(' ');
        cmd.push_str(&args.join(" "));
    }
    let empty = |encoding: ExecEncoding| match encoding {
        ExecEncoding::Utf8 => ExecData::Text(String::new()),
        ExecEncoding::Buffer => ExecData::Bytes(Vec::new()),
    };
    let spawn_options = NodeSpawnOptions {
        env: options.env.clone(),
        cwd: options.cwd.clone(),
        stdio: [NodeStdio::Pipe; 3],
        detached: false,
        windows_hide: options.windows_hide,
        windows_verbatim_arguments: verbatim,
    };
    let mut child = match node_spawn::spawn(&spawn_file, &spawn_args, &spawn_options) {
        Ok(child) => child,
        Err(err) => {
            let code = code_of(&err);
            if !node_spawn::spawn_error_is_emitted(code) {
                return Err(ExecFileThrown {
                    message: format!("spawn {code}"),
                    code: code.to_owned(),
                    errno: node_spawn::uv_errno(code),
                    syscall: "spawn".to_owned(),
                });
            }
            // The child's error event: errorhandler, then exithandler with no code.
            return Ok(ExecFileResult {
                error: Some(ExecFileError {
                    name: "Error".to_owned(),
                    message: format!("spawn {spawn_file} {code}"),
                    code: Some(ErrorCode::Text(code.to_owned())),
                    killed: None,
                    signal: None,
                    cmd,
                    errno: Some(node_spawn::uv_errno(code)),
                    syscall: Some(format!("spawn {spawn_file}")),
                    path: Some(spawn_file.clone()),
                    spawnargs: Some(spawn_args.clone()),
                }),
                stdout: empty(options.encoding),
                stderr: empty(options.encoding),
                pid: None,
                // (onexit was called with the error's number: child.exitCode is it.)
                exit_code: Some(node_spawn::uv_errno(code)),
                signal_code: None,
            });
        }
    };
    let pid = child.id();
    let killer = child.killer();
    let stdin = child.stdin.take();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Event>();
    let mut readers = Vec::new();
    for (which, pipe) in [child.stdout.take(), child.stderr.take()].into_iter().enumerate() {
        let tx = tx.clone();
        readers.push(tokio::spawn(async move {
            let Some(mut pipe) = pipe else {
                let _ = tx.send(Event::Out(which, None));
                return;
            };
            // (libuv reads a pipe 64 KiB at a time.)
            let mut buf = vec![0u8; 65536];
            loop {
                match pipe.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.send(Event::Out(which, Some(buf[..n].to_vec()))).is_err() {
                            return;
                        }
                    }
                }
            }
            let _ = tx.send(Event::Out(which, None));
        }));
    }
    drop(tx);
    let exit = tokio::spawn(child.wait_exit());
    tokio::pin!(exit);

    let names = ["stdout", "stderr"];
    let mut collected = [Collected::new(options.encoding), Collected::new(options.encoding)];
    let mut open = [true, true];
    let mut ex: Option<ExecFileError> = None;
    let mut killed = false;
    let mut exited: Option<node_spawn::NodeExit> = None;
    let timer = async {
        if options.timeout_ms > 0 {
            tokio::time::sleep(Duration::from_millis(options.timeout_ms)).await;
        } else {
            std::future::pending::<()>().await;
        }
    };
    tokio::pin!(timer);
    let mut timer_live = options.timeout_ms > 0;
    let aborted = async {
        match &options.signal {
            Some(signal) => signal.cancelled().await,
            None => std::future::pending::<()>().await,
        }
    };
    tokio::pin!(aborted);
    let mut abort_live = options.signal.is_some();
    // (kill(): the streams are destroyed, killed is set, the signal sent.)
    let stop = |open: &mut [bool; 2], killed: &mut bool| {
        *open = [false, false];
        *killed = true;
        killer.kill_with(&options.kill_signal);
    };
    loop {
        if exited.is_some() && !open[0] && !open[1] {
            break;
        }
        tokio::select! {
            biased;
            event = rx.recv(), if open[0] || open[1] => {
                match event {
                    Some(Event::Out(which, piece)) => {
                        if !open[which] {
                            continue;
                        }
                        let end = piece.is_none();
                        if collected[which].data(piece.as_deref(), options.max_buffer) {
                            ex = Some(ExecFileError {
                                name: "RangeError".to_owned(),
                                message: format!("{} maxBuffer length exceeded", names[which]),
                                code: Some(ErrorCode::Text("ERR_CHILD_PROCESS_STDIO_MAXBUFFER".to_owned())),
                                killed: None,
                                signal: None,
                                cmd: String::new(),
                                errno: None,
                                syscall: None,
                                path: None,
                                spawnargs: None,
                            });
                            stop(&mut open, &mut killed);
                        } else if end {
                            open[which] = false;
                        }
                    }
                    None => open = [false, false],
                }
            }
            status = &mut exit, if exited.is_none() => {
                exited = Some(match status {
                    Ok(Ok(exit)) => exit,
                    _ => node_spawn::NodeExit { code: None, signal: None },
                });
                // (spawn drops its abort listener at exit; execFile's timer lives until close.)
                abort_live = false;
            }
            _ = &mut timer, if timer_live => {
                timer_live = false;
                stop(&mut open, &mut killed);
            }
            _ = &mut aborted, if abort_live => {
                abort_live = false;
                timer_live = false;
                // spawn's abortChildProcess: kill(SIGTERM); when it was sent, the AbortError, at once.
                if killer.kill_with("SIGTERM") {
                    for reader in &readers {
                        reader.abort();
                    }
                    let [stdout, stderr] = collected;
                    drop(stdin);
                    return Ok(ExecFileResult {
                        error: Some(ExecFileError {
                            name: "AbortError".to_owned(),
                            message: "The operation was aborted".to_owned(),
                            code: Some(ErrorCode::Text("ABORT_ERR".to_owned())),
                            killed: None,
                            signal: None,
                            cmd,
                            errno: None,
                            syscall: None,
                            path: None,
                            spawnargs: None,
                        }),
                        stdout: stdout.data_value(),
                        stderr: stderr.data_value(),
                        pid: Some(pid),
                        exit_code: None,
                        signal_code: None,
                    });
                }
            }
        }
    }
    for reader in &readers {
        reader.abort();
    }
    drop(stdin);
    let exit = exited.unwrap_or(node_spawn::NodeExit { code: None, signal: None });
    let [stdout, stderr] = collected;
    let (stdout, stderr) = (stdout.data_value(), stderr.data_value());
    if ex.is_none() && exit.code == Some(0) && exit.signal.is_none() {
        return Ok(ExecFileResult { error: None, stdout, stderr, pid: Some(pid), exit_code: exit.code, signal_code: exit.signal });
    }
    let error = match ex {
        Some(mut ex) => {
            ex.cmd = cmd;
            ex
        }
        None => ExecFileError {
            name: "Error".to_owned(),
            message: format!("Command failed: {cmd}\n{}", stderr.text()),
            code: Some(match exit.code {
                Some(code) => ErrorCode::Number(code),
                None => ErrorCode::Null,
            }),
            // child.killed || killed (child.killed: a kill that was sent, which only execFile's
            // own kill() sends here).
            killed: Some(killed),
            signal: Some(exit.signal.clone()),
            cmd,
            errno: None,
            syscall: None,
            path: None,
            spawnargs: None,
        },
    };
    Ok(ExecFileResult { error: Some(error), stdout, stderr, pid: Some(pid), exit_code: exit.code, signal_code: exit.signal })
}

/// [`exec_file_node`] for code that does not run in tokio (or must not wait on its runtime): run on
/// a thread of its own with a runtime of its own.
pub fn exec_file_blocking(file: &str, args: &[String], options: &ExecFileOptions) -> Result<ExecFileResult, ExecFileThrown> {
    let (file, args, options) = (file.to_owned(), args.to_vec(), options.clone());
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime for execFile");
        runtime.block_on(exec_file_node(&file, &args, &options))
    })
    .join()
    .expect("execFile's thread")
}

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

fn outcome(result: Result<ExecFileResult, ExecFileThrown>) -> ExecOutcome {
    match result {
        Ok(result) => ExecOutcome { error: result.error.map(|e| e.message), stdout: result.stdout.text(), stderr: result.stderr.text() },
        // (Thrown from execFile: the caller's promise rejects with it.)
        Err(thrown) => ExecOutcome { error: Some(thrown.message), stdout: String::new(), stderr: String::new() },
    }
}

/// `execFile(file, args, { timeout, maxBuffer, windowsHide }, callback)`.
pub async fn exec_file(file: &str, args: &[String], options: ExecOptions) -> ExecOutcome {
    let options = ExecFileOptions {
        timeout_ms: options.timeout_ms,
        max_buffer: options.max_buffer,
        windows_hide: options.windows_hide,
        ..Default::default()
    };
    outcome(exec_file_node(file, args, &options).await)
}

/// `execFile(command, [], { shell: true, ...options })`: the command line as the shell reads it
/// (`cmd.exe /d /s /c "<command>"` on Windows, `/bin/sh -c <command>` elsewhere).
pub async fn exec_shell(command_line: &str, options: ExecOptions) -> ExecOutcome {
    let options = ExecFileOptions {
        timeout_ms: options.timeout_ms,
        max_buffer: options.max_buffer,
        windows_hide: options.windows_hide,
        shell: Some(NodeShell::Default),
        ..Default::default()
    };
    outcome(exec_file_node(command_line, &[], &options).await)
}
