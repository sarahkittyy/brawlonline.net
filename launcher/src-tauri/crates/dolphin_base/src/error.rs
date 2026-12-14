//! A thrown JavaScript `Error`, as the TypeScript's functions throw them: its `message`. Where the
//! message reaches the player (a toast, an endpoint's failure) it is the TypeScript's text.
//!
//! A failed file call is Node's error (`DolphinError::fs` and the others: "ENOENT: no such file or
//! directory, open '...'"); an `io::Error` turned into one by `?` keeps Rust's text ("The system
//! cannot find the file specified. (os error 2)") with Node's code in `code` (PORT_NOTES.md says
//! where that is left).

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

impl DolphinError {
    /// The error Node throws when `syscall` on `path` failed with `err`:
    /// `ENOENT: no such file or directory, open 'C:\x'`, with its code.
    pub fn fs(err: &std::io::Error, syscall: &str, path: impl AsRef<std::path::Path>) -> Self {
        Self::of_node(ppo_common::node_error::NodeError::from_io(err, syscall, path), err, syscall)
    }

    /// The same for a call with two paths: `EPERM: operation not permitted, rename 'a' -> 'b'`.
    pub fn fs_dest(err: &std::io::Error, syscall: &str, path: impl AsRef<std::path::Path>, dest: impl AsRef<std::path::Path>) -> Self {
        Self::of_node(ppo_common::node_error::NodeError::from_io_dest(err, syscall, path, dest), err, syscall)
    }

    /// `fs.readFile(path)`'s error (a folder is `EISDIR: illegal operation on a directory, read`).
    pub fn read_file(err: &std::io::Error, path: impl AsRef<std::path::Path>) -> Self {
        Self::of_node(ppo_common::node_error::NodeError::from_io_read_file(err, path), err, "open")
    }

    fn of_node(node: ppo_common::node_error::NodeError, err: &std::io::Error, syscall: &str) -> Self {
        let code = if node.code == "EISDIR" { "EISDIR" } else { ppo_common::node_error::code_of_call(err, syscall) };
        Self { message: node.message, code: Some(code), name: None }
    }
}

impl From<std::io::Error> for DolphinError {
    fn from(err: std::io::Error) -> Self {
        Self { message: err.to_string(), code: Some(node_error_code(&err)), name: None }
    }
}

/// A Node error as the original rethrows it: its message and code (a SystemError of fs.cp, whose
/// code is `ERR_...`, keeps the class's name).
impl From<ppo_common::node_error::NodeError> for DolphinError {
    fn from(err: ppo_common::node_error::NodeError) -> Self {
        let name = err.code.starts_with("ERR_").then_some("SystemError");
        Self { code: static_code(&err.code), message: err.message, name }
    }
}

/// A code's text that lives as long as the program (`code` is `&'static str`): each code once.
fn static_code(code: &str) -> Option<&'static str> {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    if code.is_empty() {
        return None;
    }
    static CODES: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut codes = CODES.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = codes.get(code) {
        return Some(known);
    }
    let leaked: &'static str = Box::leak(code.to_owned().into_boxed_str());
    codes.insert(leaked);
    Some(leaked)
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
