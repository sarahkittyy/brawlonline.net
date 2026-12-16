//! DolphinTool, next to the Dolphin executable: run with a timeout, in a scratch User folder.

use crate::error::{DolphinError, DolphinResult};
use crate::from_others::remove_tree;
use crate::js::js_trim;
use crate::node_fs::{in_tmpdir, mkdtemp};
use crate::node_path;
use crate::spawn_refused::SpawnFailure;
use futures::future::BoxFuture;
use ppo_core::Platform;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncReadExt;

/// DolphinTool next to a Dolphin executable (the bundled install has both).
pub fn dolphin_tool_next_to(dolphin_executable: &str) -> String {
    let dir = node_path::dirname(dolphin_executable);
    match Platform::current() {
        Platform::Windows => node_path::join(&[&dir, "DolphinTool.exe"]),
        // <install>/Dolphin.app/Contents/MacOS/Dolphin -> dolphin-tool in the same folder
        Platform::Mac => node_path::join(&[&dir, "dolphin-tool"]),
        Platform::Linux => node_path::join(&[&dir, "dolphin-tool"]),
    }
}

/// `(file, args, timeoutMs)`: runs a program and gives its standard output.
pub type ExecFn = Arc<dyn Fn(String, Vec<String>, u64) -> BoxFuture<'static, DolphinResult<String>> + Send + Sync>;

/// A child process as Node starts one with `{ windowsHide: true }` (three pipes; libuv's spawn on Windows).
pub(crate) fn spawn_hidden(file: &str, args: &[String]) -> std::io::Result<crate::node_spawn::NodeChild> {
    crate::node_spawn::spawn(file, args, &crate::node_spawn::NodeSpawnOptions { windows_hide: true, ..Default::default() })
}

/// execFile's `maxBuffer`.
const MAX_BUFFER: usize = 4 * 1024 * 1024;

/// Reads a pipe to its end, or until it has given more than `MAX_BUFFER` bytes (true then).
async fn read_capped(pipe: &mut (impl tokio::io::AsyncRead + Unpin), into: &mut Vec<u8>) -> bool {
    let mut chunk = [0u8; 16 * 1024];
    loop {
        match pipe.read(&mut chunk).await {
            Ok(0) | Err(_) => return false,
            Ok(n) => {
                if into.len() + n > MAX_BUFFER {
                    into.extend_from_slice(&chunk[..MAX_BUFFER - into.len()]);
                    return true;
                }
                into.extend_from_slice(&chunk[..n]);
            }
        }
    }
}

/// Runs DolphinTool (or anything) and returns its standard output; rejects with its error output.
///
/// (Node's `execFile(file, args, { windowsHide: true, maxBuffer: 4 MiB, timeout })`: the program is
/// ended when it runs longer than `timeout_ms` (0: no limit) or writes more than 4 MiB.)
pub async fn exec_tool(file: String, args: Vec<String>, timeout_ms: u64) -> DolphinResult<String> {
    let mut child = match spawn_hidden(&file, &args) {
        // `String(err)` of spawn's error.
        Err(err) => return Err(DolphinError::new(format!("Error: {}", SpawnFailure::from_io(&err, &file).message))),
        Ok(child) => child,
    };
    let mut stdout_pipe = child.stdout.take().expect("a piped stdout");
    let mut stderr_pipe = child.stderr.take().expect("a piped stderr");
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    // What ended the run early: "stdout" or "stderr" past maxBuffer, or the timeout.
    let mut overflow: Option<&'static str> = None;
    let mut failed = false;
    {
        let read_both = async {
            let (out_over, err_over) =
                tokio::join!(read_capped(&mut stdout_pipe, &mut stdout), read_capped(&mut stderr_pipe, &mut stderr));
            if out_over {
                Some("stdout")
            } else if err_over {
                Some("stderr")
            } else {
                None
            }
        };
        let limited = async {
            if timeout_ms > 0 {
                tokio::time::timeout(Duration::from_millis(timeout_ms), read_both).await.map_err(|_| ())
            } else {
                Ok(read_both.await)
            }
        };
        match limited.await {
            Ok(over) => overflow = over,
            Err(()) => failed = true,
        }
    }
    if overflow.is_some() || failed {
        child.killer().kill();
    }
    let status = child.wait().await;
    let ok = !failed && overflow.is_none() && matches!(&status, Ok(status) if status.success());
    if ok {
        return Ok(String::from_utf8_lossy(&stdout).into_owned());
    }
    let stderr_text = String::from_utf8_lossy(&stderr).into_owned();
    let detail = js_trim(&stderr_text);
    if !detail.is_empty() {
        return Err(DolphinError::new(format!("{}: {detail}", node_path::basename(&file))));
    }
    if let Some(stream) = overflow {
        return Err(DolphinError::new(format!("RangeError [ERR_CHILD_PROCESS_STDIO_MAXBUFFER]: {stream} maxBuffer length exceeded")));
    }
    // `String(err)`: "Error: Command failed: <file and arguments>\n<error output>".
    let mut command_line = vec![file.clone()];
    command_line.extend(args);
    Err(DolphinError::new(format!("Error: Command failed: {}\n{stderr_text}", command_line.join(" "))))
}

/// `execTool` as an [`ExecFn`].
pub fn exec_tool_fn() -> ExecFn {
    Arc::new(|file, args, timeout_ms| Box::pin(exec_tool(file, args, timeout_ms)))
}

/// Runs `fn` with a new, empty User folder for a DolphinTool command that sets one up (`verify`,
/// `gamedata`: UICommon::Init loads and saves its config, SYSCONF included), then deletes it.
/// Without `-u`, DolphinTool uses the player's own Dolphin's folder (Documents\Dolphin Emulator on
/// Windows), and two of these at once (two launchers, two discs) both write its SYSCONF: one stops
/// at Dolphin's "SYSCONF could not be opened" until someone answers it.
pub async fn with_scratch_user_folder<T, F, Fut>(f: F) -> DolphinResult<T>
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = DolphinResult<T>>,
{
    let prefix = in_tmpdir("brawl-dolphintool-");
    // (Node's error names the template: `mkdtemp '<prefix>XXXXXX'`.)
    let dir = mkdtemp(&prefix).await.map_err(|e| crate::error::DolphinError::fs(&e, "mkdtemp", format!("{prefix}XXXXXX")))?;
    let result = f(dir.clone()).await;
    let _ = remove_tree(&dir, 4, 100).await;
    result
}
