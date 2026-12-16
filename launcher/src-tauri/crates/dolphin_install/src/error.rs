//! The errors of this crate: `Error` and its kinds, with Node's `code` and `path` where a file
//! system call failed. One type for the crate, since its functions pass each other's errors on
//! unchanged and callers tell them apart by kind (a disk space error) or by `code`.

use ppo_common::fetch_error::JsError;
use ppo_common::node_error::NodeError;
use std::fmt;

/// Which class the thrown error was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    /// `new Error(message)`, or an error of Node's (then `code` is set).
    Error,
    /// Not enough room on a disk (`name` is "DiskSpaceError").
    DiskSpace,
    /// The game files could not be moved (`GameFilesMoveError`).
    GameFilesMove,
    /// The main folder could not be set (`MainFolderError`).
    MainFolder,
    /// An SD card could not be made or read (`SdCardError`).
    SdCard,
    /// An SD card is in use (`SdCardInUseError`; an SD card error too: see
    /// [`InstallError::is_sd_card_error`]).
    SdCardInUse,
    /// An older Project+ release could not be had (`PPlusVersionError`), with its `code`.
    PPlusVersion(crate::error::PPlusVersionErrorCode),
    /// fat32_writer's `FatError`.
    Fat,
    /// Node's `RangeError` of a Buffer read past the end.
    Range,
    /// A `TypeError` (fetch's "fetch failed").
    Type,
    /// An `AbortError` (`signal.throwIfAborted()`'s DOMException).
    Abort,
    /// One of Node's SystemErrors with an `ERR_...` code of its own (fs.cp's refusals): its class
    /// is `NodeError`, its `name` "SystemError".
    System,
    /// An error of another module's kind that sets `name` (`LauncherUpdateRequiredError`, from the
    /// manager's launch gate): its name.
    Named(&'static str),
}

/// The codes of a [`ErrorKind::PPlusVersion`] error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PPlusVersionErrorCode {
    /// the index or a file could not be fetched
    Offline,
    /// not in the hosted index
    UnknownRelease,
    /// this launcher's plugin does not run on it
    Unplayable,
    /// the player's card is not on the launcher's release
    CardUnknown,
    /// a fetched file did not match its sha256
    Damaged,
    /// the card is open in another Dolphin
    Busy,
}

impl PPlusVersionErrorCode {
    /// The code's text, as the page gets it.
    pub fn as_str(self) -> &'static str {
        match self {
            PPlusVersionErrorCode::Offline => "offline",
            PPlusVersionErrorCode::UnknownRelease => "unknown-release",
            PPlusVersionErrorCode::Unplayable => "unplayable",
            PPlusVersionErrorCode::CardUnknown => "card-unknown",
            PPlusVersionErrorCode::Damaged => "damaged",
            PPlusVersionErrorCode::Busy => "busy",
        }
    }
}

/// A thrown error: `err.message`, its class, and Node's `err.code` / `err.path` when it has them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallError {
    pub kind: ErrorKind,
    pub message: String,
    /// `err.code` ("ENOENT", "EBUSY", ...), or `None`.
    pub code: Option<String>,
    /// `err.path` of a file system error, or `None`.
    pub path: Option<String>,
}

pub type InstallResult<T> = Result<T, InstallError>;

impl InstallError {
    /// `new Error(message)`.
    pub fn new(message: impl Into<String>) -> Self {
        Self::of(ErrorKind::Error, message)
    }

