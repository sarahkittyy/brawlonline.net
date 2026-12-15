//! leftover_makers.ts.
//!
//! What an earlier launcher's snapshot makers left behind, cleared once at the start (manager.startSnapshotMakers),
//! before this launcher runs a maker of its own. Until maker_process.ts, a maker the launcher was running when it quit
//! ran on unseen, and on Linux and macOS EmissaryRecomp v0.7.18 and earlier (launchers 0.2.42 and 0.2.43, which ran
//! them there before the `switchSnapshots` check) never stopped by itself: one ran for days and wrote 56 GiB into its
//! console.log (board card, 2026-12-15). Such a process runs until the PC restarts, and while it runs the space of a
//! log it holds is not freed even when the file is deleted, so it is ended first, then the oversized logs go.
//!
//! A leftover maker is a process whose program or command line is in one of the makers' own folders
//! (`<netplay>/snapshot-maker`: Dolphin's `-u` folder; `<emissary-recomp>/snapshot-maker`: the recomp's linked
//! program), which nothing else runs from. Linux reads /proc, macOS `ps`. Windows is left out: there the launcher's
//! end of a maker always worked (TerminateProcess) and every maker release stops itself once its snapshot is kept.

use ppo_common::node_exec::{exec_file_node, ExecFileOptions};
use ppo_common::node_fs::{mtime_ms, rm, sort_as_readdir, RmOptions};
use ppo_common::node_path;
use std::future::Future;
use std::time::Duration;

/// A log file bigger than this in a makers' or EmissaryRecomp's Logs folder is deleted at the start.
pub const LEFTOVER_LOG_BYTES: u64 = 256 * 1024 * 1024;

/// A file written to this recently in the player's own folders may be a running game's: left alone.
const RECENT_WRITE_MS: f64 = 60_000.0;

/// `ProcessInfo`. `pid` is JavaScript's `Number` of the digits (a number past 2^53 is rounded as there).
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessInfo {
    pub pid: f64,
    pub command: String,
}

/// `process.platform`.
pub fn process_platform() -> &'static str {
    if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        std::env::consts::OS
    }
}

/// `/^\d+$/`.
fn all_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// `Number(digits)`.
fn number_of_digits(digits: &str) -> f64 {
    digits.parse::<f64>().unwrap_or(f64::NAN)
}

