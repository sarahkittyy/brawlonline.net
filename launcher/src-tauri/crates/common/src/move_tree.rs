//! utils/move_tree.ts.
// Moves a freshly written folder into place, waiting out (or copying past) a program that holds a
// file in it.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::js;
use crate::node_error::NodeError;
use crate::node_fs;
use crate::remove_tree::remove_tree;
use std::future::Future;
use std::path::Path;

/// What Windows answers a rename with while another program has a file in the folder open.
const HELD_CODES: [&str; 3] = ["EPERM", "EACCES", "EBUSY"];

pub struct MoveTreeOptions<'a> {
    /// Renames in all, with a linear backoff (`delayMs`, 2 * `delayMs`, ...): ~22 s by default.
    pub tries: u32,
    pub delay_ms: f64,
    /// When the folder still can't be renamed: copy it to `to`, then delete `from` (what it can).
    pub copy_fallback: bool,
    pub log: Option<&'a (dyn Fn(String) + Sync)>,
}

impl Default for MoveTreeOptions<'_> {
    fn default() -> Self {
        Self { tries: 15, delay_ms: 200.0, copy_fallback: false, log: None }
    }
}

/// `fs.promises.rename(from, to)`, with Node's error.
pub async fn rename(from: &Path, to: &Path) -> Result<(), NodeError> {
    tokio::fs::rename(from, to).await.map_err(|err| NodeError::from_io_dest(&err, "rename", from, to))
}

/// `fs.promises.rename(from, to)` for a folder just written. On Windows a folder can't be renamed
/// while another program has a file in it open, and an antivirus scans the files of a fresh unpack
/// (a new .exe and its DLLs) right after they are written: the rename failed with "EPERM: operation
/// not permitted" and the download was thrown away (board card, EmissaryRecomp v0.7.5). Tried again
/// for a while; with `copyFallback`, the files are then copied, which a scan doesn't stop.
pub async fn move_tree(from: impl AsRef<Path>, to: impl AsRef<Path>, opts: MoveTreeOptions<'_>) -> Result<(), NodeError> {
    move_tree_using(
        from.as_ref(),
        to.as_ref(),
        opts,
        |a, b| {
            let (a, b) = (a.to_owned(), b.to_owned());
            async move { rename(&a, &b).await }
        },
        |a, b| {
            let (a, b) = (a.to_owned(), b.to_owned());
            async move { node_fs::cp_recursive(a, b).await }
        },
    )
    .await
}

/// [`move_tree`] with the rename and the copy given (the TypeScript's `rename` and `cp` test hooks).
/// `cp(from, to)` stands for `fs.promises.cp(from, to, { recursive: true, errorOnExist: true, force: false })`.
pub async fn move_tree_using<R, RFut, C, CFut>(
    from: &Path,
    to: &Path,
    opts: MoveTreeOptions<'_>,
    mut rename: R,
    mut cp: C,
) -> Result<(), NodeError>
where
    R: FnMut(&Path, &Path) -> RFut,
    RFut: Future<Output = Result<(), NodeError>>,
    C: FnMut(&Path, &Path) -> CFut,
    CFut: Future<Output = Result<(), NodeError>>,
{
    let MoveTreeOptions { tries, delay_ms, copy_fallback, log } = opts;
    let log = |message: String| {
        if let Some(log) = log {
            log(message);
        }
    };
    let (from_text, to_text) = (from.to_string_lossy(), to.to_string_lossy());
    let mut last_err: Option<NodeError> = None;
    for attempt in 1..=tries {
        match rename(from, to).await {
            Ok(()) => {
                if attempt > 1 {
                    log(format!("Moved {from_text} to {to_text} on try {attempt}"));
                }
                return Ok(());
            }
            Err(err) => {
                if !HELD_CODES.contains(&err.code.as_str()) {
                    return Err(err);
                }
                last_err = Some(err);
                if attempt < tries {
                    tokio::time::sleep(js::timeout_duration(f64::from(attempt) * delay_ms)).await;
                }
            }
        }
    }
    // `tries` of 0: the TypeScript throws `undefined` (without copyFallback) or fails on its message.
    let last_err = last_err.unwrap_or_else(|| NodeError::plain("Cannot read properties of undefined (reading 'message')"));
    if !copy_fallback {
        return Err(last_err);
    }
    log(format!("Could not move {from_text} to {to_text} ({}): copying it instead", last_err.message));
    if let Err(err) = cp(from, to).await {
        let _ = remove_tree(to).await;
        return Err(err);
    }
    if let Err(err) = remove_tree(from).await {
        log(format!("Could not delete {from_text} after copying it: {}", err.message));
    }
    Ok(())
}

