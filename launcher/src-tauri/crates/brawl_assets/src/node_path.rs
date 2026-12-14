//! Node's `path.join`, `path.dirname` and `path.sep`, `os.tmpdir()` and `fs.mkdtemp()`, for the paths
//! this crate builds (they go into manifest.json, into DolphinTool's command line and into messages):
//! ppo-common's (`ppo_common::node_path`, `ppo_common::node_os`), given on here for this crate's users.

/// `path.join(...parts)`.
pub fn join(parts: &[&str]) -> String {
    ppo_common::node_path::join(parts)
}

/// `path.dirname(path)`.
pub fn dirname(path: &str) -> String {
    ppo_common::node_path::dirname(path)
}

/// `path.sep`.
pub fn sep() -> &'static str {
    if cfg!(windows) {
        "\\"
    } else {
        "/"
    }
}

/// `os.tmpdir()`.
pub fn os_tmpdir() -> String {
    ppo_common::node_os::tmpdir()
}

/// `fs.mkdtempSync(prefix)`: a new folder named `prefix` and six random letters or digits (only its
/// owner may enter it, on macOS and Linux). Returns its path, or Node's error.
pub fn mkdtemp(prefix: &str) -> crate::Result<String> {
    ppo_common::node_os::mkdtemp_sync(prefix).map_err(crate::Error::node)
}
