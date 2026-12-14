//! What project_punch.ts throws: `ProjectPunchError`, `ProjectPunchCancelled`, and what comes from
//! below (Node's file errors, the FAT code, the install crate's), with `String(err)`. Not a file of
//! the TypeScript.

use ppo_common::node_error::NodeError;
use ppo_dolphin_install::InstallError;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Any other error (`name` says which).
    Error,
    /// `ProjectPunchError` (its name is "Error").
    Punch,
    /// `ProjectPunchCancelled` ("Cancelled").
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct PpError {
    pub kind: Kind,
    pub name: String,
    pub message: String,
    /// The install crate's error it was, for `asDiskSpaceError`.
    pub install: Option<InstallError>,
}

pub type PpResult<T> = Result<T, PpError>;

impl PpError {
    pub fn punch(message: impl Into<String>) -> Self {
        PpError { kind: Kind::Punch, name: "Error".into(), message: message.into(), install: None }
    }
    pub fn cancelled() -> Self {
        PpError { kind: Kind::Cancelled, name: "Error".into(), message: "Cancelled".into(), install: None }
    }
    pub fn error(message: impl Into<String>) -> Self {
        PpError { kind: Kind::Error, name: "Error".into(), message: message.into(), install: None }
    }
    /// `err instanceof ProjectPunchError` (a cancel is one).
    pub fn is_punch(&self) -> bool {
        matches!(self.kind, Kind::Punch | Kind::Cancelled)
    }
    /// `err instanceof ProjectPunchCancelled`
    pub fn is_cancelled(&self) -> bool {
        self.kind == Kind::Cancelled
    }
    /// `String(err)`
    pub fn js_string(&self) -> String {
        if self.message.is_empty() {
            self.name.clone()
        } else {
            format!("{}: {}", self.name, self.message)
        }
    }
}

impl fmt::Display for PpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.js_string())
    }
}

impl std::error::Error for PpError {}

impl From<InstallError> for PpError {
    fn from(err: InstallError) -> Self {
        PpError { kind: Kind::Error, name: err.name().to_owned(), message: err.message.clone(), install: Some(err) }
    }
}

impl From<NodeError> for PpError {
    fn from(err: NodeError) -> Self {
        InstallError::from(err).into()
    }
}

impl From<ppo_brawl_assets::Error> for PpError {
    fn from(err: ppo_brawl_assets::Error) -> Self {
        InstallError::from(err).into()
    }
}

impl From<PpError> for ppo_ipc::IpcError {
    fn from(err: PpError) -> Self {
        ppo_ipc::IpcError::named(err.name, err.message)
    }
}

pub(crate) fn io(err: &std::io::Error, syscall: &str, path: &str) -> PpError {
    NodeError::from_io(err, syscall, path).into()
}
