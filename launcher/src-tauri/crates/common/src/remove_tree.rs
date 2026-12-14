//! utils/remove_tree.ts.
// Deletes a file or folder tree, trying again for a while when something holds a file in it.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::js;
use crate::node_error::NodeError;
use crate::node_fs;
use std::future::Future;
use std::path::Path;

/// The errors a file another program holds gives on Windows (and a folder still emptying).
const RETRY_CODES: [&str; 6] = ["EBUSY", "EPERM", "EACCES", "ENOTEMPTY", "EMFILE", "ENFILE"];

/// `removeTree`'s options: `{ tries = 10, delayMs = 200 }`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RemoveTreeOptions {
    pub tries: u32,
    pub delay_ms: f64,
}

impl Default for RemoveTreeOptions {
    fn default() -> Self {
        Self { tries: 10, delay_ms: 200.0 }
    }
}

/// `removeTree(p)`: with the default tries and delay.
pub async fn remove_tree(p: impl AsRef<Path>) -> Result<(), NodeError> {
    remove_tree_with(p, RemoveTreeOptions::default()).await
}

/// `fs.promises.rm(p, { recursive: true, force: true })`, tried again up to `tries` times in all
/// with a linear backoff (`delayMs`, 2 * `delayMs`, ...) while it fails with an error a held file
/// gives. The last error is thrown.
///
/// Never Node's own `maxRetries`: its rimraf retries in every folder of the tree, and a folder's
/// retry deletes its children again with their own retries, so the wait for one held file is
/// multiplied by `maxRetries + 1` per folder above it. With 10 retries of 200 ms a held file four
/// folders down took hours (bug report #148: Play said "The game files are being moved" for good
/// after a move, while the old folder was being deleted).
pub async fn remove_tree_with(p: impl AsRef<Path>, options: RemoveTreeOptions) -> Result<(), NodeError> {
    remove_tree_using(p.as_ref(), options, |path| {
        let path = path.to_owned();
        async move { node_fs::rm_recursive_force(path).await }
    })
    .await
}

/// [`remove_tree_with`] with the delete itself given (the TypeScript's `rm` test hook).
pub async fn remove_tree_using<F, Fut>(p: &Path, options: RemoveTreeOptions, mut rm: F) -> Result<(), NodeError>
where
    F: FnMut(&Path) -> Fut,
    Fut: Future<Output = Result<(), NodeError>>,
{
    let mut attempt: u32 = 1;
    loop {
        match rm(p).await {
            Ok(()) => return Ok(()),
            Err(err) => {
                if attempt >= options.tries || !RETRY_CODES.contains(&err.code.as_str()) {
                    return Err(err);
                }
                tokio::time::sleep(js::timeout_duration(f64::from(attempt) * options.delay_ms)).await;
            }
        }
        attempt += 1;
    }
}

/// `removeTree(p)` with the delete as the launcher's Node makes it: [`node_fs::rm`] with
/// `recursive` and `force` (libuv 1.46's calls), so a file another program holds open shared for
/// delete is left pending, its folders stay and the next try's `lstat` of it fails with EPERM, as
/// in the original. [`remove_tree`] deletes with Rust's calls (the name freed at once).
pub async fn remove_tree_node(p: impl AsRef<Path>) -> Result<(), NodeError> {
    remove_tree_node_with(p, RemoveTreeOptions::default()).await
}