    pub fn of(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into(), code: None, path: None }
    }

    /// An error whose class sets `name` to `name` (`LauncherUpdateRequiredError`): rejections read
    /// `<name>: <message>`.
    pub fn named(name: &'static str, message: impl Into<String>) -> Self {
        Self::of(ErrorKind::Named(name), message)
    }

    /// Node's TypeError (ERR_INVALID_ARG_TYPE) of a path function given `value` for its argument
    /// `arg` (`path.join`'s "path", `path.resolve`'s "paths[0]", ...): `None` is `undefined`.
    pub fn invalid_path_arg(arg: &str, value: Option<&serde_json::Value>) -> Self {
        use serde_json::Value;
        let received = match value {
            None => "undefined".to_owned(),
            Some(Value::Null) => "null".to_owned(),
            Some(Value::Bool(b)) => format!("type boolean ({b})"),
            Some(Value::Number(n)) => format!("type number ({})", ppo_common::js::number_to_string(n.as_f64().unwrap_or(f64::NAN))),
            Some(Value::String(s)) => format!("type string ('{s}')"),
            Some(Value::Array(_)) => "an instance of Array".to_owned(),
            Some(Value::Object(_)) => "an instance of Object".to_owned(),
        };
        Self::of(ErrorKind::Type, format!("The \"{arg}\" argument must be of type string. Received {received}")).with_code("ERR_INVALID_ARG_TYPE")
    }

    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    pub fn with_path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// `err.code`, "" without one.
    pub fn code(&self) -> &str {
        self.code.as_deref().unwrap_or("")
    }

    /// `err instanceof DiskSpaceError`.
    pub fn is_disk_space_error(&self) -> bool {
        self.kind == ErrorKind::DiskSpace
    }

    /// `err instanceof SdCardError` (`SdCardInUseError` extends it).
    pub fn is_sd_card_error(&self) -> bool {
        matches!(self.kind, ErrorKind::SdCard | ErrorKind::SdCardInUse)
    }

    /// `err instanceof SdCardInUseError`.
    pub fn is_sd_card_in_use_error(&self) -> bool {
        self.kind == ErrorKind::SdCardInUse
    }

    /// `err instanceof PPlusVersionError`: its code.
    pub fn pplus_version_code(&self) -> Option<PPlusVersionErrorCode> {
        match self.kind {
            ErrorKind::PPlusVersion(code) => Some(code),
            _ => None,
        }
    }

    /// `err.name`, as an endpoint's rejection writes it in front of the message.
    pub fn name(&self) -> &'static str {
        match self.kind {
            ErrorKind::DiskSpace => "DiskSpaceError",
            ErrorKind::Range => "RangeError",
            ErrorKind::Type => "TypeError",
            ErrorKind::Abort => "AbortError",
            ErrorKind::System => "SystemError",
            ErrorKind::Named(name) => name,
            // The other subclasses do not set `name`.
            _ => "Error",
        }
    }

    /// An `io::Error` as the error Node throws for `syscall` on `path`.
    pub fn io(err: &std::io::Error, syscall: &str, path: impl AsRef<std::path::Path>) -> Self {
        NodeError::from_io(err, syscall, path).into()
    }

    /// The same for a call with two paths (`rename`, `copyfile`, `symlink`).
    pub fn io_dest(
        err: &std::io::Error,
        syscall: &str,
        path: impl AsRef<std::path::Path>,
        dest: impl AsRef<std::path::Path>,
    ) -> Self {
        NodeError::from_io_dest(err, syscall, path, dest).into()
    }

    /// The same for a call on an open file (`read`, `write`, `fsync`).
    pub fn io_call(err: &std::io::Error, syscall: &str) -> Self {
        NodeError::from_io_call(err, syscall).into()
    }
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for InstallError {}

impl From<NodeError> for InstallError {
    fn from(err: NodeError) -> Self {
        Self {
            kind: ErrorKind::Error,
            message: err.message,
            code: if err.code.is_empty() { None } else { Some(err.code) },
            path: err.path,
        }
    }
}

impl From<ppo_brawl_assets::Error> for InstallError {
    fn from(err: ppo_brawl_assets::Error) -> Self {
        use ppo_brawl_assets::ErrorKind as K;
        let (kind, code) = match err.kind {
            K::Error => (ErrorKind::Error, None),
            K::Range => (ErrorKind::Range, None),
            K::Fat => (ErrorKind::Fat, None),
            K::Io { code } => (ErrorKind::Error, if code.is_empty() { None } else { Some(code) }),
        };
        Self { kind, message: err.message, code, path: None }
    }
}

impl From<JsError> for InstallError {
    fn from(err: JsError) -> Self {
        use ppo_common::fetch_error::ErrorClass;
        let kind = match err.class {
            ErrorClass::TypeError => ErrorKind::Type,
            _ => ErrorKind::Error,
        };
        Self { kind, message: err.message().to_owned(), code: err.code.clone(), path: None }
    }
}

impl From<ppo_common::preconditions::PreconditionError> for InstallError {
    fn from(err: ppo_common::preconditions::PreconditionError) -> Self {
        Self::new(err.message)
    }
}

impl From<InstallError> for ppo_ipc::IpcError {
    fn from(err: InstallError) -> Self {
        ppo_ipc::IpcError::named(err.name(), err.message)
    }
}

impl From<InstallError> for ppo_dolphin_base::DolphinError {
    fn from(err: InstallError) -> Self {
        let mut out = ppo_dolphin_base::DolphinError::new(err.message);
        // DolphinError keeps a code of libuv's table only.
        out.code = err.code.as_deref().map(static_code).filter(|code| !code.is_empty());
        out
    }
}

/// A code as the `&'static str` of libuv's table ("" for one it does not have).
fn static_code(code: &str) -> &'static str {
    const CODES: [&str; 24] = [
        "ENOENT", "EEXIST", "EPERM", "EACCES", "EBUSY", "ENOTDIR", "EISDIR", "ENOTEMPTY", "ENOSPC", "EXDEV", "EINVAL",
        "EIO", "EMFILE", "ENAMETOOLONG", "EROFS", "ENOSYS", "UNKNOWN", "ELOOP", "EAGAIN", "EPIPE", "ETIMEDOUT",
        "ECONNRESET", "ECONNREFUSED", "ENOTSUP",
    ];
    CODES.iter().copied().find(|known| *known == code).unwrap_or("")
}