/// `moveTree(from, to, options)` with every file call as the launcher's Node makes it: the renames
/// are [`node_fs::rename`] (libuv's `MoveFileExW`, which a folder with a file another program has
/// open, a read-only file or a folder in the target's place refuses with EPERM, where Rust's
/// rename asks for POSIX semantics), the copy fallback [`node_fs::cp_recursive`], and its deletes
/// (`removeTree(to)` when the copy fails, `removeTree(from)` after it)
/// [`crate::remove_tree::remove_tree_node`] (a held file left pending, as libuv leaves it).
/// [`move_tree`] renames and deletes with Rust's calls.
pub async fn move_tree_node(from: impl AsRef<Path>, to: impl AsRef<Path>, opts: MoveTreeOptions<'_>) -> Result<(), NodeError> {
    let (from, to) = (from.as_ref(), to.as_ref());
    let renames = MoveTreeOptions { copy_fallback: false, ..opts };
    let result = move_tree_using(
        from,
        to,
        renames,
        |a, b| node_fs::rename(a.to_owned(), b.to_owned()),
        |a, b| node_fs::cp_recursive(a.to_owned(), b.to_owned()),
    )
    .await;
    let last_err = match result {
        // Moved, or a failure that is not a held file's (thrown at once, the fallback not reached;
        // `tries` of 0 is the TypeError reading `lastErr.message`, which the fallback's log line
        // throws in the original).
        Ok(()) => return Ok(()),
        Err(err) if !opts.copy_fallback || !HELD_CODES.contains(&err.code.as_str()) => return Err(err),
        Err(err) => err,
    };
    let log = |message: String| {
        if let Some(log) = opts.log {
            log(message);
        }
    };
    let (from_text, to_text) = (from.to_string_lossy(), to.to_string_lossy());
    log(format!("Could not move {from_text} to {to_text} ({}): copying it instead", last_err.message));
    if let Err(err) = node_fs::cp_recursive(from, to).await {
        let _ = crate::remove_tree::remove_tree_node(to).await;
        return Err(err);
    }
    if let Err(err) = crate::remove_tree::remove_tree_node(from).await {
        log(format!("Could not delete {from_text} after copying it: {}", err.message));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::sync::Mutex;

    fn held(code: &str) -> NodeError {
        NodeError::with_code(code, format!("{code}: operation not permitted, rename"))
    }

    fn tree() -> (PathBuf, PathBuf, PathBuf) {
        let root = crate::test_support::temp_dir("move-tree");
        let from = root.join("v1.partial").join("EmissaryRecomp");
        std::fs::create_dir_all(from.join("bin")).unwrap();
        std::fs::write(from.join("WiiCompiled.exe"), "exe").unwrap();
        std::fs::write(from.join("bin").join("a.dll"), "dll").unwrap();
        let to = root.join("v1");
        (root, from, to)
    }

    fn real_rename(a: &Path, b: &Path) -> impl Future<Output = Result<(), NodeError>> {
        let (a, b) = (a.to_owned(), b.to_owned());
        async move { rename(&a, &b).await }
    }

    fn real_cp(a: &Path, b: &Path) -> impl Future<Output = Result<(), NodeError>> {
        node_fs::cp_recursive(a.to_owned(), b.to_owned())
    }

    #[tokio::test]
    async fn renames_a_folder() {
        let (root, from, to) = tree();
        move_tree(&from, &to, MoveTreeOptions::default()).await.unwrap();
        assert_eq!(std::fs::read_to_string(to.join("bin").join("a.dll")).unwrap(), "dll");
        assert!(!from.exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn tries_again_while_a_file_in_it_is_held() {
        let (root, from, to) = tree();
        let calls = Cell::new(0);
        let logged = Mutex::new(Vec::new());
        let log = |m: String| logged.lock().unwrap().push(m);
        move_tree_using(
            &from,
            &to,
            MoveTreeOptions { delay_ms: 1.0, log: Some(&log), ..Default::default() },
            |a, b| {
                calls.set(calls.get() + 1);
                let fail = calls.get() < 3;
                let renaming = real_rename(a, b);
                async move {
                    if fail {
                        return Err(held("EPERM"));
                    }
                    renaming.await
                }
            },
            real_cp,
        )
        .await
        .unwrap();
        assert_eq!(calls.get(), 3);
        assert!(to.join("WiiCompiled.exe").exists());
        assert_eq!(*logged.lock().unwrap(), vec![format!("Moved {} to {} on try 3", from.display(), to.display())]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn gives_up_with_the_renames_error_without_copy_fallback() {
        let (root, from, to) = tree();
        let calls = Cell::new(0);
        let moving = move_tree_using(
            &from,
            &to,
            MoveTreeOptions { tries: 4, delay_ms: 1.0, ..Default::default() },
            |_, _| {
                calls.set(calls.get() + 1);
                async { Err(held("EPERM")) }
            },
            real_cp,
        )
        .await;
        assert_eq!(moving.unwrap_err().code, "EPERM");
        assert_eq!(calls.get(), 4);
        assert!(!to.exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn copies_the_folder_when_the_rename_keeps_failing_an_antivirus_holds_the_new_exe() {
        let (root, from, to) = tree();
        let logged = Mutex::new(Vec::new());
        let log = |m: String| logged.lock().unwrap().push(m);
        move_tree_using(
            &from,
            &to,
            MoveTreeOptions { tries: 2, delay_ms: 1.0, copy_fallback: true, log: Some(&log) },
            |_, _| async { Err(held("EPERM")) },
            real_cp,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read_to_string(to.join("WiiCompiled.exe")).unwrap(), "exe");
        assert_eq!(std::fs::read_to_string(to.join("bin").join("a.dll")).unwrap(), "dll");
        assert!(!from.exists());
        assert!(logged.lock().unwrap().iter().any(|m| m.contains("copying it instead")));
        assert_eq!(
            *logged.lock().unwrap(),
            vec![format!(
                "Could not move {} to {} (EPERM: operation not permitted, rename): copying it instead",
                from.display(),
                to.display()
            )]
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn leaves_no_half_copy_when_the_copy_fails() {
        let (root, from, to) = tree();
        let moving = move_tree_using(
            &from,
            &to,
            MoveTreeOptions { tries: 1, copy_fallback: true, ..Default::default() },
            |_, _| async { Err(held("EPERM")) },
            |_, to| {
                let to = to.to_owned();
                async move {
                    std::fs::create_dir(&to).unwrap();
                    Err(held("EIO"))
                }
            },
        )
        .await;
        assert_eq!(moving.unwrap_err().code, "EIO");
        assert!(!to.exists());
        assert!(from.exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn does_not_try_again_on_other_errors() {
        let calls = Cell::new(0);
        let moving = move_tree_using(
            Path::new("x"),
            Path::new("y"),
            MoveTreeOptions { delay_ms: 1.0, copy_fallback: true, ..Default::default() },
            |_, _| {
                calls.set(calls.get() + 1);
                async { Err(held("ENOENT")) }
            },
            real_cp,
        )
        .await;
        assert_eq!(moving.unwrap_err().code, "ENOENT");
        assert_eq!(calls.get(), 1);
    }

    /// A folder with a file another program holds cannot be renamed on Windows (EPERM, as in
    /// Node); with copyFallback it is copied, and what can be deleted of the old one is.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_really_held_folder_is_copied() {
        use std::os::windows::fs::OpenOptionsExt;
        let (root, from, to) = tree();
        // Held for reading by others, as a scanner holds it: it can be read (copied), not moved or deleted.
        let holder = std::fs::OpenOptions::new().read(true).share_mode(1).open(from.join("WiiCompiled.exe")).unwrap();
        let err = move_tree(&from, &to, MoveTreeOptions { tries: 2, delay_ms: 1.0, ..Default::default() })
            .await
            .unwrap_err();
        assert_eq!(err.code, "EPERM");
        assert_eq!(
            err.message,
            format!("EPERM: operation not permitted, rename '{}' -> '{}'", from.display(), to.display())
        );
        let logged = Mutex::new(Vec::new());
        let log = |m: String| logged.lock().unwrap().push(m);
        // removeTree(from) fails after its 10 tries (9 s) while the file is held: let go meanwhile.
        let release = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            drop(holder);
        });
        move_tree(&from, &to, MoveTreeOptions { tries: 2, delay_ms: 1.0, copy_fallback: true, log: Some(&log) })
            .await
            .unwrap();
        release.await.unwrap();
        assert_eq!(std::fs::read_to_string(to.join("WiiCompiled.exe")).unwrap(), "exe");
        assert_eq!(std::fs::read_to_string(to.join("bin").join("a.dll")).unwrap(), "dll");
        assert!(!from.exists());
        assert!(logged.lock().unwrap()[0].ends_with("): copying it instead"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