/// [`remove_tree_node`] with its tries and delay: `removeTree(p, { tries, delayMs })`.
pub async fn remove_tree_node_with(p: impl AsRef<Path>, options: RemoveTreeOptions) -> Result<(), NodeError> {
    remove_tree_using(p.as_ref(), options, |path| {
        let path = path.to_owned();
        async move {
            let rm = node_fs::RmOptions { recursive: true, force: true, ..Default::default() };
            node_fs::rm(path, rm).await
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn held(code: &str) -> NodeError {
        NodeError::with_code(code, format!("{code}: resource busy or locked"))
    }

    #[tokio::test]
    async fn deletes_a_tree() {
        let root = crate::test_support::temp_dir("remove-tree");
        std::fs::create_dir_all(root.join("a").join("b").join("c")).unwrap();
        std::fs::write(root.join("a").join("b").join("c").join("f.bin"), "x").unwrap();
        remove_tree(&root).await.unwrap();
        assert!(!root.exists());
    }

    #[tokio::test]
    async fn tries_again_while_a_file_is_held_and_only_from_the_top() {
        let calls = Cell::new(0);
        let paths = std::cell::RefCell::new(Vec::new());
        remove_tree_using(Path::new("x"), RemoveTreeOptions { delay_ms: 1.0, ..Default::default() }, |p| {
            calls.set(calls.get() + 1);
            paths.borrow_mut().push(p.to_owned());
            let fail = calls.get() < 3;
            async move {
                if fail {
                    Err(held("EBUSY"))
                } else {
                    Ok(())
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(calls.get(), 3);
        // Node's own retries run in every folder of the tree (bug report #148): each call is the
        // whole tree again, from the top.
        assert!(paths.borrow().iter().all(|p| p == Path::new("x")));
    }

    #[tokio::test]
    async fn gives_up_after_tries_with_the_last_error() {
        let calls = Cell::new(0);
        let removing =
            remove_tree_using(Path::new("x"), RemoveTreeOptions { tries: 4, delay_ms: 1.0 }, |_| {
                calls.set(calls.get() + 1);
                let n = calls.get();
                async move { Err(NodeError::with_code("EPERM", format!("EPERM: try {n}"))) }
            })
            .await;
        let err = removing.unwrap_err();
        assert_eq!(err.code, "EPERM");
        assert_eq!(err.message, "EPERM: try 4");
        assert_eq!(calls.get(), 4);
    }

    #[tokio::test]
    async fn does_not_try_again_on_other_errors() {
        let calls = Cell::new(0);
        let removing = remove_tree_using(Path::new("x"), RemoveTreeOptions { delay_ms: 1.0, ..Default::default() }, |_| {
            calls.set(calls.get() + 1);
            async { Err(held("EIO")) }
        })
        .await;
        assert_eq!(removing.unwrap_err().code, "EIO");
        assert_eq!(calls.get(), 1);
    }

    /// The waits are `delayMs`, 2 * `delayMs`, ...: 9 waits of 200 ms to 1800 ms by default (9 s).
    #[tokio::test(start_paused = true)]
    async fn waits_longer_before_each_try() {
        let start = tokio::time::Instant::now();
        let at = std::cell::RefCell::new(Vec::new());
        let removing = remove_tree_using(Path::new("x"), RemoveTreeOptions::default(), |_| {
            at.borrow_mut().push(start.elapsed().as_millis());
            async { Err(held("EBUSY")) }
        })
        .await;
        assert_eq!(removing.unwrap_err().code, "EBUSY");
        assert_eq!(*at.borrow(), vec![0, 200, 600, 1200, 2000, 3000, 4200, 5600, 7200, 9000]);
    }

    /// A file another program holds: tried again until it is let go.
    #[cfg(windows)]
    #[tokio::test]
    async fn deletes_a_tree_once_a_held_file_is_let_go() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = crate::test_support::temp_dir("remove-tree-held");
        std::fs::create_dir_all(root.join("a").join("b")).unwrap();
        let file = root.join("a").join("b").join("held.bin");
        std::fs::write(&file, "x").unwrap();
        let holder = std::fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
        let err = remove_tree_with(&root, RemoveTreeOptions { tries: 2, delay_ms: 5.0 }).await.unwrap_err();
        assert_eq!(err.code, "EBUSY");
        assert_eq!(err.message, format!("EBUSY: resource busy or locked, unlink '{}'", file.display()));
        let release = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(60)).await;
            drop(holder);
        });
        remove_tree_with(&root, RemoveTreeOptions { tries: 10, delay_ms: 20.0 }).await.unwrap();
        release.await.unwrap();
        assert!(!root.exists());
    }
}
