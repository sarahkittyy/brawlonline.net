//! Node's `child_process.spawn` (and `execFile`, which spawns the same way) as Node 20 starts a program
//! on Windows: libuv 1.46's `uv_spawn` (src/win/process.c, process-stdio.c, pipe.c), not Rust's
//! `std::process::Command`, so that Dolphin and the other programs see the process they were always
//! started as:
//!
//! - its command line: the program and each argument quoted only when needed (`quote_cmd_arg`), or
//!   as they are with `windowsVerbatimArguments` (`make_program_args`); Rust's std always quotes the
//!   program;
//! - its environment block: Node keeps one of names that differ only in case (the first in sorted
//!   order, `normalizeSpawnArguments`), libuv sorts the block by the names in upper case and adds
//!   the variables Windows programs need (`SYSTEMROOT`, `TEMP`, ...) from the launcher's own when the
//!   block lacks them (`make_program_env`);
//! - the program as libuv finds it (`search_path`: the name, then `.com` and `.exe` appended), the
//!   working folder (the launcher's own when none is given);
//! - its standard handles: named pipes `\\?\pipe\uv\<address>-<pid>` (both ways, as Node asks for
//!   `pipe`) or the NUL device (`ignore`), given to the child with the C runtime's descriptor table
//!   (`lpReserved2`) as libuv writes it;
//! - the creation flags and start-up information: `CREATE_UNICODE_ENVIRONMENT`, `CREATE_NO_WINDOW`
//!   for `windowsHide`, `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP` for `detached`, `SW_HIDE` or
//!   `SW_SHOWDEFAULT`, handles inherited;
//! - libuv's global job object (a child ends with the launcher and shows no crash box), assigned
//!   right after `CreateProcessW` as libuv 1.46 does (the process is not created suspended), unless
//!   detached.
//!
//! On macOS and Linux it is tokio's spawn.

use std::io;
use std::pin::Pin;
use tokio::io::AsyncRead;

/// One of the child's first three handles: Node's `"pipe"` or `"ignore"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeStdio {
    Pipe,
    Ignore,
}

/// The options of `spawn(file, args, options)` the launcher uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeSpawnOptions {
    /// `env` as `[name, value]` pairs in the object's order; `None`: `process.env`.
    pub env: Option<Vec<(String, String)>>,
    pub cwd: Option<String>,
    pub stdio: [NodeStdio; 3],
    pub detached: bool,
    pub windows_hide: bool,
    pub windows_verbatim_arguments: bool,
}

impl Default for NodeSpawnOptions {
    fn default() -> Self {
        Self {
            env: None,
            cwd: None,
            stdio: [NodeStdio::Pipe; 3],
            detached: false,
            windows_hide: false,
            windows_verbatim_arguments: false,
        }
    }
}

/// A child's output pipe (its stdout or stderr) for the launcher to read.
pub type NodeChildOutput = Pin<Box<dyn AsyncRead + Send + Sync>>;

/// A child's input pipe for the launcher to write to (`Stdin::into_writer`).
pub type NodeChildInput = Pin<Box<dyn tokio::io::AsyncWrite + Send + Sync>>;

/// libuv's `quote_cmd_arg` (src/win/process.c): an argument as it is written into the command line.
pub fn quote_cmd_arg(source: &str) -> String {
    if source.is_empty() {
        // Need double quotation for empty argument
        return "\"\"".to_owned();
    }
    if !source.contains([' ', '\t', '"']) {
        // No quotation needed
        return source.to_owned();
    }
    if !source.contains(['"', '\\']) {
        // No embedded double quotes or backlashes, so I can just wrap quote marks around the whole thing.
        return format!("\"{source}\"");
    }
    // Expected input/output:
    //   input : hello"world
    //   output: "hello\"world"
    //   input : hello""world
    //   output: "hello\"\"world"
    //   input : hello\world
    //   output: hello\world
    //   input : hello\\world
    //   output: hello\\world
    //   input : hello\"world
    //   output: "hello\\\"world"
    //   input : hello\\"world
    //   output: "hello\\\\\"world"
    //   input : hello world\
    //   output: "hello world\\"
    // (UTF-16 units, as libuv walks them; a pair is never a quote or a backslash, so chars do.)
    let mut target: Vec<char> = vec!['"'];
    let mut quote_hit = true;
    for c in source.chars().rev() {
        target.push(c);
        if quote_hit && c == '\\' {
            target.push('\\');
        } else if c == '"' {
            quote_hit = true;
            target.push('\\');
        } else {
            quote_hit = false;
        }
    }
    target.push('"');
    target.into_iter().rev().collect()
}

/// libuv's `make_program_args` of Node's `[file, ...args]`: the command line `CreateProcessW` gets.
pub fn command_line(file: &str, args: &[String], verbatim_arguments: bool) -> String {
    std::iter::once(file)
        .chain(args.iter().map(String::as_str))
        .map(|arg| if verbatim_arguments { arg.to_owned() } else { quote_cmd_arg(arg) })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Node's `envPairs` on Windows (child_process.js `normalizeSpawnArguments`): the names sorted as
/// JavaScript sorts text (UTF-16 units), and of names that differ only in case the first kept.
pub fn node_env_pairs(env: &[(String, String)]) -> Vec<(String, String)> {
    let mut keys: Vec<&(String, String)> = env.iter().collect();
    keys.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    let mut seen = std::collections::HashSet::new();
    keys.into_iter().filter(|(name, _)| seen.insert(name.to_uppercase())).cloned().collect()
}

/// What the launcher adds to its own environment as it starts, and so to every program it starts
/// with its environment (or a copy of it): `ORIGINAL_XDG_CURRENT_DESKTOP`,
/// `String(process.env.XDG_CURRENT_DESKTOP)`, so `"undefined"` on Windows, whatever the variable
/// was. Electron set it in earlier launchers, so the programs the launcher starts have always seen it
/// (tests/golden/node_exec.json).
pub fn electron_env_additions() -> Vec<(String, String)> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "undefined".to_owned());
    vec![("ORIGINAL_XDG_CURRENT_DESKTOP".to_owned(), desktop)]
}

/// Puts [`electron_env_additions`] into the launcher's own environment: the app calls it first
/// thing, before any thread starts.
pub fn init_electron_env() {
    for (name, value) in electron_env_additions() {
        std::env::set_var(name, value);
    }
}

