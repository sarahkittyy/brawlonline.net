//! What the player is told when Dolphin could not be started (Node's `spawn` failure).

use crate::error::DolphinError;
use crate::node_errors::node_error_code;
use crate::node_path;
use ppo_core::Platform;

/// A failed start of a child process, as Node's `spawn` reports it: its `code` ("EPERM", "ENOENT"
/// ...; `None` for a thrown value that is not an errno error) and its message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnFailure {
    pub code: Option<String>,
    pub message: String,
}

impl SpawnFailure {
    /// What Node's `spawn(file)` gives for this failure: `spawn <file> ENOENT` for a missing
    /// executable (its "error" event), `spawn <CODE>` for anything else (thrown by spawn itself).
    pub fn from_io(err: &std::io::Error, file: &str) -> Self {
        let code = node_error_code(err);
        let message = if code == "ENOENT" { format!("spawn {file} ENOENT") } else { format!("spawn {code}") };
        Self { code: Some(code.to_string()), message }
    }
}

/// Windows answers CreateProcess with "access denied" (Node: spawn EPERM; UNKNOWN for some policy
/// refusals) when an antivirus or another security program blocks or holds the executable; EACCES
/// is "needs administrator" there and "not executable" on macOS/Linux. The bare "spawn EPERM" told
/// the player nothing (Sarah's board, 2026-10-29: seen when rebinding controls).
/// Returns the error to show instead, or `None` for any other error.
pub fn spawn_refused_error(err: &SpawnFailure, executable_path: &str, platform: Platform) -> Option<DolphinError> {
    let code = err.code.as_deref();
    let detail = &err.message;
    let name = node_path::basename(executable_path);
    if platform == Platform::Windows && (code == Some("EPERM") || code == Some("UNKNOWN")) {
        return Some(DolphinError::new(format!(
            "Windows refused to start Dolphin: an antivirus or other security program is probably blocking \
             {name}. Allow Brawl Online in it (restore {name} if it was quarantined), then try again. \
             ({executable_path}: {detail})"
        )));
    }
    if platform == Platform::Windows && code == Some("EACCES") {
        return Some(DolphinError::new(format!(
            "Windows wants administrator rights to start Dolphin: untick \"Run this program as an \
             administrator\" in {name}'s Properties > Compatibility, then try again. ({executable_path}: {detail})"
        )));
    }
    if code == Some("EACCES") {
        return Some(DolphinError::new(format!(
            "Dolphin could not be started: {executable_path} is not executable. Check the Dolphin \
             Executable setting, or reinstall the launcher. ({detail})"
        )));
    }
    None
}
