//! Node's file system errors, as the launcher's code reads them: `err.code` ("ENOENT", "EBUSY",
//! ...) decides what happens next (try again, give up, ignore), and `err.message`
//! ("ENOENT: no such file or directory, stat 'C:\x'") goes to the log and often to the player.
//! Not a file of the TypeScript: what `utils/remove_tree.ts`, `move_tree.ts`, `copy_file.ts` and
//! `download.ts` stand on, and for other ports that branch on `err.code`.
//!
//! [`code_of`] gives the code Node (libuv) gives for the same failure of the system: on Windows
//! by libuv's table of Win32 errors (a file another program holds is EBUSY, "access denied" is
//! EPERM), elsewhere the errno's own name. [`code_of_call`] is the code of a failed fs call: libuv's
//! fs.c decides some by the call, whatever the table says (a file listed as a folder is ENOTDIR,
//! though Windows' error 267 is ENOENT in the table and for `rmdir`). The `NodeError::from_io*`
//! constructors use it.

use std::fmt;
use std::io;
use std::path::Path;

/// A JavaScript `Error` with Node's `code`, `syscall`, `path` and `dest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeError {
    /// `err.code`, or "" for an error without one (`new Error(message)`).
    pub code: String,
    /// `err.message`.
    pub message: String,
    pub syscall: Option<String>,
    pub path: Option<String>,
    pub dest: Option<String>,
}

impl NodeError {
    /// `new Error(message)`: no code.
    pub fn plain(message: impl Into<String>) -> Self {
        Self { code: String::new(), message: message.into(), syscall: None, path: None, dest: None }
    }

    /// `Object.assign(new Error(message), { code })`.
    pub fn with_code(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into(), syscall: None, path: None, dest: None }
    }

    /// The error Node throws when `syscall` on `path` failed with `err`:
    /// `ENOENT: no such file or directory, stat 'C:\x'`.
    pub fn from_io(err: &io::Error, syscall: &str, path: impl AsRef<Path>) -> Self {
        let mut code = code_of_call(err, syscall);
        // Windows refuses to open a folder for writing with "access denied"; libuv, which opens
        // folders too, is told the name exists and says what it is.
        if cfg!(windows) && syscall == "open" && err.raw_os_error() == Some(5) && path.as_ref().is_dir() {
            code = "EISDIR";
        }
        let path = path.as_ref().to_string_lossy().into_owned();
        Self {
            code: code.to_owned(),
            message: format!("{code}: {}, {syscall} '{path}'", description(code)),
            syscall: Some(syscall.to_owned()),
            path: Some(path),
            dest: None,
        }
    }

    /// The same for a call with two paths: `EPERM: operation not permitted, rename 'a' -> 'b'`.
    pub fn from_io_dest(err: &io::Error, syscall: &str, path: impl AsRef<Path>, dest: impl AsRef<Path>) -> Self {
        let code = code_of_call(err, syscall);
        let path = path.as_ref().to_string_lossy().into_owned();
        let dest = dest.as_ref().to_string_lossy().into_owned();
        Self {
            code: code.to_owned(),
            message: format!("{code}: {}, {syscall} '{path}' -> '{dest}'", description(code)),
            syscall: Some(syscall.to_owned()),
            path: Some(path),
            dest: Some(dest),
        }
    }

    /// The error of `fs.readFile(path)` whose file could not be opened. Node opens a folder
    /// without complaint and fails to read it: `EISDIR: illegal operation on a directory, read`,
    /// with no path. Anything else is `open`'s error.
    pub fn from_io_read_file(err: &io::Error, path: impl AsRef<Path>) -> Self {
        let is_dir = if cfg!(windows) {
            err.raw_os_error() == Some(5) && path.as_ref().is_dir()
        } else {
            err.kind() == io::ErrorKind::IsADirectory
        };
        if is_dir {
            return Self::is_a_directory("read");
        }
        Self::from_io(err, "open", path)
    }

    /// `EISDIR: illegal operation on a directory, read`: a call on an open file that is a folder.
    pub fn is_a_directory(syscall: &str) -> Self {
        Self {
            code: "EISDIR".to_owned(),
            message: format!("EISDIR: {}, {syscall}", description("EISDIR")),
            syscall: Some(syscall.to_owned()),
            path: None,
            dest: None,
        }
    }

    /// The same for a call on an open file (no path): `EIO: i/o error, read`.
    pub fn from_io_call(err: &io::Error, syscall: &str) -> Self {
        let code = code_of_call(err, syscall);
        Self {
            code: code.to_owned(),
            message: format!("{code}: {}, {syscall}", description(code)),
            syscall: Some(syscall.to_owned()),
            path: None,
            dest: None,
        }
    }
}

