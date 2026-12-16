//! The message of a Node `fs` error, for the log lines that carry one (`err.message`):
//! `EBUSY: resource busy or locked, rename 'C:\a' -> 'C:\b'`. The code and its words are libuv's
//! (`uv_translate_sys_error`, `uv_strerror`) for the system errors a file operation of this crate can
//! meet; any other system error is libuv's `UNKNOWN: unknown error`.

use std::io;
use std::path::Path;

/// libuv's name and words for a system error code (Win32 `GetLastError`, or `errno`).
pub fn uv_code(os_error: i32) -> (&'static str, &'static str) {
    let code = uv_name(os_error);
    let words = match code {
        "ENOENT" => "no such file or directory",
        "EACCES" => "permission denied",
        "EPERM" => "operation not permitted",
        "EBUSY" => "resource busy or locked",
        "EEXIST" => "file already exists",
        "ENOTEMPTY" => "directory not empty",
        "EXDEV" => "cross-device link not permitted",
        "ENOSPC" => "no space left on device",
        "EROFS" => "read-only file system",
        "ENAMETOOLONG" => "name too long",
        "EMFILE" => "too many open files",
        "EISDIR" => "illegal operation on a directory",
        "ENOTDIR" => "not a directory",
        "EINVAL" => "invalid argument",
        "EIO" => "i/o error",
        "EBADF" => "bad file descriptor",
        "ENOTSUP" => "operation not supported on socket",
        "ECANCELED" => "operation canceled",
        _ => "unknown error",
    };
    (code, words)
}

#[cfg(windows)]
fn uv_name(os_error: i32) -> &'static str {
    // libuv src/win/error.c, uv_translate_sys_error.
    match os_error {
        2 | 3 | 15 | 123 | 126 | 161 | 203 | 267 | 4392 => "ENOENT",
        5 | 1314 => "EPERM",
        740 | 998 | 1920 => "EACCES",
        32 | 33 | 231 => "EBUSY",
        80 | 183 => "EEXIST",
        145 => "ENOTEMPTY",
        17 => "EXDEV",
        39 | 112 | 1100 => "ENOSPC",
        19 => "EROFS",
        111 | 206 => "ENAMETOOLONG",
        4 => "EMFILE",
        6 => "EBADF",
        50 => "ENOTSUP",
        13 | 87 => "EINVAL",
        995 => "ECANCELED",
        23 | 31 | 1117 | 1129 => "EIO",
        _ => "UNKNOWN",
    }
}

#[cfg(unix)]
fn uv_name(os_error: i32) -> &'static str {
    match os_error {
        libc::ENOENT => "ENOENT",
        libc::EACCES => "EACCES",
        libc::EPERM => "EPERM",
        libc::EBUSY => "EBUSY",
        libc::EEXIST => "EEXIST",
        libc::ENOTEMPTY => "ENOTEMPTY",
        libc::EXDEV => "EXDEV",
        libc::ENOSPC => "ENOSPC",
        libc::EROFS => "EROFS",
        libc::ENAMETOOLONG => "ENAMETOOLONG",
        libc::EMFILE => "EMFILE",
        libc::EISDIR => "EISDIR",
        libc::ENOTDIR => "ENOTDIR",
        libc::EINVAL => "EINVAL",
        libc::EIO => "EIO",
        libc::EBADF => "EBADF",
        libc::ENOTSUP => "ENOTSUP",
        libc::ECANCELED => "ECANCELED",
        _ => "UNKNOWN",
    }
}

/// `err.message` as Node words a failed `fs` call: `<CODE>: <words>, <syscall> '<path>'`, with
/// ` -> '<dest>'` for a call with two paths. An error that is not the system's (made by a test, or
/// by this code) keeps its own text.
pub fn message(err: &io::Error, syscall: &str, path: &Path, dest: Option<&Path>) -> String {
    let Some(os_error) = err.raw_os_error() else {
        return err.to_string();
    };
    let (code, words) = uv_code(os_error);
    match dest {
        Some(dest) => format!("{code}: {words}, {syscall} '{}' -> '{}'", path.display(), dest.display()),
        None => format!("{code}: {words}, {syscall} '{}'", path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_a_missing_file_as_node_does() {
        let missing = crate::test_support::scratch("node-error").join("missing").join("file.txt");
        let err = std::fs::read(&missing).unwrap_err();
        assert_eq!(
            message(&err, "open", &missing, None),
            format!("ENOENT: no such file or directory, open '{}'", missing.display())
        );
        let err = std::fs::rename(&missing, missing.with_extension("b")).unwrap_err();
        assert_eq!(
            message(&err, "rename", &missing, Some(&missing.with_extension("b"))),
            format!(
                "ENOENT: no such file or directory, rename '{}' -> '{}'",
                missing.display(),
                missing.with_extension("b").display()
            )
        );
    }
}
