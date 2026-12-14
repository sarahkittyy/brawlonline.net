//! Node's file errors, as the launcher's logs and answers word them (`String(err)`, `err.message`):
//! "ENOENT: no such file or directory, open 'C:\\x.brep'". Not a file of the TypeScript.
//!
//! Not ppo-common's `node_error`: its code for Windows' error 267 (a file listed as a folder) is
//! ENOENT, where libuv's and this table's is ENOTDIR ("ENOTDIR: not a directory, scandir '...'":
//! provider.json has the line).
//!
//! TODO(port): this belongs in ppo-common (Node's fs errors) for the other crates.

use std::fmt;
use std::io;

/// A failed `fs` call: libuv's code for the system's error, its text, the call and the path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeFsError {
    pub code: &'static str,
    /// `err.message`.
    pub message: String,
}

impl fmt::Display for NodeFsError {
    /// `String(err)`: "Error: <message>".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Error: {}", self.message)
    }
}

impl std::error::Error for NodeFsError {}

/// The error Node throws for a failed call on an open file ("read", "fstat"): no path in it.
pub fn node_fd_error(err: &io::Error, syscall: &str) -> NodeFsError {
    let code = code_of(err);
    NodeFsError { code, message: format!("{code}: {}, {syscall}", description(code)) }
}

/// Reading a folder as a file: `EISDIR: illegal operation on a directory, read`.
pub fn is_a_directory() -> NodeFsError {
    NodeFsError { code: "EISDIR", message: format!("EISDIR: {}, read", description("EISDIR")) }
}

/// The error Node would throw for `err` from `syscall` ("open", "stat", "read", "scandir", ...) on `path`.
pub fn node_fs_error(err: &io::Error, syscall: &str, path: &str) -> NodeFsError {
    let mut code = code_of(err);
    // Windows refuses to open a folder as a file with "access denied"; libuv says what it was.
    if cfg!(windows) && code == "EPERM" && syscall == "open" && std::path::Path::new(path).is_dir() {
        code = "EISDIR";
    }
    NodeFsError { code, message: format!("{code}: {}, {syscall} '{path}'", description(code)) }
}

#[cfg(windows)]
fn code_of(err: &io::Error) -> &'static str {
    // libuv's uv_translate_sys_error (src/win/error.c), for what a file call can fail with.
    match err.raw_os_error() {
        Some(2 | 3 | 15 | 53 | 67 | 123 | 126 | 161 | 1920) => "ENOENT",
        Some(5 | 1314) => "EPERM",
        Some(32 | 33 | 231 | 535) => "EBUSY",
        Some(4) => "EMFILE",
        Some(80 | 183) => "EEXIST",
        Some(39 | 112) => "ENOSPC",
        Some(206) => "ENAMETOOLONG",
        Some(267) => "ENOTDIR",
        Some(145) => "ENOTEMPTY",
        Some(8 | 14) => "ENOMEM",
        Some(17) => "EXDEV",
        Some(19) => "EROFS",
        Some(87 | 13) => "EINVAL",
        Some(1) => "EISDIR",
        Some(6) => "EBADF",
        Some(1117 | 1005 | 1106 | 23 | 1127 | 1129) => "EIO",
        _ => by_kind(err),
    }
}

#[cfg(not(windows))]
fn code_of(err: &io::Error) -> &'static str {
    by_kind(err)
}

fn by_kind(err: &io::Error) -> &'static str {
    match err.kind() {
        io::ErrorKind::NotFound => "ENOENT",
        io::ErrorKind::PermissionDenied => {
            if cfg!(windows) {
                "EPERM"
            } else {
                "EACCES"
            }
        }
        io::ErrorKind::AlreadyExists => "EEXIST",
        io::ErrorKind::InvalidInput => "EINVAL",
        io::ErrorKind::IsADirectory => "EISDIR",
        io::ErrorKind::NotADirectory => "ENOTDIR",
        io::ErrorKind::DirectoryNotEmpty => "ENOTEMPTY",
        io::ErrorKind::StorageFull => "ENOSPC",
        io::ErrorKind::ResourceBusy => "EBUSY",
        io::ErrorKind::ReadOnlyFilesystem => "EROFS",
        io::ErrorKind::InvalidFilename => "ENAMETOOLONG",
        io::ErrorKind::OutOfMemory => "ENOMEM",
        io::ErrorKind::CrossesDevices => "EXDEV",
        _ => "UNKNOWN",
    }
}

fn description(code: &str) -> &'static str {
    match code {
        "ENOENT" => "no such file or directory",
        "EPERM" => "operation not permitted",
        "EACCES" => "permission denied",
        "EBUSY" => "resource busy or locked",
        "EMFILE" => "too many open files",
        "EEXIST" => "file already exists",
        "ENOSPC" => "no space left on device",
        "ENAMETOOLONG" => "name too long",
        "ENOTDIR" => "not a directory",
        "ENOTEMPTY" => "directory not empty",
        "ENOMEM" => "not enough memory",
        "EXDEV" => "cross-device link not permitted",
        "EROFS" => "read-only file system",
        "EBADF" => "bad file descriptor",
        "EISDIR" => "illegal operation on a directory",
        "EINVAL" => "invalid argument",
        "EIO" => "i/o error",
        _ => "unknown error",
    }
}

/// A file's time as Node's `Stats` has it in milliseconds (`mtimeMs`, `birthtimeMs`): seconds and
/// nanoseconds made one double.
pub fn time_ms(time: std::time::SystemTime) -> f64 {
    let (seconds, nanos) = match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => (d.as_secs() as f64, d.subsec_nanos() as f64),
        // Before 1970: whole seconds down, the rest up, as a timespec has it.
        Err(e) => {
            let d = e.duration();
            if d.subsec_nanos() == 0 {
                (-(d.as_secs() as f64), 0.0)
            } else {
                (-(d.as_secs() as f64) - 1.0, 1e9 - d.subsec_nanos() as f64)
            }
        }
    };
    seconds * 1e3 + nanos / 1e6
}