impl fmt::Display for NodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NodeError {}

impl From<NodeError> for ppo_ipc::IpcError {
    fn from(err: NodeError) -> Self {
        ppo_ipc::IpcError::new(err.message)
    }
}

/// libuv's text for a code (`uv_strerror`), the part of the message after "CODE: ".
pub fn description(code: &str) -> &'static str {
    match code {
        "E2BIG" => "argument list too long",
        "EACCES" => "permission denied",
        "EADDRINUSE" => "address already in use",
        "EADDRNOTAVAIL" => "address not available",
        "EAFNOSUPPORT" => "address family not supported",
        "EAGAIN" => "resource temporarily unavailable",
        "EALREADY" => "connection already in progress",
        "EBADF" => "bad file descriptor",
        "EBUSY" => "resource busy or locked",
        "ECANCELED" => "operation canceled",
        "ECHARSET" => "invalid Unicode character",
        "ECONNABORTED" => "software caused connection abort",
        "ECONNREFUSED" => "connection refused",
        "ECONNRESET" => "connection reset by peer",
        "EDESTADDRREQ" => "destination address required",
        "EEXIST" => "file already exists",
        "EFAULT" => "bad address in system call argument",
        "EFBIG" => "file too large",
        "EHOSTUNREACH" => "host is unreachable",
        "EINTR" => "interrupted system call",
        "EINVAL" => "invalid argument",
        "EIO" => "i/o error",
        "EISCONN" => "socket is already connected",
        "EISDIR" => "illegal operation on a directory",
        "ELOOP" => "too many symbolic links encountered",
        "EMFILE" => "too many open files",
        "EMSGSIZE" => "message too long",
        "ENAMETOOLONG" => "name too long",
        "ENETDOWN" => "network is down",
        "ENETUNREACH" => "network is unreachable",
        "ENFILE" => "file table overflow",
        "ENOBUFS" => "no buffer space available",
        "ENODEV" => "no such device",
        "ENOENT" => "no such file or directory",
        "ENOMEM" => "not enough memory",
        "ENOSPC" => "no space left on device",
        "ENOSYS" => "function not implemented",
        "ENOTCONN" => "socket is not connected",
        "ENOTDIR" => "not a directory",
        "ENOTEMPTY" => "directory not empty",
        "ENOTSOCK" => "socket operation on non-socket",
        "ENOTSUP" => "operation not supported on socket",
        "EOVERFLOW" => "value too large for defined data type",
        "EPERM" => "operation not permitted",
        "EPIPE" => "broken pipe",
        "EPROTO" => "protocol error",
        "EPROTONOSUPPORT" => "protocol not supported",
        "EPROTOTYPE" => "protocol wrong type for socket",
        "ERANGE" => "result too large",
        "EROFS" => "read-only file system",
        "ESHUTDOWN" => "cannot send after transport endpoint shutdown",
        "ESPIPE" => "invalid seek",
        "ESRCH" => "no such process",
        "ETIMEDOUT" => "connection timed out",
        "ETXTBSY" => "text file is busy",
        "EXDEV" => "cross-device link not permitted",
        "EOF" => "end of file",
        "ENXIO" => "no such device or address",
        "EMLINK" => "too many links",
        "EHOSTDOWN" => "host is down",
        "ENOTTY" => "inappropriate ioctl for device",
        "EILSEQ" => "illegal byte sequence",
        "ESOCKTNOSUPPORT" => "socket type not supported",
        _ => "unknown error",
    }
}

