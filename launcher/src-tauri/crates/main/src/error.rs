//! A thrown JavaScript `Error` of the main module: its `message`, and Node's `code` when it came
//! from the file system or a child process (`err.code`: "ENOENT", "EPERM", ...). Not a file of the
//! TypeScript.

use ppo_common::node_error::NodeError;
use ppo_common::preconditions::PreconditionError;
use ppo_dolphin_base::DolphinError;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainError {
    pub message: String,
    pub code: Option<String>,
}

impl MainError {
    /// `new Error(message)`.
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), code: None }
    }

    pub fn with_code(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self { message: message.into(), code: Some(code.into()) }
    }

    /// What stands for `err.stack` in a log line: its first line, `Error: <message>` (a Rust error
    /// has no JavaScript frames; ppo-platform's PORT_NOTES.md, "Differences that remain").
    pub fn stack(&self) -> String {
        if self.message.is_empty() {
            "Error".to_string()
        } else {
            format!("Error: {}", self.message)
        }
    }
}

impl fmt::Display for MainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for MainError {}

impl From<NodeError> for MainError {
    fn from(err: NodeError) -> Self {
        Self { code: (!err.code.is_empty()).then_some(err.code), message: err.message }
    }
}

impl From<PreconditionError> for MainError {
    fn from(err: PreconditionError) -> Self {
        Self::new(err.message)
    }
}

impl From<DolphinError> for MainError {
    fn from(err: DolphinError) -> Self {
        Self { message: err.message, code: err.code.map(str::to_owned) }
    }
}

impl From<MainError> for ppo_ipc::IpcError {
    fn from(err: MainError) -> Self {
        ppo_ipc::IpcError::new(err.message)
    }
}

pub type MainResult<T> = Result<T, MainError>;
