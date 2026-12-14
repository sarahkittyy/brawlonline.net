//! Node's `os.tmpdir()` and `fs.mkdtemp()`, which dolphin_tool.ts and others use.
// TODO(port): use ppo_common's when it has them.

use crate::node_path;
use std::io;

/// `os.tmpdir()`: on Windows `TEMP`, else `TMP`, else `<SystemRoot or windir>\temp`, without a
/// trailing backslash unless it is a drive's root; elsewhere `TMPDIR`, `TMP`, `TEMP`, else `/tmp`,
/// without a trailing slash.
pub fn os_tmpdir() -> String {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    if cfg!(windows) {
        let mut path = env("TEMP")
            .or_else(|| env("TMP"))
            .unwrap_or_else(|| format!("{}\\temp", env("SystemRoot").or_else(|| env("windir")).unwrap_or_default()));
        if path.len() > 1 && path.ends_with('\\') && !path.ends_with(":\\") {
            path.pop();
        }
        path
    } else {
        let mut path = env("TMPDIR").or_else(|| env("TMP")).or_else(|| env("TEMP")).unwrap_or_else(|| "/tmp".to_string());
        if path.len() > 1 && path.ends_with('/') {
            path.pop();
        }
        path
    }
}

/// `fs.promises.mkdtemp(prefix)`: a new folder named `prefix` and six random letters or digits
/// (only its owner may enter it, on macOS and Linux). Returns its path.
pub async fn mkdtemp(prefix: &str) -> io::Result<String> {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    for _ in 0..100 {
        let random = uuid::Uuid::new_v4();
        let suffix: String = random.as_bytes()[..6].iter().map(|b| CHARS[*b as usize % CHARS.len()] as char).collect();
        let dir = format!("{prefix}{suffix}");
        #[allow(unused_mut)]
        let mut builder = tokio::fs::DirBuilder::new();
        #[cfg(unix)]
        builder.mode(0o700);
        match builder.create(&dir).await {
            Ok(()) => return Ok(dir),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "no free name for a temporary folder"))
}

/// `path.join(os.tmpdir(), name)`.
pub fn in_tmpdir(name: &str) -> String {
    node_path::join(&[&os_tmpdir(), name])
}