/// The `code` Node gives an error of the system.
pub fn code_of(err: &io::Error) -> &'static str {
    if let Some(raw) = err.raw_os_error() {
        return code_of_os_error(raw);
    }
    // An error made in Rust, without the system's number.
    match err.kind() {
        io::ErrorKind::NotFound => "ENOENT",
        io::ErrorKind::PermissionDenied => "EPERM",
        io::ErrorKind::AlreadyExists => "EEXIST",
        io::ErrorKind::InvalidInput => "EINVAL",
        io::ErrorKind::TimedOut => "ETIMEDOUT",
        io::ErrorKind::ConnectionRefused => "ECONNREFUSED",
        io::ErrorKind::ConnectionReset => "ECONNRESET",
        io::ErrorKind::ConnectionAborted => "ECONNABORTED",
        io::ErrorKind::NotConnected => "ENOTCONN",
        io::ErrorKind::AddrInUse => "EADDRINUSE",
        io::ErrorKind::AddrNotAvailable => "EADDRNOTAVAIL",
        io::ErrorKind::BrokenPipe => "EPIPE",
        io::ErrorKind::UnexpectedEof => "EOF",
        io::ErrorKind::OutOfMemory => "ENOMEM",
        io::ErrorKind::Unsupported => "ENOSYS",
        _ => "UNKNOWN",
    }
}

/// The code Node gives a failed fs call: [`code_of`], but for what libuv's fs.c (src/win/fs.c)
/// decides by the call itself. `syscall` is Node's name of the call ("scandir", "mkdir", ...).
pub fn code_of_call(err: &io::Error, syscall: &str) -> &'static str {
    if cfg!(windows) {
        match (syscall, err.raw_os_error()) {
            // fs__scandir, fs__opendir: what is listed is not a folder (ERROR_DIRECTORY).
            ("scandir" | "opendir", Some(267)) => return "ENOTDIR",
            // fs__mkdir: ERROR_INVALID_NAME and ERROR_DIRECTORY.
            ("mkdir", Some(123 | 267)) => return "EINVAL",
            // fs__readlink: ERROR_NOT_A_REPARSE_POINT.
            ("readlink", Some(4390)) => return "EINVAL",
            // fs__read, fs__write: ERROR_ACCESS_DENIED is taken as ERROR_INVALID_FLAGS (a handle
            // that was not opened for it).
            ("read" | "write", Some(5)) => return "EBADF",
            _ => {}
        }
    }
    code_of(err)
}

