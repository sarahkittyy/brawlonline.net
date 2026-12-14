//! A thrown JavaScript `Error`, as the TypeScript's functions throw them: its `message`. Where the
//! message reaches the player (a toast, an endpoint's failure) it is the TypeScript's text.
//!
//! An I/O failure's message is Rust's ("The system cannot find the file specified. (os error 2)"),
//! not Node's ("ENOENT: no such file or directory, open '...'"): see PORT_NOTES.md. Its Node code
//! is kept in `code`.

use crate::node_errors::node_error_code;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DolphinError {
    pub message: String,
    /// Node's `err.code` when this was an I/O error ("ENOENT", "EPERM" ...).
    pub code: Option<&'static str>,
}

impl DolphinError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), code: None }
    }
}

impl fmt::Display for DolphinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DolphinError {}

impl From<std::io::Error> for DolphinError {
    fn from(err: std::io::Error) -> Self {
        Self { message: err.to_string(), code: Some(node_error_code(&err)) }
    }
}

impl From<DolphinError> for ppo_ipc::IpcError {
    fn from(err: DolphinError) -> Self {
        ppo_ipc::IpcError::new(err.message)
    }
}

pub type DolphinResult<T> = Result<T, DolphinError>;
