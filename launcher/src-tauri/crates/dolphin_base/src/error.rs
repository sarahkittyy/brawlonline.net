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
    /// The `name` of an error class that sets one (disk_space.ts `DiskSpaceError`, app_updater.ts
    /// `LauncherUpdateRequiredError`); `None` is a plain `Error`'s "Error".
    pub name: Option<&'static str>,
}

impl DolphinError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), code: None, name: None }
    }

    /// An error whose class sets `name`.
    pub fn named(name: &'static str, message: impl Into<String>) -> Self {
        Self { message: message.into(), code: None, name: Some(name) }
    }

    /// `err.name`.
    pub fn name(&self) -> &'static str {
        self.name.unwrap_or("Error")
    }

    /// `String(err)`: `<name>: <message>` (the name alone for an empty message), as a log line or a
    /// rejection prints it.
    pub fn js_string(&self) -> String {
        if self.message.is_empty() {
            self.name().to_owned()
        } else {
            format!("{}: {}", self.name(), self.message)
        }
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
        Self { message: err.to_string(), code: Some(node_error_code(&err)), name: None }
    }
}

impl From<DolphinError> for ppo_ipc::IpcError {
    fn from(err: DolphinError) -> Self {
        match err.name {
            Some(name) => ppo_ipc::IpcError::named(name, err.message),
            None => ppo_ipc::IpcError::new(err.message),
        }
    }
}

pub type DolphinResult<T> = Result<T, DolphinError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_named_error_reaches_the_page_and_the_log_with_its_name() {
        let err = DolphinError::named("DiskSpaceError", "Not enough space");
        assert_eq!(err.js_string(), "DiskSpaceError: Not enough space");
        let ipc = ppo_ipc::IpcError::from(err);
        assert_eq!(ipc.js_string(), "DiskSpaceError: Not enough space");
        let plain = DolphinError::new("gone");
        assert_eq!(plain.js_string(), "Error: gone");
        assert_eq!(ppo_ipc::IpcError::from(plain).js_string(), "Error: gone");
        assert_eq!(DolphinError::new("").js_string(), "Error");
    }
}