/// libuv's `uv_translate_sys_error` (src/win/error.c of libuv 1.46, Node 20.19.1's): a Win32 or
/// Winsock error as a code.
#[cfg(windows)]
pub fn code_of_os_error(raw: i32) -> &'static str {
    match raw {
        1 => "EISDIR",           // ERROR_INVALID_FUNCTION
        2 => "ENOENT",           // ERROR_FILE_NOT_FOUND
        3 => "ENOENT",           // ERROR_PATH_NOT_FOUND
        4 => "EMFILE",           // ERROR_TOO_MANY_OPEN_FILES
        5 => "EPERM",            // ERROR_ACCESS_DENIED
        6 => "EBADF",            // ERROR_INVALID_HANDLE
        8 => "ENOMEM",           // ERROR_NOT_ENOUGH_MEMORY
        13 => "EINVAL",          // ERROR_INVALID_DATA
        14 => "ENOMEM",          // ERROR_OUTOFMEMORY
        15 => "ENOENT",          // ERROR_INVALID_DRIVE
        17 => "EXDEV",           // ERROR_NOT_SAME_DEVICE
        19 => "EROFS",           // ERROR_WRITE_PROTECT
        23 => "EIO",             // ERROR_CRC
        31 => "EIO",             // ERROR_GEN_FAILURE
        32 => "EBUSY",           // ERROR_SHARING_VIOLATION
        33 => "EBUSY",           // ERROR_LOCK_VIOLATION
        39 => "ENOSPC",          // ERROR_HANDLE_DISK_FULL
        50 => "ENOTSUP",         // ERROR_NOT_SUPPORTED
        64 => "ECONNRESET",      // ERROR_NETNAME_DELETED
        80 => "EEXIST",          // ERROR_FILE_EXISTS
        82 => "ENOSPC",          // ERROR_CANNOT_MAKE
        87 => "EINVAL",          // ERROR_INVALID_PARAMETER
        109 => "EOF",            // ERROR_BROKEN_PIPE
        110 => "EIO",            // ERROR_OPEN_FAILED
        111 => "EFAULT",         // ERROR_BUFFER_OVERFLOW
        112 => "ENOSPC",         // ERROR_DISK_FULL
        121 => "ETIMEDOUT",      // ERROR_SEM_TIMEOUT
        122 => "EINVAL",         // ERROR_INSUFFICIENT_BUFFER
        123 => "ENOENT",         // ERROR_INVALID_NAME
        126 => "ENOENT",         // ERROR_MOD_NOT_FOUND
        145 => "ENOTEMPTY",      // ERROR_DIR_NOT_EMPTY
        156 => "EIO",            // ERROR_SIGNAL_REFUSED
        161 => "ENOENT",         // ERROR_BAD_PATHNAME
        183 => "EEXIST",         // ERROR_ALREADY_EXISTS
        203 => "ENOENT",         // ERROR_ENVVAR_NOT_FOUND
        205 => "EIO",            // ERROR_NO_SIGNAL_SENT
        206 => "ENAMETOOLONG",   // ERROR_FILENAME_EXCED_RANGE
        208 => "E2BIG",          // ERROR_META_EXPANSION_TOO_LONG
        230 => "EPIPE",          // ERROR_BAD_PIPE
        231 => "EBUSY",          // ERROR_PIPE_BUSY
        232 => "EPIPE",          // ERROR_NO_DATA
        233 => "EPIPE",          // ERROR_PIPE_NOT_CONNECTED
        267 => "ENOENT",         // ERROR_DIRECTORY
        277 => "ENOSPC",         // ERROR_EA_TABLE_FULL
        740 => "EACCES",         // ERROR_ELEVATION_REQUIRED
        995 => "ECANCELED",      // ERROR_OPERATION_ABORTED
        998 => "EACCES",         // ERROR_NOACCESS
        1004 => "EBADF",         // ERROR_INVALID_FLAGS
        1100 => "ENOSPC",        // ERROR_END_OF_MEDIA
        1101 => "EIO",           // ERROR_FILEMARK_DETECTED
        1102 => "EIO",           // ERROR_BEGINNING_OF_MEDIA
        1103 => "EIO",           // ERROR_SETMARK_DETECTED
        1104 => "EIO",           // ERROR_NO_DATA_DETECTED
        1106 => "EIO",           // ERROR_INVALID_BLOCK_LENGTH
        1111 => "EIO",           // ERROR_BUS_RESET
        1113 => "ECHARSET",      // ERROR_NO_UNICODE_TRANSLATION
        1117 => "EIO",           // ERROR_IO_DEVICE
        1129 => "EIO",           // ERROR_EOM_OVERFLOW
        1165 => "EIO",           // ERROR_DEVICE_REQUIRES_CLEANING
        1166 => "EIO",           // ERROR_DEVICE_DOOR_OPEN
        1225 => "ECONNREFUSED",  // ERROR_CONNECTION_REFUSED
        1227 => "EADDRINUSE",    // ERROR_ADDRESS_ALREADY_ASSOCIATED
        1231 => "ENETUNREACH",   // ERROR_NETWORK_UNREACHABLE
        1232 => "EHOSTUNREACH",  // ERROR_HOST_UNREACHABLE
        1236 => "ECONNABORTED",  // ERROR_CONNECTION_ABORTED
        1314 => "EPERM",         // ERROR_PRIVILEGE_NOT_HELD
        1393 => "EIO",           // ERROR_DISK_CORRUPT
        1464 => "EINVAL",        // ERROR_SYMLINK_NOT_SUPPORTED
        1920 => "EACCES",        // ERROR_CANT_ACCESS_FILE
        1921 => "ELOOP",         // ERROR_CANT_RESOLVE_FILENAME
        2250 => "ENOTCONN",      // ERROR_NOT_CONNECTED
        4392 => "ENOENT",        // ERROR_INVALID_REPARSE_DATA
        10004 => "ECANCELED",    // WSAEINTR
        10013 => "EACCES",       // WSAEACCES
        10014 => "EFAULT",       // WSAEFAULT
        10022 => "EINVAL",       // WSAEINVAL
        10024 => "EMFILE",       // WSAEMFILE
        10035 => "EAGAIN",       // WSAEWOULDBLOCK
        10037 => "EALREADY",     // WSAEALREADY
        10038 => "ENOTSOCK",     // WSAENOTSOCK
        10040 => "EMSGSIZE",     // WSAEMSGSIZE
        10043 => "EPROTONOSUPPORT", // WSAEPROTONOSUPPORT
        10044 => "ESOCKTNOSUPPORT", // WSAESOCKTNOSUPPORT
        10046 => "EINVAL",       // WSAEPFNOSUPPORT
        10047 => "EAFNOSUPPORT", // WSAEAFNOSUPPORT
        10048 => "EADDRINUSE",   // WSAEADDRINUSE
        10049 => "EADDRNOTAVAIL", // WSAEADDRNOTAVAIL
        10051 => "ENETUNREACH",  // WSAENETUNREACH
        10053 => "ECONNABORTED", // WSAECONNABORTED
        10054 => "ECONNRESET",   // WSAECONNRESET
        10055 => "ENOBUFS",      // WSAENOBUFS
        10056 => "EISCONN",      // WSAEISCONN
        10057 => "ENOTCONN",     // WSAENOTCONN
        10058 => "EPIPE",        // WSAESHUTDOWN
        10060 => "ETIMEDOUT",    // WSAETIMEDOUT
        10061 => "ECONNREFUSED", // WSAECONNREFUSED
        10065 => "EHOSTUNREACH", // WSAEHOSTUNREACH
        11001 => "ENOENT",       // WSAHOST_NOT_FOUND
        11004 => "ENOENT",       // WSANO_DATA
        _ => "UNKNOWN",
    }
}

