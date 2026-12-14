//! The errors the games module throws and passes on: games.ts `GamesError` and `GamesCancelled`,
//! pack.ts `PackError`, and what it gets from below (fetch's `TypeError`, Node's file system
//! errors, remote_zip's). Not a file of the TypeScript.
//!
//! What the original does with an error: shows `err.message` (the page's error line), logs
//! `${err}` (`String(err)`: `<name>: <message>`), and tells a cancel and a `GamesError` apart by
//! class. `name` is "Error" for every class here but fetch's ("TypeError"), an abort's
//! ("AbortError") and a timeout's ("TimeoutError").

use ppo_dolphin_install::{ErrorKind as InstallKind, InstallError};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// `new Error(message)` or one of Node's (file system errors).
    Error,
    /// `GamesError`.
    Games,
    /// `GamesCancelled` (a `GamesError` too).
    Cancelled,
    /// `PackError`.
    Pack,
    /// An error of another module (remote_zip's), with its `name`.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamesError {
    pub kind: Kind,
    /// `err.name`.
    pub name: String,
    pub message: String,
}

pub type GamesResult<T> = Result<T, GamesError>;

impl GamesError {
    /// `new Error(message)`.
    pub fn error(message: impl Into<String>) -> Self {
        Self { kind: Kind::Error, name: "Error".into(), message: message.into() }
    }

    /// `new GamesError(message)`.
    pub fn games(message: impl Into<String>) -> Self {
        Self { kind: Kind::Games, name: "Error".into(), message: message.into() }
    }

    /// `new GamesCancelled()`.
    pub fn cancelled() -> Self {
        Self { kind: Kind::Cancelled, name: "Error".into(), message: "Cancelled.".into() }
    }

    /// `new PackError(message)`.
    pub fn pack(message: impl Into<String>) -> Self {
        Self { kind: Kind::Pack, name: "Error".into(), message: message.into() }
    }

    /// An error of another class, by its name (`TypeError`, `TimeoutError`).
    pub fn named(name: impl Into<String>, message: impl Into<String>) -> Self {
        Self { kind: Kind::Other, name: name.into(), message: message.into() }
    }

    /// `err instanceof GamesError`.
    pub fn is_games_error(&self) -> bool {
        matches!(self.kind, Kind::Games | Kind::Cancelled)
    }

    /// `err instanceof GamesCancelled`.
    pub fn is_cancelled(&self) -> bool {
        self.kind == Kind::Cancelled
    }

    /// `String(err)`.
    pub fn js_string(&self) -> String {
        if self.message.is_empty() {
            self.name.clone()
        } else {
            format!("{}: {}", self.name, self.message)
        }
    }
}

impl fmt::Display for GamesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.js_string())
    }
}

impl std::error::Error for GamesError {}

impl From<InstallError> for GamesError {
    fn from(err: InstallError) -> Self {
        let kind = if err.kind == InstallKind::Error { Kind::Error } else { Kind::Other };
        GamesError { kind, name: err.name().to_owned(), message: err.message }
    }
}

impl From<ppo_common::node_error::NodeError> for GamesError {
    fn from(err: ppo_common::node_error::NodeError) -> Self {
        GamesError::error(err.message)
    }
}

impl From<ppo_brawl_assets::Error> for GamesError {
    fn from(err: ppo_brawl_assets::Error) -> Self {
        InstallError::from(err).into()
    }
}

impl From<GamesError> for ppo_ipc::IpcError {
    fn from(err: GamesError) -> Self {
        ppo_ipc::IpcError::named(err.name, err.message)
    }
}

/// An `io::Error` as Node throws it for `syscall` on `path`.
pub fn io(err: &std::io::Error, syscall: &str, path: &str) -> GamesError {
    ppo_common::node_error::NodeError::from_io(err, syscall, path).into()
}

/// The same for a call on an open file (`read`, `write`, `fsync`).
pub fn io_call(err: &std::io::Error, syscall: &str) -> GamesError {
    ppo_common::node_error::NodeError::from_io_call(err, syscall).into()
}
