//! Where on the disk a file dropped on the page, or picked in its file dialog, is (the page asks with
//! `window.launcher.utils.getFilePath(file)`, a synchronous call).
//!
//! A page has no way to read a dropped file's path, so the bridge (src/tauri/bridge) hands the File
//! itself to the web view, which knows its path (webview_windows.rs puts it here under the id the
//! bridge gave it; on macOS and Linux mac/webview.rs and linux/webview.rs keep the paths of what was
//! dropped or picked, [`came_in`]), then asks for that id and waits for the answer. A File the page made itself
//! answers "", as does a Blob.

use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::Notify;

/// The bridge's `sendSync` channel: `[id]`.
pub const CHANNEL: &str = "ppo:filePath";

/// The channel of the bridge's `send` that carries a File to the web view: `[id]`. Nothing listens
/// to it as a channel (shell.rs); the web view's message that carries it is what is read
/// (webview_windows.rs `tell_dropped_files`).
#[cfg_attr(not(windows), allow(dead_code))]
pub const POSTED_CHANNEL: &str = "ppo:filePathPosted";

/// How long the answer to a File handed over is waited for: it is on its way when the question comes.
const WAIT: Duration = Duration::from_secs(2);

/// Files dropped on the page or picked in its file dialog lately: their paths, newest last.
static CAME_IN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Keeps the paths of files the page is about to get (macOS and Linux, whose web views don't say where a File is from).
#[cfg_attr(windows, allow(dead_code))]
pub fn came_in(paths: impl IntoIterator<Item = PathBuf>) {
    let mut files = CAME_IN.lock().unwrap();
    let before = files.len();
    files.extend(paths);
    // The page asks as soon as it has them: those before are kept only a few back.
    let excess = before.min(files.len().saturating_sub(256));
    files.drain(..excess);
}

/// The path of the latest of them with this name and size, "" for none.
#[cfg_attr(windows, allow(dead_code))]
pub fn path_of(name: &str, size: Option<u64>) -> String {
    let files = CAME_IN.lock().unwrap();
    let found = files.iter().rev().find(|path| {
        path.file_name().is_some_and(|n| n.to_string_lossy() == name)
            && size.is_none_or(|size| ppo_common::fs_stat::metadata(path).is_ok_and(|m| m.len() == size))
    });
    found.map(|path| path.to_string_lossy().into_owned()).unwrap_or_default()
}

#[derive(Default)]
pub struct DroppedFiles {
    /// Paths of the Files handed over, by the bridge's id, until asked for.
    by_id: Mutex<HashMap<String, String>>,
    arrived: Notify,
}

impl DroppedFiles {
    /// The web view's answer for the File the bridge handed over as `id`. "" for one not from the disk.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn put(&self, id: String, path: String) {
        self.by_id.lock().unwrap().insert(id, path);
        self.arrived.notify_waiters();
    }

    /// "" when the file is not one from the disk.
    pub async fn path_for(&self, args: &[Value]) -> String {
        if let Some(id) = args.first().and_then(Value::as_str) {
            let deadline = tokio::time::Instant::now() + WAIT;
            loop {
                let arrived = self.arrived.notified();
                if let Some(path) = self.by_id.lock().unwrap().remove(id) {
                    return path;
                }
                if tokio::time::timeout_at(deadline, arrived).await.is_err() {
                    return self.by_id.lock().unwrap().remove(id).unwrap_or_default();
                }
            }
        }
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_file_that_came_in_is_found_by_its_name_and_size() {
        let dir = std::env::temp_dir().join(format!("ppo-came-in-{}", std::process::id()));
        let put = |folder: &str, bytes: &[u8]| {
            let at = dir.join(folder).join("FitMario00.pac");
            ppo_common::fs_stat::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, bytes).unwrap();
            at
        };
        let (a, b) = (put("a", b"one"), put("b", b"three"));
        came_in([a.clone(), b.clone()]);
        assert_eq!(path_of("FitMario00.pac", Some(3)), a.to_string_lossy());
        assert_eq!(path_of("FitMario00.pac", Some(5)), b.to_string_lossy());
        assert_eq!(path_of("FitMario00.pac", None), b.to_string_lossy());
        assert_eq!(path_of("FitMario00.pac", Some(4)), "");
        assert_eq!(path_of("FitLuigi00.pac", None), "");
        // However many come at once, all of them are known.
        came_in((0..300).map(|i| dir.join(format!("{i}.pac"))));
        assert_eq!(path_of("0.pac", None), dir.join("0.pac").to_string_lossy());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_file_handed_over_is_answered_when_its_path_arrives() {
        let files = std::sync::Arc::new(DroppedFiles::default());
        // Already here.
        files.put("1".into(), "C:\\a.brep".into());
        assert_eq!(files.path_for(&[json!("1")]).await, "C:\\a.brep");
        // Asked for once.
        let late = files.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            late.put("2".into(), "C:\\b.brep".into());
        });
        assert_eq!(files.path_for(&[json!("2")]).await, "C:\\b.brep");
        // Not a question.
        assert_eq!(files.path_for(&[]).await, "");
    }
}