/// The processes of this user that can be read: pid and program plus arguments (Linux, macOS). The error is a
/// failed start of `ps` that execFile throws rather than gives its callback, as `String(err)` writes it.
pub async fn list_processes(platform: &str) -> Result<Vec<ProcessInfo>, String> {
    if platform == "linux" {
        let mut out = Vec::new();
        let mut names = Vec::new();
        if let Ok(mut entries) = tokio::fs::read_dir("/proc").await {
            while let Ok(Some(entry)) = entries.next_entry().await {
                names.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        sort_as_readdir(&mut names, |n| n.as_str());
        for name in names.into_iter().filter(|n| all_digits(n)) {
            let pid = number_of_digits(&name);
            let exe = tokio::fs::read_link(format!("/proc/{name}/exe")).await.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            let args = tokio::fs::read(format!("/proc/{name}/cmdline")).await.map(|b| String::from_utf8_lossy(&b).replace('\0', " ")).unwrap_or_default();
            // The program (also when its file was replaced since: " (deleted)"), then argv, which starts with it.
            let program = exe.strip_suffix(" (deleted)").unwrap_or(&exe);
            let command = if args.starts_with(program) { args.clone() } else { js_trim(&format!("{program} {args}")) };
            if !command.is_empty() {
                out.push(ProcessInfo { pid, command });
            }
        }
        return Ok(out);
    }
    if platform == "darwin" {
        let options = ExecFileOptions { max_buffer: 16 * 1024 * 1024, ..Default::default() };
        let args: Vec<String> = ["-axww", "-o", "pid=,command="].map(String::from).to_vec();
        let stdout = match exec_file_node("/bin/ps", &args, &options).await {
            Ok(result) if result.error.is_none() => result.stdout.text(),
            Ok(_) => String::new(),
            Err(thrown) => return Err(format!("Error: {}", thrown.message)),
        };
        return Ok(parse_ps(&stdout));
    }
    Ok(Vec::new())
}

/// `String.prototype.trim`.
fn js_trim(text: &str) -> String {
    text.trim_matches(ppo_common::js_regex::is_space).to_owned()
}

/// `ps -o pid=,command=` output as processes: each line of `/^\s*(\d+)\s+(.*)$/` (JavaScript's `\s`; `.` takes no
/// line end, so a line with `\r`, U+2028 or U+2029 after its pid's spaces is none).
pub fn parse_ps(stdout: &str) -> Vec<ProcessInfo> {
    let mut out = Vec::new();
    for line in stdout.split('\n') {
        let rest = line.trim_start_matches(ppo_common::js_regex::is_space);
        let digits_end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let (digits, after) = rest.split_at(digits_end);
        if digits.is_empty() {
            continue;
        }
        let command = after.trim_start_matches(ppo_common::js_regex::is_space);
        if command.len() == after.len() || command.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
            continue;
        }
        out.push(ProcessInfo { pid: number_of_digits(digits), command: command.to_owned() });
    }
    out
}

/// The processes run from one of `folders` (a maker's), never this one (`self_pid`: the original's
/// `process.pid` default, [`own_pid`]).
pub fn leftover_makers(processes: &[ProcessInfo], folders: &[String], self_pid: f64) -> Vec<ProcessInfo> {
    let sep = node_path::sep();
    let marks: Vec<String> = folders.iter().map(|f| format!("{}{sep}", node_path::resolve(&[f.as_str()]))).collect();
    processes.iter().filter(|p| p.pid != self_pid && marks.iter().any(|m| p.command.contains(m.as_str()))).cloned().collect()
}

/// `process.pid`.
pub fn own_pid() -> f64 {
    f64::from(std::process::id())
}

/// `process.kill(pid, signal)`'s pid check: a pid that is not a 32-bit whole number throws (ERR_INVALID_ARG_TYPE).
fn pid_of(pid: f64) -> Option<i32> {
    (pid.fract() == 0.0 && pid >= f64::from(i32::MIN) && pid <= f64::from(i32::MAX)).then_some(pid as i32)
}

/// `process.kill(pid, 0)` without a throw: the process is there.
fn alive(pid: f64) -> bool {
    let Some(pid) = pid_of(pid) else { return false };
    #[cfg(unix)]
    {
        // SAFETY: kill(2) with signal 0 sends nothing.
        unsafe { libc::kill(pid, 0) == 0 }
    }
    #[cfg(windows)]
    {
        windows::signal(pid, false)
    }
}

/// `process.kill(pid, "SIGKILL")`: false where it throws.
fn kill_hard(pid: f64) -> bool {
    let Some(pid) = pid_of(pid) else { return false };
    #[cfg(unix)]
    {
        // SAFETY: kill(2) with a pid and SIGKILL.
        unsafe { libc::kill(pid, libc::SIGKILL) == 0 }
    }
    #[cfg(windows)]
    {
        windows::signal(pid, true)
    }
}

/// libuv's `uv_kill` on Windows: the process opened by its pid, then signal 0 asks whether it still runs and
/// SIGKILL is TerminateProcess(handle, 1).
#[cfg(windows)]
mod windows {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, TerminateProcess, PROCESS_QUERY_INFORMATION, PROCESS_TERMINATE};

    const SYNCHRONIZE: u32 = 0x0010_0000;

    pub fn signal(pid: i32, kill: bool) -> bool {
        // (process.kill(0) and negative pids are groups elsewhere; libuv opens the pid as it is.)
        let Ok(pid) = u32::try_from(pid) else { return false };
        // SAFETY: a handle opened here and closed below.
        unsafe {
            let handle = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_INFORMATION | SYNCHRONIZE, 0, pid);
            if handle.is_null() {
                return false;
            }
            let ok = if kill {
                if TerminateProcess(handle, 1) != 0 {
                    true
                } else {
                    // (Already ended: ESRCH; libuv answers so when its exit code is not STILL_ACTIVE.)
                    false
                }
            } else {
                let mut code = 0u32;
                GetExitCodeProcess(handle, &mut code) != 0 && code == STILL_ACTIVE as u32
            };
            CloseHandle(handle);
            ok
        }
    }
}

