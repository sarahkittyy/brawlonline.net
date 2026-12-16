//! Where on the disk a file dropped on the page is (the page asks with
//! `window.launcher.utils.getFilePath(file)`, a synchronous call).
//!
//! A page has no way to read a dropped file's path, so the bridge (src/tauri/bridge) hands the File
//! itself to the web view, which knows its path (webview_windows.rs puts it here under the id the
//! bridge gave it; on macOS and Linux the drop's file URLs kept by mac/webview.rs and
//! linux/webview.rs), then asks for that id and waits for the answer. A File the page made itself
//! answers "", as does a Blob.

use serde_json::Value;
use std::collections::HashMap;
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
