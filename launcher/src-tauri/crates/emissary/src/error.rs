//! The errors this folder's TypeScript throws and passes on: `EmissaryError` and `EmissaryCancelled`
//! (emissary.ts), disk_space.ts' `DiskSpaceError`, Node's file system errors (with `code` and
//! `path`), fetch's errors (with their `cause`, which `fetchErrorMessage` reads) and plain `Error`s.
//! One type, as the original's functions rethrow each other's errors unchanged and callers tell them
//! apart by class (`instanceof EmissaryCancelled`) or by `err.code`.

use ppo_common::fetch_error::{fetch_error_message, ErrorClass, JsError, NoAnswer};
use ppo_common::node_error::NodeError;
use ppo_dolphin_install::InstallError;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `new Error(message)`, an error of Node's (`code` set), or another class without its own name.
    Error,
    /// `EmissaryError`.
    Emissary,
    /// `EmissaryCancelled` (an `EmissaryError` too).
    Cancelled,
    /// disk_space.ts `DiskSpaceError`.
    DiskSpace,
    /// A `TypeError` (fetch's "fetch failed", "terminated").
    Type,
    /// A `SyntaxError` (`JSON.parse`, `res.json()`).
    Syntax,
}

/// A thrown error.
#[derive(Debug, Clone, PartialEq)]
pub struct EmissaryError {
    pub kind: Kind,
    /// The error as fetch_error reads it (`message`, `code`, `cause`).
    pub js: JsError,
    /// `err.path` of a file system error.
    pub path: Option<String>,
}

pub type EmissaryResult<T> = Result<T, EmissaryError>;

impl EmissaryError {
    /// `new EmissaryError(message)`.
    pub fn emissary(message: impl Into<String>) -> Self {
        EmissaryError { kind: Kind::Emissary, js: JsError::error(message), path: None }
    }

    /// `new EmissaryCancelled()`.
    pub fn cancelled() -> Self {
        EmissaryError { kind: Kind::Cancelled, js: JsError::error("Cancelled"), path: None }
    }

    /// `new Error(message)`.
    pub fn plain(message: impl Into<String>) -> Self {
        EmissaryError { kind: Kind::Error, js: JsError::error(message), path: None }
    }

    /// `new SyntaxError(message)`.
    pub fn syntax(message: impl Into<String>) -> Self {
        EmissaryError { kind: Kind::Syntax, js: JsError::error(message), path: None }
    }

    /// `err.message`.
    pub fn message(&self) -> &str {
        self.js.message()
    }

    /// `err.code`, "" without one.
    pub fn code(&self) -> &str {
        self.js.code.as_deref().unwrap_or("")
    }

    /// `err instanceof EmissaryCancelled`.
    pub fn is_cancelled(&self) -> bool {
        self.kind == Kind::Cancelled
    }

    /// `err instanceof EmissaryError` (EmissaryCancelled is one).
    pub fn is_emissary(&self) -> bool {
        matches!(self.kind, Kind::Emissary | Kind::Cancelled)
    }

    /// `fetchErrorMessage(err)`.
    pub fn fetch_message(&self) -> String {
        fetch_error_message(&self.js)
    }

    /// `err.name`, as Electron's IPC writes it in front of the message.
    pub fn name(&self) -> &'static str {
        match self.kind {
            Kind::DiskSpace => "DiskSpaceError",
            Kind::Type => "TypeError",
            Kind::Syntax => "SyntaxError",
            // EmissaryError and EmissaryCancelled do not set `name`.
            _ => "Error",
        }
    }

    /// `String(err)`: `<name>: <message>` (or the name alone for an empty message).
    pub fn to_js_string(&self) -> String {
        if self.message().is_empty() {
            self.name().to_owned()
        } else {
            format!("{}: {}", self.name(), self.message())
        }
    }

    /// An `io::Error` as the error Node throws for `syscall` on `path`.
    pub fn io(err: &std::io::Error, syscall: &str, path: impl AsRef<std::path::Path>) -> Self {
        NodeError::from_io(err, syscall, path).into()
    }

    /// The same for a call with two paths (`rename`, `link`, `copyfile`, `symlink`).
    pub fn io_dest(err: &std::io::Error, syscall: &str, path: impl AsRef<std::path::Path>, dest: impl AsRef<std::path::Path>) -> Self {
        NodeError::from_io_dest(err, syscall, path, dest).into()
    }

    /// As ppo-dolphin-install's error (for `asDiskSpaceError`).
    pub fn to_install(&self) -> InstallError {
        let mut out = InstallError::new(self.message());
        if self.kind == Kind::DiskSpace {
            out.kind = ppo_dolphin_install::ErrorKind::DiskSpace;
        }
        out.code = self.js.code.clone();
        out.path = self.path.clone();
        out
    }
}

impl fmt::Display for EmissaryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for EmissaryError {}

impl NoAnswer for EmissaryError {
    fn is_no_answer(&self) -> bool {
        self.js.is_no_answer()
    }
}

impl From<NodeError> for EmissaryError {
    fn from(err: NodeError) -> Self {
        let path = err.path.clone();
        EmissaryError { kind: Kind::Error, js: err.into(), path }
    }
}

impl From<JsError> for EmissaryError {
    fn from(js: JsError) -> Self {
        let kind = if js.class == ErrorClass::TypeError { Kind::Type } else { Kind::Error };
        EmissaryError { kind, js, path: None }
    }
}

impl From<InstallError> for EmissaryError {
    fn from(err: InstallError) -> Self {
        let kind = match err.kind {
            ppo_dolphin_install::ErrorKind::DiskSpace => Kind::DiskSpace,
            ppo_dolphin_install::ErrorKind::Type => Kind::Type,
            _ => Kind::Error,
        };
        let mut js = JsError::error(err.message);
        js.code = err.code;
        EmissaryError { kind, js, path: err.path }
    }
}

impl From<ppo_brawl_assets::Error> for EmissaryError {
    fn from(err: ppo_brawl_assets::Error) -> Self {
        InstallError::from(err).into()
    }
}

impl From<EmissaryError> for ppo_ipc::IpcError {
    fn from(err: EmissaryError) -> Self {
        ppo_ipc::IpcError::named(err.name(), err.message().to_owned())
    }
}