/// Kills the leftover makers run from `folders` and waits (up to 3 s) for them to be gone. How many there were.
/// `list`: the processes (the original's default `() => listProcesses()`: `list_processes(process_platform())`).
pub async fn end_leftover_makers(
    folders: &[String],
    log: &(dyn Fn(&str) + Send + Sync),
    list: impl Future<Output = Result<Vec<ProcessInfo>, String>>,
) -> Result<usize, String> {
    let found = leftover_makers(&list.await?, folders, own_pid());
    for p in &found {
        log(&format!(
            "A game switch snapshot maker an earlier launcher left running (pid {}): killed ({})",
            ppo_common::js::number_to_string(p.pid),
            js_trim(&p.command)
        ));
        // (A throw: gone meanwhile.)
        kill_hard(p.pid);
    }
    let mut i = 0;
    while i < 30 && found.iter().any(|p| alive(p.pid)) {
        tokio::time::sleep(Duration::from_millis(100)).await;
        i += 1;
    }
    Ok(found.len())
}

/// `{ folder, own }` of deleteOversizedLogs' roots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRoot {
    pub folder: String,
    pub own: bool,
}

/// `fs.promises.rm(file, { force: true })`.
const RM_FORCE: RmOptions = RmOptions { recursive: false, force: true, max_retries: 0, retry_delay: 100 };

/// A folder's entries' names in readdir's order (none when it cannot be read), each with whether its entry is a
/// folder (`withFileTypes`' `isDirectory()`: a link is not one).
async fn read_dir_typed(folder: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let Ok(mut entries) = tokio::fs::read_dir(folder).await else { return out };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let is_dir = entry.file_type().await.map(|t| t.is_dir()).unwrap_or(false);
        out.push((entry.file_name().to_string_lossy().into_owned(), is_dir));
    }
    sort_as_readdir(&mut out, |(name, _)| name.as_str());
    out
}

/// One file of deleteOversizedLogs (`consider`): deleted when it is over `limit` (and, in the player's own folders,
/// not written in the last minute). The bytes it freed.
async fn consider(file: &str, own: bool, limit: u64, now: f64, log: &(dyn Fn(&str) + Send + Sync)) -> u64 {
    let Ok(st) = tokio::fs::metadata(file).await else { return 0 };
    let size = st.len();
    if !st.is_file() || size <= limit || (own && now - mtime_ms(&st) < RECENT_WRITE_MS) {
        return 0;
    }
    match rm(file, RM_FORCE).await {
        Ok(()) => {
            let gb = ppo_common::js::to_fixed(size as f64 / 1024f64.powi(3), 1);
            log(&format!("Deleted {file} ({gb} GB): a log far past its size"));
            size
        }
        Err(err) => {
            log(&format!("Could not delete {file}: {}", err.message));
            0
        }
    }
}

/// Deletes the log files over `limit` bytes in each Logs folder of `roots` and its run folders (one level down).
/// `own`: the player's own folders, where a file written in the last minute is left (a game may be running).
/// The bytes freed. (The original's defaults: `limit` [`LEFTOVER_LOG_BYTES`], `now` `Date.now()`.)
pub async fn delete_oversized_logs(roots: &[LogRoot], log: &(dyn Fn(&str) + Send + Sync), limit: u64, now: f64) -> u64 {
    let mut freed = 0u64;
    for LogRoot { folder, own } in roots {
        for (name, is_dir) in read_dir_typed(folder).await {
            let at = node_path::join(&[folder.as_str(), name.as_str()]);
            if is_dir {
                for (inner, _) in read_dir_typed(&at).await {
                    freed += consider(&node_path::join(&[at.as_str(), inner.as_str()]), *own, limit, now, log).await;
                }
            } else {
                freed += consider(&at, *own, limit, now, log).await;
            }
        }
    }
    freed
}
