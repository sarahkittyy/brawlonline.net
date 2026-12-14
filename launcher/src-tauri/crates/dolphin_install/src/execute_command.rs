//! execute_command.ts: runs a command and returns what it printed.

use crate::error::{InstallError, InstallResult};
use ppo_common::node_spawn::{self, NodeSpawnOptions};
use tokio::io::AsyncReadExt;

/// Node's `chunk.toString()` of each piece a pipe gave, added up: a character of several bytes
/// cut between two pieces is U+FFFD on each side, as in the original.
async fn read_as_chunks(mut pipe: impl tokio::io::AsyncRead + Unpin) -> String {
    let mut text = String::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        match pipe.read(&mut buffer).await {
            Ok(0) | Err(_) => return text,
            Ok(n) => text.push_str(&String::from_utf8_lossy(&buffer[..n])),
        }
    }
}

/// Execute a command and return its output: stdout trimmed, or stderr trimmed when stdout is
/// empty (Dolphin often prints its version to stderr).
///
/// `env`: the child's whole environment (`options.env`), or `None` for the launcher's own.
/// The child is started as Node's `spawn(command, args, { env })` starts it (ppo-common's
/// node_spawn: libuv's command line, environment block and handles): no shell, the launcher's
/// working folder, stdin, stdout and stderr as pipes (stdin left open and empty), no `windowsHide`.
pub async fn execute_command(command: &str, args: &[String], env: Option<&[(String, String)]>) -> InstallResult<String> {
    let options = NodeSpawnOptions { env: env.map(<[(String, String)]>::to_vec), ..Default::default() };
    let mut child = node_spawn::spawn(command, args, &options).map_err(|err| spawn_error(&err, command, args))?;
    // Held until the child has closed, as Node holds the pipe it gave the child.
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let read_out = async {
        match stdout {
            Some(pipe) => read_as_chunks(pipe).await,
            None => String::new(),
        }
    };
    let read_err = async {
        match stderr {
            Some(pipe) => read_as_chunks(pipe).await,
            None => String::new(),
        }
    };
    let (stdout, stderr, status) = tokio::join!(read_out, read_err, child.wait_exit());
    drop(stdin);
    let status = status.map_err(|err| InstallError::io_call(&err, "wait"))?;
    // Dolphin often outputs version info to stderr, so prioritize stderr if stdout is empty
    let trimmed_out = ppo_common::js::trim(&stdout);
    let output = if trimmed_out.is_empty() { ppo_common::js::trim(&stderr) } else { trimmed_out };
    // `code` is null for a child a signal ended.
    let code = status.code;
    if code == Some(0) || !output.is_empty() {
        Ok(output.to_owned())
    } else {
        let code = code.map_or_else(|| "null".to_owned(), |code| code.to_string());
        Err(InstallError::new(format!("Command failed with code {code}: {stderr}")))
    }
}

/// The error of a spawn that failed: the `error` event's `spawn <command> ENOENT` (with the path),
/// or, for the codes Node throws from `spawn` itself (a batch file's EINVAL), `spawn EINVAL`.
pub fn spawn_error(err: &std::io::Error, command: &str, args: &[String]) -> InstallError {
    let code = ppo_common::node_error::code_of(err);
    if !code.is_empty() && !node_spawn::spawn_error_is_emitted(code) {
        return InstallError::new(format!("spawn {code}")).with_code(code);
    }
    let mut out = InstallError::new(format!("spawn {command} {code}")).with_code(code).with_path(command);
    let _ = args;
    if code.is_empty() {
        out.code = None;
    }
    out
}
