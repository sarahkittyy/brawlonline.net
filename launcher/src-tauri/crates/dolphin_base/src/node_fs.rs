//! Node's `os.tmpdir()` and `fs.mkdtemp()`, which dolphin_tool and others use: ppo-common's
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

/// `fs.mkdir(path, { recursive: true })` as Node makes the folders (node_file.cc MKDirpAsync): the
/// folder itself first, then, for each one whose parent is missing, the parent; what is in the way
/// decides the error, and the error names the folder it was made at
/// (`ENOTDIR: not a directory, mkdir 'C:\a\file\b'`). The same as ppo-spectate's `js::mkdir_recursive`.
/// Answers the first folder it made (`undefined`, `None`, when there was nothing to make).
pub fn mkdir_recursive_sync(path: &str) -> Result<Option<String>, crate::error::DolphinError> {
    use ppo_common::node_error::{code_of, description};
    let failed = |code: &'static str, at: &str| crate::error::DolphinError { message: format!("{code}: {}, mkdir '{at}'", description(code)), code: Some(code), name: None };
    let mut first: Option<String> = None;
    let mut paths = vec![path.to_owned()];
    while let Some(next) = paths.pop() {
        let mut made = std::fs::create_dir(&next).map_err(|err| code_of(&err));
        loop {
            match made {
                Ok(()) => {
                    if first.is_none() {
                        first = Some(next.clone());
                    }
                }
                Err(code @ ("EACCES" | "ENOSPC" | "ENOTDIR" | "EPERM")) => return Err(failed(code, &next)),
                Err("ENOENT") => {
                    let parent = match next.rfind(std::path::MAIN_SEPARATOR) {
                        Some(at) => &next[..at],
                        None => next.as_str(),
                    };
                    if parent != next {
                        let parent = parent.to_owned();
                        paths.push(next.clone());
                        paths.push(parent);
                    } else if paths.is_empty() {
                        made = Err("EEXIST");
                        continue;
                    }
                }
                // Something is there, or another error: what is there decides.
                Err(code) => {
                    let found = ppo_common::fs_stat::metadata(&next);
                    if code == "EEXIST" && !paths.is_empty() {
                        match found {
                            Ok(found) if found.is_dir() => {}
                            _ => return Err(failed("ENOTDIR", &next)),
                        }
                    } else {
                        return match found {
                            Ok(found) if found.is_dir() => Ok(first),
                            Ok(_) => Err(failed("EEXIST", &next)),
                            Err(err) => Err(failed(code_of(&err), &next)),
                        };
                    }
                }
            }
            break;
        }
    }
    Ok(first)
}

/// [`mkdir_recursive_sync`] off the runtime's threads.
pub async fn mkdir_recursive(path: &str) -> Result<Option<String>, crate::error::DolphinError> {
    let path = path.to_owned();
    let at = path.clone();
    match tokio::task::spawn_blocking(move || mkdir_recursive_sync(&path)).await {
        Ok(made) => made,
        Err(_) => Err(crate::error::DolphinError::new(format!("mkdir '{at}' was stopped"))),
    }
}

/// `path.join(os.tmpdir(), name)`.
pub fn in_tmpdir(name: &str) -> String {
    ppo_common::node_os::in_tmpdir(name)
}