/// An errno by its name.
#[cfg(unix)]
pub fn code_of_os_error(raw: i32) -> &'static str {
    match raw {
        libc::E2BIG => "E2BIG",
        libc::EACCES => "EACCES",
        libc::EADDRINUSE => "EADDRINUSE",
        libc::EADDRNOTAVAIL => "EADDRNOTAVAIL",
        libc::EAFNOSUPPORT => "EAFNOSUPPORT",
        libc::EAGAIN => "EAGAIN",
        libc::EALREADY => "EALREADY",
        libc::EBADF => "EBADF",
        libc::EBUSY => "EBUSY",
        libc::ECANCELED => "ECANCELED",
        libc::ECONNABORTED => "ECONNABORTED",
        libc::ECONNREFUSED => "ECONNREFUSED",
        libc::ECONNRESET => "ECONNRESET",
        libc::EDESTADDRREQ => "EDESTADDRREQ",
        libc::EEXIST => "EEXIST",
        libc::EFAULT => "EFAULT",
        libc::EFBIG => "EFBIG",
        libc::EHOSTUNREACH => "EHOSTUNREACH",
        libc::EINTR => "EINTR",
        libc::EINVAL => "EINVAL",
        libc::EIO => "EIO",
        libc::EISCONN => "EISCONN",
        libc::EISDIR => "EISDIR",
        libc::ELOOP => "ELOOP",
        libc::EMFILE => "EMFILE",
        libc::EMSGSIZE => "EMSGSIZE",
        libc::ENAMETOOLONG => "ENAMETOOLONG",
        libc::ENETDOWN => "ENETDOWN",
        libc::ENETUNREACH => "ENETUNREACH",
        libc::ENFILE => "ENFILE",
        libc::ENOBUFS => "ENOBUFS",
        libc::ENODEV => "ENODEV",
        libc::ENOENT => "ENOENT",
        libc::ENOMEM => "ENOMEM",
        libc::ENOSPC => "ENOSPC",
        libc::ENOSYS => "ENOSYS",
        libc::ENOTCONN => "ENOTCONN",
        libc::ENOTDIR => "ENOTDIR",
        libc::ENOTEMPTY => "ENOTEMPTY",
        libc::ENOTSOCK => "ENOTSOCK",
        libc::ENOTSUP => "ENOTSUP",
        libc::EOVERFLOW => "EOVERFLOW",
        libc::EPERM => "EPERM",
        libc::EPIPE => "EPIPE",
        libc::EPROTO => "EPROTO",
        libc::EPROTONOSUPPORT => "EPROTONOSUPPORT",
        libc::EPROTOTYPE => "EPROTOTYPE",
        libc::ERANGE => "ERANGE",
        libc::EROFS => "EROFS",
        libc::ESHUTDOWN => "ESHUTDOWN",
        libc::ESPIPE => "ESPIPE",
        libc::ESRCH => "ESRCH",
        libc::ETIMEDOUT => "ETIMEDOUT",
        libc::ETXTBSY => "ETXTBSY",
        libc::EXDEV => "EXDEV",
        libc::ENXIO => "ENXIO",
        libc::EMLINK => "EMLINK",
        libc::EHOSTDOWN => "EHOSTDOWN",
        libc::ENOTTY => "ENOTTY",
        libc::EILSEQ => "EILSEQ",
        _ => "UNKNOWN",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The texts are those the launcher's Node gave for the same failures on Windows 11
    /// (fs.promises.stat/open/rename/rmdir of the same kinds of path).
    #[test]
    fn messages_are_nodes() {
        let root = crate::test_support::temp_dir("node-error");
        let missing = root.join("nope.bin");
        let err = std::fs::metadata(&missing).unwrap_err();
        let node = NodeError::from_io(&err, "stat", &missing);
        assert_eq!(node.code, "ENOENT");
        assert_eq!(node.message, format!("ENOENT: no such file or directory, stat '{}'", missing.display()));
        assert_eq!(node.syscall.as_deref(), Some("stat"));

        let err = std::fs::rename(root.join("x"), root.join("y")).unwrap_err();
        let node = NodeError::from_io_dest(&err, "rename", root.join("x"), root.join("y"));
        assert_eq!(
            node.message,
            format!(
                "ENOENT: no such file or directory, rename '{}' -> '{}'",
                root.join("x").display(),
                root.join("y").display()
            )
        );

        std::fs::create_dir_all(root.join("d").join("sub")).unwrap();
        let err = std::fs::remove_dir(root.join("d")).unwrap_err();
        let node = NodeError::from_io(&err, "rmdir", root.join("d"));
        assert_eq!(node.message, format!("ENOTEMPTY: directory not empty, rmdir '{}'", root.join("d").display()));

        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(ppo_ipc::IpcError::from(NodeError::plain("x")).js_string(), "Error: x");
        assert_eq!(NodeError::with_code("EIO", "EIO: i/o error, read").to_string(), "EIO: i/o error, read");
    }

    /// libuv 1.46's `uv_translate_sys_error` (src/win/error.c of Node 20.19.1), every line of it.
    #[cfg(windows)]
    #[test]
    fn the_table_is_libuvs() {
        let libuv: [(&str, &[i32]); 42] = [
            ("EACCES", &[998, 10013, 740, 1920]),
            ("EADDRINUSE", &[1227, 10048]),
            ("EADDRNOTAVAIL", &[10049]),
            ("EAFNOSUPPORT", &[10047]),
            ("EAGAIN", &[10035]),
            ("EALREADY", &[10037]),
            ("EBADF", &[1004, 6]),
            ("EBUSY", &[33, 231, 32]),
            ("ECANCELED", &[995, 10004]),
            ("ECHARSET", &[1113]),
            ("ECONNABORTED", &[1236, 10053]),
            ("ECONNREFUSED", &[1225, 10061]),
            ("ECONNRESET", &[64, 10054]),
            ("EEXIST", &[183, 80]),
            ("EFAULT", &[111, 10014]),
            ("EHOSTUNREACH", &[1232, 10065]),
            ("EINVAL", &[122, 13, 87, 1464, 10022, 10046]),
            ("EIO", &[1102, 1111, 23, 1166, 1165, 1393, 1129, 1101, 31, 1106, 1117, 1104, 205, 110, 1103, 156]),
            ("EISCONN", &[10056]),
            ("ELOOP", &[1921]),
            ("EMFILE", &[4, 10024]),
            ("EMSGSIZE", &[10040]),
            ("ENAMETOOLONG", &[206]),
            ("ENETUNREACH", &[1231, 10051]),
            ("ENOBUFS", &[10055]),
            ("ENOENT", &[161, 267, 203, 2, 123, 15, 4392, 126, 3, 11001, 11004]),
            ("ENOMEM", &[8, 14]),
            ("ENOSPC", &[82, 112, 277, 1100, 39]),
            ("ENOTCONN", &[2250, 10057]),
            ("ENOTEMPTY", &[145]),
            ("ENOTSOCK", &[10038]),
            ("ENOTSUP", &[50]),
            ("EOF", &[109]),
            ("EPERM", &[5, 1314]),
            ("EPIPE", &[230, 232, 233, 10058]),
            ("EPROTONOSUPPORT", &[10043]),
            ("EROFS", &[19]),
            ("ETIMEDOUT", &[121, 10060]),
            ("EXDEV", &[17]),
            ("EISDIR", &[1]),
            ("E2BIG", &[208]),
            ("ESOCKTNOSUPPORT", &[10044]),
        ];
        let mut known = std::collections::HashSet::new();
        for (code, errors) in libuv {
            for raw in errors {
                assert_eq!(code_of_os_error(*raw), code, "{raw}");
                assert!(known.insert(*raw), "{raw} twice");
            }
        }
        assert_eq!(known.len(), 99);
        // Everything else is UNKNOWN (a share that does not exist: 53 and 67; 535; 1005; 1127).
        for raw in 1..20_000 {
            if !known.contains(&raw) {
                assert_eq!(code_of_os_error(raw), "UNKNOWN", "{raw}");
            }
        }
    }

    /// tests/golden/node_error.json, made by node_error.golden.ts: the launcher's Node failing the
    /// same calls on the same files. The code is libuv's table and what its fs.c decides by the call
    /// (a file listed as a folder is ENOTDIR though the table has ENOENT for Windows' error 267).
    #[cfg(windows)]
    #[test]
    fn golden_node_error() {
        use std::fs::{self, File, OpenOptions};
        use std::io::{Read, Write};

        let golden: serde_json::Value = serde_json::from_str(include_str!("../tests/golden/node_error.json")).unwrap();
        let root = crate::test_support::temp_dir("node-error-golden");
        let file = root.join("file.txt");
        fs::write(&file, "x").unwrap();
        let dir = root.join("dir");
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub").join("f"), "x").unwrap();
        let read_only = root.join("ro.txt");
        fs::write(&read_only, "x").unwrap();
        let mut permissions = fs::metadata(&read_only).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&read_only, permissions.clone()).unwrap();
        let missing = root.join("nope");

        let path_error = |result: io::Result<()>, syscall: &str, path: &Path| NodeError::from_io(&result.unwrap_err(), syscall, path);
        let open_w = |path: &Path| OpenOptions::new().write(true).create(true).truncate(true).open(path).map(|_| ());
        let mut count = 0;
        for case in golden["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let mine = match name {
                "readdir_file" => path_error(fs::read_dir(&file).map(|_| ()), "scandir", &file),
                "readdir_missing" => path_error(fs::read_dir(&missing).map(|_| ()), "scandir", &missing),
                "readdir_bad_name" => path_error(fs::read_dir(root.join("a?b")).map(|_| ()), "scandir", &root.join("a?b")),
                "rmdir_file" => path_error(fs::remove_dir(&file), "rmdir", &file),
                "rmdir_not_empty" => path_error(fs::remove_dir(&dir), "rmdir", &dir),
                "rmdir_missing" => path_error(fs::remove_dir(&missing), "rmdir", &missing),
                "mkdir_under_file" => path_error(fs::create_dir(file.join("sub")), "mkdir", &file.join("sub")),
                "mkdir_bad_name" => path_error(fs::create_dir(root.join("a<b")), "mkdir", &root.join("a<b")),
                "mkdir_existing" => path_error(fs::create_dir(&dir), "mkdir", &dir),
                "mkdir_onto_file" => path_error(fs::create_dir(&file), "mkdir", &file),
                "mkdir_missing_parent" => path_error(fs::create_dir(root.join("no").join("sub")), "mkdir", &root.join("no").join("sub")),
                "stat_under_file" => path_error(fs::metadata(file.join("child")).map(|_| ()), "stat", &file.join("child")),
                "stat_missing" => path_error(fs::metadata(&missing).map(|_| ()), "stat", &missing),
                "stat_missing_parent" => path_error(fs::metadata(missing.join("x")).map(|_| ()), "stat", &missing.join("x")),
                "stat_bad_name" => path_error(fs::metadata(root.join("a?b")).map(|_| ()), "stat", &root.join("a?b")),
                "stat_long_name" => {
                    let long = root.join("n".repeat(300));
                    path_error(fs::metadata(&long).map(|_| ()), "stat", &long)
                }
                "open_missing" => path_error(File::open(&missing).map(|_| ()), "open", &missing),
                "open_under_file" => path_error(File::open(file.join("child")).map(|_| ()), "open", &file.join("child")),
                "open_bad_name" => path_error(File::open(root.join("a?b")).map(|_| ()), "open", &root.join("a?b")),
                "open_bad_name_w" => path_error(open_w(&root.join("a?b")), "open", &root.join("a?b")),
                "open_missing_parent_w" => path_error(open_w(&missing.join("x")), "open", &missing.join("x")),
                "open_dir_w" | "write_file_dir" => path_error(open_w(&dir), "open", &dir),
                "open_wx_existing" => {
                    path_error(OpenOptions::new().write(true).create_new(true).open(&file).map(|_| ()), "open", &file)
                }
                "open_read_only_w" => path_error(open_w(&read_only), "open", &read_only),
                "open_read_only_rplus" => {
                    path_error(OpenOptions::new().read(true).write(true).open(&read_only).map(|_| ()), "open", &read_only)
                }
                "read_file_dir" => NodeError::from_io_read_file(&fs::read(&dir).unwrap_err(), &dir),
                "unlink_dir" => path_error(fs::remove_file(&dir), "unlink", &dir),
                "unlink_missing" => path_error(fs::remove_file(&missing), "unlink", &missing),
                "readlink_file" => path_error(fs::read_link(&file).map(|_| ()), "readlink", &file),
                "readlink_missing" => path_error(fs::read_link(&missing).map(|_| ()), "readlink", &missing),
                "rename_missing" => {
                    NodeError::from_io_dest(&fs::rename(&missing, root.join("x")).unwrap_err(), "rename", &missing, root.join("x"))
                }
                "rename_onto_dir" => NodeError::from_io_dest(&fs::rename(&file, &dir).unwrap_err(), "rename", &file, &dir),
                "write_to_read_handle" => NodeError::from_io_call(&File::open(&file).unwrap().write(b"x").unwrap_err(), "write"),
                "read_from_write_handle" => {
                    let mut opened = File::create(root.join("w.txt")).unwrap();
                    NodeError::from_io_call(&opened.read(&mut [0u8; 1]).unwrap_err(), "read")
                }
                other => panic!("a case the test does not know: {other}"),
            };
            let message = mine.message.replace(root.to_str().unwrap(), "<root>");
            assert_eq!(mine.code, case["code"].as_str().unwrap(), "{name}: {message}");
            assert_eq!(message, case["message"].as_str().unwrap(), "{name}");
            assert_eq!(mine.syscall.as_deref(), case["syscall"].as_str(), "{name}");
            count += 1;
        }
        assert_eq!(count, 35);
        permissions.set_readonly(false);
        fs::set_permissions(&read_only, permissions).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_file_held_by_another_program_is_ebusy_and_access_denied_is_eperm() {
        assert_eq!(code_of(&io::Error::from_raw_os_error(32)), "EBUSY");
        assert_eq!(code_of(&io::Error::from_raw_os_error(5)), "EPERM");
        assert_eq!(code_of(&io::Error::from_raw_os_error(145)), "ENOTEMPTY");
        assert_eq!(code_of(&io::Error::from_raw_os_error(112)), "ENOSPC");
        assert_eq!(code_of(&io::Error::from_raw_os_error(999_999)), "UNKNOWN");
        assert_eq!(description("EBUSY"), "resource busy or locked");
        assert_eq!(description("UNKNOWN"), "unknown error");
    }
}
