//! Node's error codes (`err.code`: "ENOENT", "EPERM", "EBUSY" ...) for a Rust I/O error. The
//! TypeScript decides by them (a rename tried again on EPERM / EACCES / EBUSY, a refused spawn told
//! apart from a missing file), and Windows' codes are libuv's translation of the system error
//! (uv_translate_sys_error), not errno's: "access denied" is EPERM there, a sharing violation EBUSY.
//!
//! TODO(port): use ppo_common's once it has one (PORT_NOTES.md, "Needs from others").

use std::io;

/// `err.code` as Node would give it, or "UNKNOWN" (libuv's UV_UNKNOWN) for an error it has no name for.
pub fn node_error_code(err: &io::Error) -> &'static str {
    if let Some(raw) = err.raw_os_error() {
        if let Some(code) = os_error_code(raw) {
            return code;
        }
    }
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
        io::ErrorKind::TimedOut => "ETIMEDOUT",
        io::ErrorKind::Interrupted => "EINTR",
        io::ErrorKind::OutOfMemory => "ENOMEM",
        io::ErrorKind::BrokenPipe => "EPIPE",
        _ => "UNKNOWN",
    }
}

/// libuv's uv_translate_sys_error (src/win/error.c), the file and process errors.
#[cfg(windows)]
fn os_error_code(raw: i32) -> Option<&'static str> {
    Some(match raw {
        1 => "EISDIR",        // ERROR_INVALID_FUNCTION
        2 | 3 | 15 | 53 | 67 | 123 | 126 | 161 => "ENOENT", // FILE_NOT_FOUND, PATH_NOT_FOUND, INVALID_DRIVE, BAD_NETPATH, BAD_NET_NAME, INVALID_NAME, MOD_NOT_FOUND, BAD_PATHNAME
        4 => "EMFILE",        // ERROR_TOO_MANY_OPEN_FILES
        5 | 1314 => "EPERM",  // ERROR_ACCESS_DENIED, ERROR_PRIVILEGE_NOT_HELD
        6 => "EBADF",         // ERROR_INVALID_HANDLE
        8 | 14 => "ENOMEM",   // ERROR_NOT_ENOUGH_MEMORY, ERROR_OUTOFMEMORY
        12 | 13 | 87 | 1464 => "EINVAL", // INVALID_ACCESS, INVALID_DATA, INVALID_PARAMETER, SYMLINK_NOT_SUPPORTED
        17 => "EXDEV",        // ERROR_NOT_SAME_DEVICE
        19 => "EROFS",        // ERROR_WRITE_PROTECT
        32 | 33 | 231 | 535 => "EBUSY", // SHARING_VIOLATION, LOCK_VIOLATION, PIPE_BUSY, PIPE_CONNECTED
        39 | 112 | 277 | 1100 => "ENOSPC", // HANDLE_DISK_FULL, DISK_FULL, EA_TABLE_FULL, END_OF_MEDIA
        50 => "ENOTSUP",      // ERROR_NOT_SUPPORTED
        80 | 183 => "EEXIST", // ERROR_FILE_EXISTS, ERROR_ALREADY_EXISTS
        109 | 232 | 233 => "EPIPE", // BROKEN_PIPE, NO_DATA, PIPE_NOT_CONNECTED
        111 | 122 => "ENOBUFS", // BUFFER_OVERFLOW, INSUFFICIENT_BUFFER
        145 => "ENOTEMPTY",   // ERROR_DIR_NOT_EMPTY
        206 => "ENAMETOOLONG", // ERROR_FILENAME_EXCED_RANGE
        267 => "ENOTDIR",     // ERROR_DIRECTORY
        740 | 998 | 1920 => "EACCES", // ELEVATION_REQUIRED, NOACCESS, CANT_ACCESS_FILE
        995 => "ECANCELED",   // ERROR_OPERATION_ABORTED
        23 | 31 | 1067 | 1101..=1106 | 1117 | 1118 | 1129 | 1130 | 1166 => "EIO", // CRC, GEN_FAILURE, tape and device errors
        1223 => "ECANCELED",  // ERROR_CANCELLED
        1460 => "ETIMEDOUT",  // ERROR_TIMEOUT (WAIT_TIMEOUT)
        1921 => "ELOOP",      // ERROR_CANT_RESOLVE_FILENAME
        4390 => "EINVAL",     // ERROR_NOT_A_REPARSE_POINT
        _ => return None,
    })
}

/// errno's names, the ones the launcher's code asks for or its messages show.
#[cfg(not(windows))]
fn os_error_code(raw: i32) -> Option<&'static str> {
    // (Linux's and macOS's numbers agree for these.)
    Some(match raw {
        1 => "EPERM",
        2 => "ENOENT",
        4 => "EINTR",
        5 => "EIO",
        9 => "EBADF",
        12 => "ENOMEM",
        13 => "EACCES",
        16 => "EBUSY",
        17 => "EEXIST",
        18 => "EXDEV",
        20 => "ENOTDIR",
        21 => "EISDIR",
        22 => "EINVAL",
        23 => "ENFILE",
        24 => "EMFILE",
        26 => "ETXTBSY",
        27 => "EFBIG",
        28 => "ENOSPC",
        30 => "EROFS",
        32 => "EPIPE",
        #[cfg(target_os = "linux")]
        36 => "ENAMETOOLONG",
        #[cfg(target_os = "linux")]
        39 => "ENOTEMPTY",
        #[cfg(target_os = "linux")]
        40 => "ELOOP",
        #[cfg(target_os = "macos")]
        63 => "ENAMETOOLONG",
        #[cfg(target_os = "macos")]
        66 => "ENOTEMPTY",
        #[cfg(target_os = "macos")]
        62 => "ELOOP",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_enoent() {
        let err = std::fs::read("this folder is not here/nor this file").unwrap_err();
        assert_eq!(node_error_code(&err), "ENOENT");
    }

    #[cfg(windows)]
    #[test]
    fn windows_errors_are_libuvs() {
        assert_eq!(node_error_code(&io::Error::from_raw_os_error(5)), "EPERM");
        assert_eq!(node_error_code(&io::Error::from_raw_os_error(32)), "EBUSY");
        assert_eq!(node_error_code(&io::Error::from_raw_os_error(740)), "EACCES");
        assert_eq!(node_error_code(&io::Error::from_raw_os_error(145)), "ENOTEMPTY");
        assert_eq!(node_error_code(&io::Error::from_raw_os_error(0x0FFF_0000)), "UNKNOWN");
    }
}
