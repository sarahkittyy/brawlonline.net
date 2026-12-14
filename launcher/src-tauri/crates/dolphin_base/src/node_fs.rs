//! Node's `os.tmpdir()` and `fs.mkdtemp()`, which dolphin_tool.ts and others use: ppo-common's
//! (`ppo_common::node_os`), given on here.

use std::io;

/// `os.tmpdir()`.
pub fn os_tmpdir() -> String {
    ppo_common::node_os::tmpdir()
}

/// `fs.promises.mkdtemp(prefix)`: a new folder named `prefix` and six random letters or digits
/// (only its owner may enter it, on macOS and Linux). Returns its path.
pub async fn mkdtemp(prefix: &str) -> io::Result<String> {
    let prefix = prefix.to_string();
    tokio::task::spawn_blocking(move || ppo_common::node_os::mkdtemp_io(&prefix)).await.map_err(io::Error::other)?
}

/// `path.join(os.tmpdir(), name)`.
pub fn in_tmpdir(name: &str) -> String {
    ppo_common::node_os::in_tmpdir(name)
}