/// `process.env` as Node lists it: the launcher's environment, without the names Windows hides
/// (those starting with `=`, such as `=C:`: node_env_var.cc skips them).
pub fn process_env() -> Vec<(String, String)> {
    std::env::vars_os()
        .map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned()))
        .filter(|(k, _)| !(cfg!(windows) && k.starts_with('=')))
        .collect()
}

/// libuv's `required_vars`, sorted: added to a child's block from the launcher's own environment
/// when the block lacks them.
pub const REQUIRED_VARS: [&str; 11] =
    ["HOMEDRIVE", "HOMEPATH", "LOGONSERVER", "PATH", "SYSTEMDRIVE", "SYSTEMROOT", "TEMP", "USERDOMAIN", "USERNAME", "USERPROFILE", "WINDIR"];

/// libuv's `make_program_env` of `KEY=VALUE` entries: those with a `=`, sorted by their name (up to
/// the first `=`) in upper case (`upper`: LCMapStringW's invariant upper case on Windows), with the
/// required variables `own` has (`own(name)`: the launcher's value) put in where missing.
pub fn program_env(entries: &[String], upper: &dyn Fn(&str) -> Vec<u16>, own: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let name_of = |entry: &str| -> Vec<u16> {
        let name = &entry[..entry.find('=').unwrap_or(entry.len())];
        upper(name)
    };
    let mut sorted: Vec<(Vec<u16>, &String)> = entries.iter().filter(|e| e.contains('=')).map(|e| (name_of(e), e)).collect();
    // (qsort is not stable; Node has left no two names that compare equal.)
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = Vec::new();
    let mut required = REQUIRED_VARS.iter().peekable();
    let mut entries = sorted.into_iter().peekable();
    loop {
        let cmp = match (required.peek(), entries.peek()) {
            (None, None) => break,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (Some(_), None) => std::cmp::Ordering::Less,
            (Some(name), Some((key, _))) => upper(name).cmp(key),
        };
        match cmp {
            std::cmp::Ordering::Less => {
                let name = required.next().unwrap();
                if let Some(value) = own(name) {
                    out.push(format!("{name}={value}"));
                }
            }
            ordering => {
                let (_, entry) = entries.next().unwrap();
                out.push(entry.clone());
                if ordering == std::cmp::Ordering::Equal {
                    required.next();
                }
            }
        }
    }
    out
}

/// `child_process.spawn(file, args, options)`. An `Err` is what Node's spawn reports for it (its
/// `code` is libuv's for the system's error): [`spawn_error_is_emitted`] tells whether Node emits
/// it as the child's `error` event or throws it from `spawn` itself.
pub fn spawn(file: &str, args: &[String], options: &NodeSpawnOptions) -> io::Result<NodeChild> {
    // Node 20.12+ (process_wrap.cc): a batch file is refused before libuv is asked (UV_EINVAL).
    if cfg!(windows) && is_windows_batch_file(file) {
        return Err(io::Error::from_raw_os_error(EINVAL_OS));
    }
    imp::spawn(file, args, options)
}

#[cfg(windows)]
const EINVAL_OS: i32 = 87; // ERROR_INVALID_PARAMETER: "EINVAL"
#[cfg(not(windows))]
const EINVAL_OS: i32 = libc::EINVAL;

/// Node's `IsWindowsBatchFile` (src/process_wrap.cc): `\.([a-zA-Z0-9]+)\s*[\.\s]*$` finds the
/// name's last extension past trailing dots and white space, and it is `bat` or `cmd` in any case.
pub fn is_windows_batch_file(file: &str) -> bool {
    let trimmed = file.trim_end_matches(['.', ' ', '\t', '\n', '\x0B', '\x0C', '\r']);
    let Some(dot) = trimmed.rfind('.') else { return false };
    let ext = &trimmed[dot + 1..];
    !ext.is_empty()
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        && (ext.eq_ignore_ascii_case("bat") || ext.eq_ignore_ascii_case("cmd"))
}

/// Whether Node emits a failed start as the child's `error` event (EACCES, EAGAIN, EMFILE, ENFILE,
/// ENOENT: "run-time errors", ChildProcess.spawn) rather than throwing it from `spawn`.
pub fn spawn_error_is_emitted(code: &str) -> bool {
    matches!(code, "EACCES" | "EAGAIN" | "EMFILE" | "ENFILE" | "ENOENT")
}

/// libuv's error number of a code Node can give a failed start (`err.errno`): Windows' libuv
/// numbers (uv-errno.h's UV__E*), elsewhere the negative errno.
pub fn uv_errno(code: &str) -> i64 {
    #[cfg(windows)]
    let n = match code {
        "E2BIG" => -4093,
        "EACCES" => -4092,
        "EAGAIN" => -4088,
        "EBADF" => -4083,
        "EINVAL" => -4071,
        "EIO" => -4070,
        "EISDIR" => -4068,
        "EMFILE" => -4066,
        "ENAMETOOLONG" => -4064,
        "ENFILE" => -4065,
        "ENOENT" => -4058,
        "ENOMEM" => -4057,
        "ENOSYS" => -4054,
        "ENOTDIR" => -4052,
        "EPERM" => -4048,
        "ESRCH" => -4040,
        _ => -4094, // UV_UNKNOWN
    };
    #[cfg(not(windows))]
    let n = -(match code {
        "E2BIG" => libc::E2BIG,
        "EACCES" => libc::EACCES,
        "EAGAIN" => libc::EAGAIN,
        "EBADF" => libc::EBADF,
        "EINVAL" => libc::EINVAL,
        "EIO" => libc::EIO,
        "EISDIR" => libc::EISDIR,
        "EMFILE" => libc::EMFILE,
        "ENAMETOOLONG" => libc::ENAMETOOLONG,
        "ENFILE" => libc::ENFILE,
        "ENOENT" => libc::ENOENT,
        "ENOMEM" => libc::ENOMEM,
        "ENOSYS" => libc::ENOSYS,
        "ENOTDIR" => libc::ENOTDIR,
        "EPERM" => libc::EPERM,
        "ESRCH" => libc::ESRCH,
        _ => return -4094,
    }) as i64;
    n
}

