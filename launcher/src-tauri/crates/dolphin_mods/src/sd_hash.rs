//! An SD card's root as rooms compare cards (docs/design/brawl-mods.md §6.5), from `DolphinTool
//! sdhash`: BLAKE2b-256 of the card's manifest (a hash per 64 KiB chunk; the chunks no file uses
//! count as zero, so leftover deleted data never makes two cards differ). DolphinTool keeps the
//! chunks' hashes in the netplay User folder's cache (`-u`), where a room's Dolphin finds them:
//! a card is read once, not again when it hosts.
//!
//! The port of `mods/sd_hash.ts`.

use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use ppo_common::js::{slice, string_to_number, trim};
use ppo_common::node_error::NodeError;
use ppo_common::node_spawn::{self, NodeSpawnOptions};
use ppo_dolphin_base::spawn_refused::SpawnFailure;
use tokio::io::AsyncReadExt;

use crate::build_hash::Progress;

/// An 8 GB card on a slow USB drive.
const SD_HASH_TIMEOUT_MS: u64 = 30 * 60_000;

/// `(toolPath, sdPath, userDir, onProgress) => root`.
pub type SdHashFn = Arc<dyn Fn(String, String, String, Option<Progress>) -> BoxFuture<'static, Result<String, NodeError>> + Send + Sync>;

/// `{ done, total }` of a progress line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SdHashProgress {
    pub done: f64,
    pub total: f64,
}

/// Parses DolphinTool's "progress <done> <total>" lines (stderr).
pub fn parse_sd_hash_progress(line: &str) -> Option<SdHashProgress> {
    let rest = trim(line).strip_prefix("progress ")?;
    let (a, b) = rest.split_once(' ')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if !digits(a) || !digits(b) {
        return None;
    }
    Some(SdHashProgress { done: string_to_number(a), total: string_to_number(b) })
}

/// `sdCardRoot` as an [`SdHashFn`].
pub fn sd_card_root_fn() -> SdHashFn {
    Arc::new(|tool, sd, user, progress| Box::pin(async move { sd_card_root(&tool, &sd, &user, progress).await }))
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The card's root (64 hex digits), from `DolphinTool sdhash -i <card> -u <user> -p`.
pub async fn sd_card_root(tool_path: &str, sd_path: &str, user_dir: &str, on_progress: Option<Progress>) -> Result<String, NodeError> {
    // spawn(toolPath, [...], { windowsHide: true }): as Node starts it (node_spawn).
    let args: Vec<String> = ["sdhash", "-i", sd_path, "-u", user_dir, "-p"].iter().map(|a| a.to_string()).collect();
    let mut child = match node_spawn::spawn(tool_path, &args, &NodeSpawnOptions { windows_hide: true, ..Default::default() }) {
        Ok(child) => child,
        Err(err) => {
            let failure = SpawnFailure::from_io(&err, tool_path);
            return Err(NodeError::with_code(failure.code.unwrap_or_default(), failure.message));
        }
    };
    let killer = child.killer();
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let mut out = Vec::new();
    let mut err_text = String::new();
    let read_out = async {
        let _ = stdout.read_to_end(&mut out).await;
    };
    let read_err = async {
        let mut pending: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 16 * 1024];
        loop {
            let n = match stderr.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            pending.extend_from_slice(&chunk[..n]);
            // Each whole line (split at \r?\n); the rest waits for more.
            while let Some(at) = pending.iter().position(|&b| b == b'\n') {
                let mut line: Vec<u8> = pending.drain(..=at).collect();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                let line = String::from_utf8_lossy(&line).into_owned();
                if let Some(p) = parse_sd_hash_progress(&line) {
                    if let Some(on_progress) = &on_progress {
                        on_progress(p.done, p.total);
                    }
                } else if !trim(&line).is_empty() {
                    err_text.push_str(trim(&line));
                    err_text.push('\n');
                }
            }
        }
    };
    let both = async {
        tokio::join!(read_out, read_err);
    };
    if tokio::time::timeout(Duration::from_millis(SD_HASH_TIMEOUT_MS), both).await.is_err() {
        killer.kill();
        return Err(NodeError::plain("Checking the SD card took too long."));
    }
    let status = child.wait().await.map_err(|e| NodeError::from_io_call(&e, "wait"))?;
    let out = String::from_utf8_lossy(&out).into_owned();
    let root = trim(&out).to_lowercase();
    if status.code() == Some(0) && is_hex64(&root) {
        return Ok(root);
    }
    let code = status.code().map(|c| c.to_string()).unwrap_or_else(|| "null".to_owned());
    let detail = if !trim(&err_text).is_empty() {
        trim(&err_text).to_owned()
    } else if !trim(&out).is_empty() {
        trim(&out).to_owned()
    } else {
        format!("exit code {code}")
    };
    Err(NodeError::plain(format!(
        "{}: could not check the SD card: {}",
        ppo_common::node_path::basename(tool_path),
        slice(&detail, 0, Some(200))
    )))
}