/// The `shell` option: `true` (the system's shell) or a program's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeShell {
    Default,
    Program(String),
}

/// What `normalizeSpawnArguments` makes of `spawn(file, args, { shell })` (Node 20): the program,
/// its arguments and whether they are verbatim. On Windows the shell is `shell` or
/// `process.env.comspec || "cmd.exe"` (`comspec` read without regard to case, as Windows'
/// `process.env` reads), and cmd.exe gets `/d /s /c "<file and args joined by spaces>"` verbatim;
/// elsewhere `/bin/sh -c <command>` (Android's `/system/bin/sh` is not the launcher's).
pub fn shell_command(file: &str, args: &[String], shell: &NodeShell, windows_verbatim_arguments: bool) -> (String, Vec<String>, bool) {
    let command = std::iter::once(file).chain(args.iter().map(String::as_str)).collect::<Vec<_>>().join(" ");
    if cfg!(windows) {
        let shell_file = match shell {
            NodeShell::Program(program) => program.clone(),
            NodeShell::Default => std::env::vars_os()
                .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case("comspec"))
                .map(|(_, v)| v.to_string_lossy().into_owned())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "cmd.exe".to_owned()),
        };
        // /^(?:.*\\)?cmd(?:\.exe)?$/i
        let base = shell_file.rsplit('\\').next().unwrap_or(&shell_file);
        if base.eq_ignore_ascii_case("cmd") || base.eq_ignore_ascii_case("cmd.exe") {
            (shell_file, vec!["/d".into(), "/s".into(), "/c".into(), format!("\"{command}\"")], true)
        } else {
            (shell_file, vec!["-c".into(), command], windows_verbatim_arguments)
        }
    } else {
        let shell_file = match shell {
            NodeShell::Program(program) => program.clone(),
            NodeShell::Default => "/bin/sh".to_owned(),
        };
        (shell_file, vec!["-c".into(), command], windows_verbatim_arguments)
    }
}

/// How a child ended, as Node's `exit` and `close` events give it: the exit code, or the signal
/// that ended it (`code` is then null).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeExit {
    pub code: Option<i64>,
    pub signal: Option<String>,
}

/// A child process started by [`spawn`].
pub struct NodeChild {
    pid: u32,
    process: imp::Process,
    /// The parent's end of its stdin (kept open until it exits, as Node keeps it), for `Pipe`.
    pub stdin: Option<imp::Stdin>,
    pub stdout: Option<NodeChildOutput>,
    pub stderr: Option<NodeChildOutput>,
}

impl NodeChild {
    /// `child.pid`.
    pub fn id(&self) -> u32 {
        self.pid
    }

    /// What ends it (`child.kill()`), usable while [`NodeChild::wait`] waits.
    pub fn killer(&self) -> NodeKiller {
        NodeKiller(self.process.killer())
    }

    /// The process handle (Windows), while the child lives.
    #[cfg(windows)]
    pub fn raw_handle(&self) -> isize {
        self.process.raw()
    }

    /// Waits for it to exit.
    pub async fn wait(self) -> io::Result<std::process::ExitStatus> {
        self.process.wait().await
    }

    /// Waits for it to exit, and says so as Node's `exit` event does: on Windows a child that a
    /// kill ended has the signal it was sent and no code (libuv's `exit_signal`), whatever code
    /// TerminateProcess gave it.
    pub async fn wait_exit(self) -> io::Result<NodeExit> {
        let killer = self.killer();
        let status = self.process.wait().await?;
        Ok(killer.0.exit_of(status))
    }
}

/// `child.kill()` of a [`NodeChild`]: Windows `TerminateProcess(handle, 1)`, elsewhere SIGTERM.
#[derive(Clone)]
pub struct NodeKiller(imp::Killer);

impl NodeKiller {
    /// True when the signal was sent.
    pub fn kill(&self) -> bool {
        self.0.kill_with("SIGTERM")
    }

    /// `child.kill(signal)`: true when it was sent. On Windows (libuv's `uv_kill`) SIGTERM,
    /// SIGKILL, SIGINT and SIGQUIT all end the process with TerminateProcess(handle, 1); any other
    /// signal is not sent.
    pub fn kill_with(&self, signal: &str) -> bool {
        self.0.kill_with(signal)
    }
}

#[cfg(windows)]
mod imp {
    use super::{command_line, node_env_pairs, program_env, NodeChild, NodeSpawnOptions, NodeStdio};
    use std::io;
    use std::os::windows::io::{FromRawHandle, OwnedHandle, RawHandle};
    use std::sync::{Arc, Once, OnceLock};
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, SetHandleInformation, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
        HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Globalization::LCMapStringW;
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::Storage::FileSystem::{CreateFileA, CreateFileW, GetFileAttributesW};
    use windows_sys::Win32::System::Console::GetStdHandle;
    use windows_sys::Win32::System::Environment::{GetCurrentDirectoryW, GetEnvironmentVariableW};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    };
    use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeA};
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, GetExitCodeProcess, TerminateProcess, WaitForSingleObject, INFINITE, PROCESS_INFORMATION, STARTUPINFOW,
    };

    const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const STARTF_USESHOWWINDOW: u32 = 0x0000_0001;
    const STARTF_USESTDHANDLES: u32 = 0x0000_0100;
    const SW_HIDE: u16 = 0;
    const SW_SHOWDEFAULT: u16 = 10;
    const PIPE_ACCESS_INBOUND: u32 = 0x1;
    const PIPE_ACCESS_OUTBOUND: u32 = 0x2;
    const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
    const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
    const WRITE_DAC: u32 = 0x0004_0000;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    const FILE_GENERIC_READ: u32 = 0x0012_0089;
    const FILE_GENERIC_WRITE: u32 = 0x0012_0116;
    const OPEN_EXISTING: u32 = 3;
    const FILE_SHARE_READ_WRITE: u32 = 0x3;
    const PIPE_TYPE_BYTE_READMODE_BYTE_WAIT: u32 = 0;
    const LOCALE_INVARIANT: u32 = 0x7f;
    const LCMAP_UPPERCASE: u32 = 0x200;
    const HANDLE_FLAG_INHERIT: u32 = 0x1;
    const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    /// The C runtime's descriptor flags (process-stdio.c).
    const FOPEN: u8 = 0x01;
    const FPIPE: u8 = 0x08;
    const FDEV: u8 = 0x40;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// LCMapStringW(LOCALE_INVARIANT, LCMAP_UPPERCASE): libuv's `env_strncmp`'s upper case.
    pub(super) fn upper(name: &str) -> Vec<u16> {
        let src: Vec<u16> = name.encode_utf16().collect();
        if src.is_empty() {
            return src;
        }
        let mut out = vec![0u16; src.len()];
        // SAFETY: both buffers are `src.len()` units long.
        let n = unsafe { LCMapStringW(LOCALE_INVARIANT, LCMAP_UPPERCASE, src.as_ptr(), src.len() as i32, out.as_mut_ptr(), out.len() as i32) };
        if n as usize != src.len() {
            return name.to_uppercase().encode_utf16().collect();
        }
        out
    }

    /// GetEnvironmentVariableW of the launcher's own environment (`None` when it has none).
    fn own_var(name: &str) -> Option<String> {
        let w = wide(name);
        // SAFETY: a null buffer of size 0 asks for the size.
        let size = unsafe { GetEnvironmentVariableW(w.as_ptr(), std::ptr::null_mut(), 0) };
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u16; size as usize];
        // SAFETY: `buf` has `size` units.
        let n = unsafe { GetEnvironmentVariableW(w.as_ptr(), buf.as_mut_ptr(), size) };
        buf.truncate(n as usize);
        Some(String::from_utf16_lossy(&buf))
    }

    fn current_dir() -> io::Result<Vec<u16>> {
        // SAFETY: size query, then a buffer of that size.
        let len = unsafe { GetCurrentDirectoryW(0, std::ptr::null_mut()) };
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0u16; len as usize];
        let r = unsafe { GetCurrentDirectoryW(len, buf.as_mut_ptr()) };
        if r == 0 || r >= len {
            return Err(io::Error::last_os_error());
        }
        buf.truncate(r as usize);
        Ok(buf)
    }

    fn is_sep(c: u16) -> bool {
        c == b'\\' as u16 || c == b'/' as u16 || c == b':' as u16
    }

    /// libuv's `search_path_join_test`.
    fn join_test(mut dir: &[u16], name: &[u16], ext: &[u16], cwd: &[u16]) -> Option<Vec<u16>> {
        let slash = |c: u16| c == b'\\' as u16 || c == b'/' as u16;
        let mut cwd_len = cwd.len();
        if dir.len() > 2 && slash(dir[0]) && slash(dir[1]) {
            // It's a UNC path so ignore cwd
            cwd_len = 0;
        } else if !dir.is_empty() && slash(dir[0]) {
            // It's a full path without drive letter, use cwd's drive letter only
            cwd_len = 2;
        } else if dir.len() >= 2 && dir[1] == b':' as u16 && (dir.len() < 3 || !slash(dir[2])) {
            // A relative path with drive letter: the cwd when it is on the same drive.
            let same_drive = cwd_len >= 2
                && char::from_u32(cwd[0] as u32).map(|c| c.to_ascii_lowercase()) == char::from_u32(dir[0] as u32).map(|c| c.to_ascii_lowercase())
                && cwd[1] == dir[1];
            if !same_drive {
                cwd_len = 0;
            } else {
                dir = &dir[2..];
            }
        } else if dir.len() > 2 && dir[1] == b':' as u16 {
            // It's an absolute path with drive letter: don't use the cwd at all
            cwd_len = 0;
        }
        let cwd_len = cwd_len.min(cwd.len());
        let mut result: Vec<u16> = cwd[..cwd_len].to_vec();
        if cwd_len > 0 && !is_sep(*result.last().unwrap()) {
            result.push(b'\\' as u16);
        }
        result.extend_from_slice(dir);
        if !dir.is_empty() && !is_sep(*result.last().unwrap()) {
            result.push(b'\\' as u16);
        }
        result.extend_from_slice(name);
        if !ext.is_empty() {
            if !name.is_empty() && *result.last().unwrap() != b'.' as u16 {
                result.push(b'.' as u16);
            }
            result.extend_from_slice(ext);
        }
        let mut z = result.clone();
        z.push(0);
        // SAFETY: a NUL-terminated path.
        let attrs = unsafe { GetFileAttributesW(z.as_ptr()) };
        (attrs != INVALID_FILE_ATTRIBUTES && attrs & FILE_ATTRIBUTE_DIRECTORY == 0).then_some(result)
    }

    /// libuv's `path_search_walk_ext`.
    fn walk_ext(dir: &[u16], name: &[u16], cwd: &[u16], name_has_ext: bool) -> Option<Vec<u16>> {
        if name_has_ext {
            if let Some(found) = join_test(dir, name, &[], cwd) {
                return Some(found);
            }
        }
        let com: Vec<u16> = "com".encode_utf16().collect();
        let exe: Vec<u16> = "exe".encode_utf16().collect();
        join_test(dir, name, &com, cwd).or_else(|| join_test(dir, name, &exe, cwd))
    }

    /// libuv's `search_path`: the program file CreateProcessW is given.
    fn search_path(file: &[u16], cwd: &[u16], path: &[u16]) -> Option<Vec<u16>> {
        if file.is_empty() || (file.len() == 1 && file[0] == b'.' as u16) {
            return None;
        }
        let start = file.iter().rposition(|&c| is_sep(c)).map_or(0, |i| i + 1);
        let name = &file[start..];
        let name_has_ext = name.iter().position(|&c| c == b'.' as u16).is_some_and(|dot| dot + 1 < name.len());
        if start != 0 {
            // The file has a path inside, don't use path
            return walk_ext(&file[..start], name, cwd, name_has_ext);
        }
        // The file is really only a name; look in cwd first, then scan path
        if let Some(found) = walk_ext(&[], file, cwd, name_has_ext) {
            return Some(found);
        }
        let mut i = 0usize;
        let mut first = true;
        while i < path.len() {
            if !first || path[0] == b';' as u16 {
                i += 1;
            }
            first = false;
            if i > path.len() {
                break;
            }
            let dir_start = i;
            let mut end = i;
            if end < path.len() && (path[end] == b'"' as u16 || path[end] == b'\'' as u16) {
                let quote = path[end];
                end = path[end + 1..].iter().position(|&c| c == quote).map_or(path.len(), |p| end + 1 + p);
            }
            end = path[end.min(path.len())..].iter().position(|&c| c == b';' as u16).map_or(path.len(), |p| end + p);
            i = end;
            if end == dir_start {
                continue;
            }
            let mut dir = &path[dir_start..end];
            if dir[0] == b'"' as u16 || dir[0] == b'\'' as u16 {
                dir = &dir[1..];
            }
            if let Some(&last) = dir.last() {
                if last == b'"' as u16 || last == b'\'' as u16 {
                    dir = &dir[..dir.len() - 1];
                }
            }
            if let Some(found) = walk_ext(dir, file, cwd, name_has_ext) {
                return Some(found);
            }
        }
        None
    }

    /// `uv_disable_stdio_inheritance` (Node calls it at start): the launcher's own standard handles
    /// are not inherited.
    fn disable_stdio_inheritance() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            for n in [-10i32, -11, -12] {
                // SAFETY: GetStdHandle and SetHandleInformation on whatever handle is there.
                unsafe {
                    let h = GetStdHandle(n as u32);
                    if !h.is_null() && h != INVALID_HANDLE_VALUE {
                        SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
                    }
                }
            }
        });
    }

    /// libuv's global job object (`uv__init_global_job_handle`).
    pub(crate) fn global_job() -> isize {
        static JOB: OnceLock<isize> = OnceLock::new();
        *JOB.get_or_init(|| unsafe {
            // SAFETY: plain Win32 calls with valid arguments; the handle lives as long as the process.
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return 0;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = windows_sys::Win32::System::JobObjects::JOB_OBJECT_LIMIT_BREAKAWAY_OK
                | windows_sys::Win32::System::JobObjects::JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK
                | windows_sys::Win32::System::JobObjects::JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
                | windows_sys::Win32::System::JobObjects::JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const std::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            job as isize
        })
    }

    /// Puts a process in libuv's global job object (a failure, a process in another job that
    /// allows no nesting, is ignored as libuv ignores ERROR_ACCESS_DENIED).
    pub fn assign_to_global_job(process: isize) {
        let job = global_job();
        if job != 0 && process != 0 {
            // SAFETY: both handles are valid.
            unsafe {
                AssignProcessToJobObject(job as HANDLE, process as HANDLE);
            }
        }
    }

    /// libuv's `uv__create_stdio_pipe_pair` for Node's `pipe` (readable and writable for the
    /// child): the server end for the launcher (overlapped), the client end for the child (inherited).
    fn pipe_pair() -> io::Result<(OwnedHandle, OwnedHandle)> {
        // (libuv names the pipe after its handle's address and the process id.)
        let mark = Box::new(0u8);
        let mut random = &*mark as *const u8 as usize;
        let server_access = PIPE_ACCESS_INBOUND | PIPE_ACCESS_OUTBOUND | FILE_FLAG_OVERLAPPED | WRITE_DAC;
        let client_access = GENERIC_READ | GENERIC_WRITE | WRITE_DAC;
        let pid = std::process::id();
        let (server, name) = loop {
            let name = format!("\\\\?\\pipe\\uv\\{random:016X}-{pid}\0");
            // SAFETY: a NUL-terminated name.
            let h = unsafe {
                CreateNamedPipeA(
                    name.as_ptr(),
                    server_access | FILE_FLAG_FIRST_PIPE_INSTANCE,
                    PIPE_TYPE_BYTE_READMODE_BYTE_WAIT,
                    1,
                    65536,
                    65536,
                    0,
                    std::ptr::null(),
                )
            };
            if h != INVALID_HANDLE_VALUE {
                break (unsafe { OwnedHandle::from_raw_handle(h as RawHandle) }, name);
            }
            let err = unsafe { GetLastError() };
            if err != ERROR_PIPE_BUSY && err != ERROR_ACCESS_DENIED {
                return Err(io::Error::from_raw_os_error(err as i32));
            }
            random = random.wrapping_add(1);
        };
        let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: std::ptr::null_mut(), bInheritHandle: 1 };
        // SAFETY: the pipe's NUL-terminated name.
        let client = unsafe { CreateFileA(name.as_ptr(), client_access, 0, &sa, OPEN_EXISTING, 0, std::ptr::null_mut()) };
        if client == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let client = unsafe { OwnedHandle::from_raw_handle(client as RawHandle) };
        use std::os::windows::io::AsRawHandle;
        // SAFETY: the server end, connected already (both ends exist).
        if unsafe { ConnectNamedPipe(server.as_raw_handle() as HANDLE, std::ptr::null_mut()) } == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_PIPE_CONNECTED {
                return Err(io::Error::from_raw_os_error(err as i32));
            }
        }
        drop(mark);
        Ok((server, client))
    }

    /// `uv__create_nul_handle`.
    fn nul_handle(access: u32) -> io::Result<OwnedHandle> {
        let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: std::ptr::null_mut(), bInheritHandle: 1 };
        let name = wide("NUL");
        // SAFETY: a NUL-terminated name.
        let h = unsafe { CreateFileW(name.as_ptr(), access, FILE_SHARE_READ_WRITE, &sa, OPEN_EXISTING, 0, std::ptr::null_mut()) };
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { OwnedHandle::from_raw_handle(h as RawHandle) })
    }

    pub struct Stdin(OwnedHandle);

    impl Stdin {
        /// The parent's end of the child's input to write to (`child.stdin.write`); dropping the
        /// writer closes it (`child.stdin.end()`). Needs the tokio runtime.
        pub fn into_writer(self) -> io::Result<super::NodeChildInput> {
            use std::os::windows::io::IntoRawHandle;
            // SAFETY: an overlapped named pipe handle we own, handed over.
            let pipe = unsafe { tokio::net::windows::named_pipe::NamedPipeServer::from_raw_handle(self.0.into_raw_handle())? };
            Ok(Box::pin(pipe))
        }
    }

    /// The process handle, and libuv's `exit_signal`: the signal of the last kill that was sent.
    struct ProcessHandle(HANDLE, std::sync::Mutex<Option<String>>);
    // SAFETY: a process handle may be used from any thread.
    unsafe impl Send for ProcessHandle {}
    unsafe impl Sync for ProcessHandle {}
    impl Drop for ProcessHandle {
        fn drop(&mut self) {
            // SAFETY: the handle is ours and closed once.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    pub struct Process(Arc<ProcessHandle>);

    #[derive(Clone)]
    pub struct Killer(Arc<ProcessHandle>);

    impl Killer {
        /// libuv's `uv__kill` for the signals that end a process.
        pub fn kill_with(&self, signal: &str) -> bool {
            if !matches!(signal, "SIGTERM" | "SIGKILL" | "SIGINT" | "SIGQUIT") {
                return false;
            }
            // SAFETY: the handle is open while this lives.
            if unsafe { TerminateProcess(self.0 .0, 1) } != 0 {
                *self.0 .1.lock().unwrap() = Some(signal.to_owned());
                return true;
            }
            false
        }

        /// What libuv reports: the signal of a kill that was sent, else the exit code.
        pub fn exit_of(&self, status: std::process::ExitStatus) -> super::NodeExit {
            match self.0 .1.lock().unwrap().clone() {
                Some(signal) => super::NodeExit { code: None, signal: Some(signal) },
                None => super::NodeExit { code: status.code().map(|c| c as u32 as i64), signal: None },
            }
        }
    }

    impl Process {
        pub fn killer(&self) -> Killer {
            Killer(self.0.clone())
        }

        pub fn raw(&self) -> isize {
            self.0 .0 as isize
        }

        pub async fn wait(self) -> io::Result<std::process::ExitStatus> {
            let handle = self.0.clone();
            tokio::task::spawn_blocking(move || {
                // SAFETY: the handle is open while `handle` lives.
                unsafe {
                    WaitForSingleObject(handle.0, INFINITE);
                    let mut code = 0u32;
                    if GetExitCodeProcess(handle.0, &mut code) == 0 {
                        return Err(io::Error::last_os_error());
                    }
                    use std::os::windows::process::ExitStatusExt;
                    Ok(std::process::ExitStatus::from_raw(code))
                }
            })
            .await
            .map_err(io::Error::other)?
        }
    }

    fn output(server: OwnedHandle) -> io::Result<super::NodeChildOutput> {
        use std::os::windows::io::IntoRawHandle;
        // SAFETY: an overlapped named pipe handle we own, handed over.
        let pipe = unsafe { tokio::net::windows::named_pipe::NamedPipeServer::from_raw_handle(server.into_raw_handle())? };
        Ok(Box::pin(pipe))
    }

    pub fn spawn(file: &str, args: &[String], options: &NodeSpawnOptions) -> io::Result<NodeChild> {
        disable_stdio_inheritance();
        let application = wide(file);
        let mut arguments = wide(&command_line(file, args, options.windows_verbatim_arguments));
        let env_pairs = match &options.env {
            Some(env) => node_env_pairs(env),
            None => node_env_pairs(&super::process_env()),
        };
        let entries: Vec<String> = env_pairs.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let block = program_env(&entries, &upper, &own_var);
        let mut env: Vec<u16> = Vec::new();
        for entry in &block {
            env.extend(entry.encode_utf16());
            env.push(0);
        }
        env.push(0);
        let cwd: Vec<u16> = match &options.cwd {
            Some(cwd) => cwd.encode_utf16().collect(),
            None => current_dir()?,
        };
        // PATH: the child's block's (find_path: the first entry named PATH in any case), else ours.
        let path: Vec<u16> = block
            .iter()
            .find(|e| e.len() >= 5 && e[..5].eq_ignore_ascii_case("PATH="))
            .map(|e| e[5..].encode_utf16().collect())
            .or_else(|| own_var("PATH").map(|p| p.encode_utf16().collect()))
            .unwrap_or_default();

        // The child's handles (made before the program is looked for, as libuv does).
        let mut servers: Vec<Option<OwnedHandle>> = Vec::new();
        let mut child_handles: Vec<OwnedHandle> = Vec::new();
        let mut flags: Vec<u8> = Vec::new();
        for (i, stdio) in options.stdio.iter().enumerate() {
            match stdio {
                NodeStdio::Pipe => {
                    let (server, client) = pipe_pair()?;
                    servers.push(Some(server));
                    child_handles.push(client);
                    flags.push(FOPEN | FPIPE);
                }
                NodeStdio::Ignore => {
                    let access = if i == 0 { FILE_GENERIC_READ } else { FILE_GENERIC_WRITE | FILE_READ_ATTRIBUTES };
                    servers.push(None);
                    child_handles.push(nul_handle(access)?);
                    flags.push(FOPEN | FDEV);
                }
            }
        }
        use std::os::windows::io::AsRawHandle;
        // The C runtime's descriptor table: int count, a flag byte each, a HANDLE each (unaligned).
        let mut buffer: Vec<u8> = Vec::new();
        buffer.extend_from_slice(&(3i32).to_le_bytes());
        buffer.extend_from_slice(&flags);
        for h in &child_handles {
            buffer.extend_from_slice(&(h.as_raw_handle() as usize).to_le_bytes());
        }

        let Some(mut application_path) = search_path(&application[..application.len() - 1], &cwd, &path) else {
            return Err(io::Error::from_raw_os_error(ERROR_FILE_NOT_FOUND as i32));
        };
        application_path.push(0);
        let mut cwd_z = cwd.clone();
        cwd_z.push(0);

        // SAFETY: zeroed plain data, filled below.
        let mut startup: STARTUPINFOW = unsafe { std::mem::zeroed() };
        startup.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        startup.dwFlags = STARTF_USESTDHANDLES | STARTF_USESHOWWINDOW;
        startup.cbReserved2 = buffer.len() as u16;
        startup.lpReserved2 = buffer.as_mut_ptr();
        startup.hStdInput = child_handles[0].as_raw_handle() as HANDLE;
        startup.hStdOutput = child_handles[1].as_raw_handle() as HANDLE;
        startup.hStdError = child_handles[2].as_raw_handle() as HANDLE;
        let mut process_flags = CREATE_UNICODE_ENVIRONMENT;
        // (No handle is inherited from the launcher: "pipe" and "ignore" only.)
        if options.windows_hide {
            process_flags |= CREATE_NO_WINDOW;
        }
        startup.wShowWindow = if options.windows_hide { SW_HIDE } else { SW_SHOWDEFAULT };
        if options.detached {
            process_flags |= DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
        }
        // SAFETY: zeroed plain data the call fills.
        let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: every pointer is to a live, NUL-terminated buffer of ours.
        let ok = unsafe {
            CreateProcessW(
                application_path.as_ptr(),
                arguments.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
                process_flags,
                env.as_ptr() as *const std::ffi::c_void,
                cwd_z.as_ptr(),
                &startup,
                &mut info,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if !options.detached {
            assign_to_global_job(info.hProcess as isize);
        }
        // SAFETY: the thread handle is ours; libuv closes it at once.
        unsafe {
            CloseHandle(info.hThread);
        }
        // (The child's ends are closed now that it has them: uv__stdio_destroy.)
        drop(child_handles);
        let mut servers = servers.into_iter();
        let stdin = servers.next().flatten().map(Stdin);
        let stdout = servers.next().flatten().map(output).transpose()?;
        let stderr = servers.next().flatten().map(output).transpose()?;
        Ok(NodeChild {
            pid: info.dwProcessId,
            process: Process(Arc::new(ProcessHandle(info.hProcess, std::sync::Mutex::new(None)))),
            stdin,
            stdout,
            stderr,
        })
    }
}

#[cfg(windows)]
pub use imp::assign_to_global_job;

/// LCMapStringW's invariant upper case of a name (Windows), as libuv compares environment names.
#[cfg(windows)]
pub fn env_upper(name: &str) -> Vec<u16> {
    imp::upper(name)
}

#[cfg(not(windows))]
mod imp {
    use super::{NodeChild, NodeSpawnOptions, NodeStdio};
    use std::io;
    use std::process::Stdio;

    pub struct Stdin(tokio::process::ChildStdin);

    impl Stdin {
        /// The parent's end of the child's input to write to; dropping the writer closes it.
        pub fn into_writer(self) -> io::Result<super::NodeChildInput> {
            Ok(Box::pin(self.0))
        }
    }

    pub struct Process(tokio::process::Child, u32);

    #[derive(Clone)]
    pub struct Killer(u32);

    /// A signal's number by Node's name of it (os.constants.signals, the ones a launcher sends).
    fn signal_number(name: &str) -> Option<i32> {
        Some(match name {
            "SIGTERM" => libc::SIGTERM,
            "SIGKILL" => libc::SIGKILL,
            "SIGINT" => libc::SIGINT,
            "SIGQUIT" => libc::SIGQUIT,
            "SIGHUP" => libc::SIGHUP,
            "SIGUSR1" => libc::SIGUSR1,
            "SIGUSR2" => libc::SIGUSR2,
            _ => return None,
        })
    }

    fn signal_name(n: i32) -> String {
        match n {
            libc::SIGTERM => "SIGTERM",
            libc::SIGKILL => "SIGKILL",
            libc::SIGINT => "SIGINT",
            libc::SIGQUIT => "SIGQUIT",
            libc::SIGHUP => "SIGHUP",
            libc::SIGUSR1 => "SIGUSR1",
            libc::SIGUSR2 => "SIGUSR2",
            libc::SIGABRT => "SIGABRT",
            libc::SIGSEGV => "SIGSEGV",
            libc::SIGBUS => "SIGBUS",
            libc::SIGILL => "SIGILL",
            libc::SIGFPE => "SIGFPE",
            libc::SIGPIPE => "SIGPIPE",
            libc::SIGTRAP => "SIGTRAP",
            _ => return format!("SIG{n}"),
        }
        .to_owned()
    }

    impl Killer {
        pub fn kill_with(&self, signal: &str) -> bool {
            let Some(n) = signal_number(signal) else { return false };
            // SAFETY: kill(2) with a pid and a signal number.
            unsafe { libc::kill(self.0 as libc::pid_t, n) == 0 }
        }

        pub fn exit_of(&self, status: std::process::ExitStatus) -> super::NodeExit {
            use std::os::unix::process::ExitStatusExt;
            match status.signal() {
                Some(n) => super::NodeExit { code: None, signal: Some(signal_name(n)) },
                None => super::NodeExit { code: status.code().map(i64::from), signal: None },
            }
        }
    }

    impl Process {
        pub fn killer(&self) -> Killer {
            Killer(self.1)
        }

        pub async fn wait(mut self) -> io::Result<std::process::ExitStatus> {
            self.0.wait().await
        }
    }

    /// The environment block Node gives libuv (`envPairs`: "name=value" in the env object's key
    /// order, not sorted off Windows), made before the fork.
    struct EnvBlock {
        _strings: Vec<std::ffi::CString>,
        pointers: Vec<*const libc::c_char>,
    }

    // SAFETY: the pointers point into `_strings`, which the block owns and never changes; they are
    // only read, in the child.
    unsafe impl Send for EnvBlock {}
    unsafe impl Sync for EnvBlock {}

    impl EnvBlock {
        fn new(env: &[(String, String)]) -> io::Result<EnvBlock> {
            let strings = env
                .iter()
                .map(|(k, v)| std::ffi::CString::new(format!("{k}={v}")).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput)))
                .collect::<io::Result<Vec<_>>>()?;
            let mut pointers: Vec<*const libc::c_char> = strings.iter().map(|s| s.as_ptr()).collect();
            pointers.push(std::ptr::null());
            Ok(EnvBlock { _strings: strings, pointers })
        }

        /// libuv's uv__process_child_init: `environ = options->env`, just before its execvp.
        /// In the child, after the fork: no allocation, one store.
        fn install(&self) {
            #[cfg(target_os = "macos")]
            // SAFETY: _NSGetEnviron gives the address of the process's environ pointer.
            unsafe {
                *libc::_NSGetEnviron() = self.pointers.as_ptr() as *mut *mut libc::c_char;
            }
            #[cfg(not(target_os = "macos"))]
            {
                extern "C" {
                    static mut environ: *const *const libc::c_char;
                }
                // SAFETY: the child's own environ, set to a block that lives until the exec.
                unsafe {
                    environ = self.pointers.as_ptr();
                }
            }
        }
    }

    pub fn spawn(file: &str, args: &[String], options: &NodeSpawnOptions) -> io::Result<NodeChild> {
        let mut command = tokio::process::Command::new(file);
        command.args(args);
        // std's Command keeps the variables it is given in a sorted map, so a child got them in
        // name order where Node's comes with them in the env object's order. The block is put in
        // place in the child instead (the command's own environment left alone, so std's execvp
        // runs with it: PATH searched in the child's environment, as libuv's execvp does).
        let env = options.env.as_deref().map(EnvBlock::new).transpose()?;
        if let Some(cwd) = &options.cwd {
            command.current_dir(cwd);
        }
        let stdio = |s: NodeStdio| if s == NodeStdio::Pipe { Stdio::piped() } else { Stdio::null() };
        command.stdin(stdio(options.stdio[0])).stdout(stdio(options.stdio[1])).stderr(stdio(options.stdio[2]));
        let detached = options.detached;
        if detached || env.is_some() {
            // libuv's uv__process_child_init: setsid() for a detached child (a session of its own,
            // not only a process group), then `environ` set to the given block.
            // SAFETY: setsid is async-signal-safe and touches nothing of the parent's; install only
            // stores a pointer made before the fork.
            unsafe {
                command.pre_exec(move || {
                    if detached {
                        libc::setsid();
                    }
                    if let Some(env) = &env {
                        env.install();
                    }
                    Ok(())
                });
            }
        }
        command.kill_on_drop(false);
        let mut child = command.spawn()?;
        let pid = child.id().unwrap_or(0);
        let stdin = child.stdin.take().map(Stdin);
        let stdout = child.stdout.take().map(|s| Box::pin(s) as super::NodeChildOutput);
        let stderr = child.stderr.take().map(|s| Box::pin(s) as super::NodeChildOutput);
        Ok(NodeChild { pid, process: Process(child, pid), stdin, stdout, stderr })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_as_libuv() {
        assert_eq!(quote_cmd_arg(""), "\"\"");
        assert_eq!(quote_cmd_arg("hello"), "hello");
        assert_eq!(quote_cmd_arg("hello world"), "\"hello world\"");
        assert_eq!(quote_cmd_arg("hello\"world"), "\"hello\\\"world\"");
        assert_eq!(quote_cmd_arg("hello\"\"world"), "\"hello\\\"\\\"world\"");
        assert_eq!(quote_cmd_arg("hello\\world"), "hello\\world");
        assert_eq!(quote_cmd_arg("hello\\\\world"), "hello\\\\world");
        assert_eq!(quote_cmd_arg("hello\\\"world"), "\"hello\\\\\\\"world\"");
        assert_eq!(quote_cmd_arg("hello\\\\\"world"), "\"hello\\\\\\\\\\\"world\"");
        assert_eq!(quote_cmd_arg("hello world\\"), "\"hello world\\\\\"");
        assert_eq!(command_line("C:\\x\\Dolphin.exe", &["-u".into(), "C:\\a b".into()], false), "C:\\x\\Dolphin.exe -u \"C:\\a b\"");
        assert_eq!(command_line("C:\\a b\\D.exe", &["".into()], false), "\"C:\\a b\\D.exe\" \"\"");
        assert_eq!(command_line("C:\\a b\\D.exe", &["x y".into()], true), "C:\\a b\\D.exe x y");
    }

    #[test]
    fn sorts_the_environment_as_node_and_libuv() {
        let env = vec![("b".to_owned(), "1".to_owned()), ("Path".to_owned(), "p".to_owned()), ("B".to_owned(), "2".to_owned()), ("a".to_owned(), "3".to_owned())];
        // Node: sorted by code units, "B" before "b" (the first of the two kept).
        assert_eq!(node_env_pairs(&env), vec![("B".into(), "2".into()), ("Path".into(), "p".into()), ("a".into(), "3".into())]);
        let upper = |s: &str| s.to_uppercase().encode_utf16().collect::<Vec<u16>>();
        let own = |name: &str| (name == "TEMP" || name == "WINDIR").then(|| format!("own {name}"));
        let entries: Vec<String> = ["Path=p", "a=3", "B=2", "zz=1"].iter().map(|s| s.to_string()).collect();
        assert_eq!(program_env(&entries, &upper, &own), ["a=3", "B=2", "Path=p", "TEMP=own TEMP", "WINDIR=own WINDIR", "zz=1"]);
    }

    /// Off Windows a child gets the environment in the order it was given, as libuv passes Node's
    /// `envPairs` (std's Command would sort it: A, B, C). `env` prints its environment in order.
    #[cfg(unix)]
    #[tokio::test]
    async fn gives_the_environment_in_its_order() {
        use tokio::io::AsyncReadExt;
        let env: Vec<(String, String)> = [("B", "1"), ("A", "2"), ("C", "3 4"), ("a", "5")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let options = NodeSpawnOptions { env: Some(env), stdio: [NodeStdio::Ignore, NodeStdio::Pipe, NodeStdio::Ignore], ..Default::default() };
        let mut child = spawn("/usr/bin/env", &[], &options).unwrap();
        let mut out = String::new();
        child.stdout.take().unwrap().read_to_string(&mut out).await.unwrap();
        assert_eq!(child.wait_exit().await.unwrap().code, Some(0));
        assert_eq!(out, "B=1\nA=2\nC=3 4\na=5\n");
    }

    /// `child.stdin.write(text); child.stdin.end()`: the program reads it to its end (findstr, which
    /// prints the lines that hold "b", and sort elsewhere).
    #[tokio::test]
    async fn writes_the_input_and_closes_it() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (program, args): (&str, Vec<String>) = if cfg!(windows) { ("findstr", vec!["b".into()]) } else { ("sort", vec![]) };
        let mut child = spawn(program, &args, &NodeSpawnOptions { stdio: [NodeStdio::Pipe, NodeStdio::Pipe, NodeStdio::Ignore], windows_hide: true, ..Default::default() }).unwrap();
        let mut input = child.stdin.take().unwrap().into_writer().unwrap();
        input.write_all(b"c\nb\na b\n").await.unwrap();
        drop(input);
        let mut out = String::new();
        child.stdout.take().unwrap().read_to_string(&mut out).await.unwrap();
        let exit = child.wait_exit().await.unwrap();
        assert_eq!(exit.code, Some(0));
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines, if cfg!(windows) { vec!["b", "a b"] } else { vec!["a b", "b", "c"] });
    }
}
