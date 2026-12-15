//! An Other Games room's SD card, asked about before Dolphin starts (docs/design/brawl-mods.md §6.5). A host's
//! launcher puts its card's listing on the accounts server when it hosts (`DolphinTool sdhash --listing`); a
//! joiner's launcher fetches it by the room's card root and compares it with its own card (`DolphinTool
//! sdcompare`), then asks.
//!
//! The port of `mods/sd_listing.ts`. What `parseSdCompare` and the compare give (`Extract<ModSdCardCheck,
//! { kind: "differs" }>`) is a `ModSdCardCheck::Differs`.

use std::future::Future;
use std::time::Duration;

use futures::future::BoxFuture;
use ppo_common::js::{slice, trim};
use ppo_common::js_value::JsValue;
use ppo_common::node_error::NodeError;
use ppo_common::node_path::{basename, join};
use ppo_common::node_spawn::{self, NodeSpawnOptions};
use ppo_dolphin_base::spawn_refused::SpawnFailure;
use tokio::io::AsyncReadExt;

use crate::types::ModSdCardCheck;

/// The card was hashed just before (its hashes are cached), so these only read the cache.
const TOOL_TIMEOUT_MS: u64 = 5 * 60_000;
/// How many differing files the dialog can name.
const NAMES: usize = 50;

/// Where a room card's listing is kept on the server (accounts `sd_cards.rs`).
pub trait SdListingStore: Send + Sync {
    /// Stores the listing of the card `root` (the server keeps one per root).
    fn upload(&self, uid: &str, root: &str, listing: Vec<u8>) -> BoxFuture<'static, Result<(), NodeError>>;
    /// The listing of the card `root`, or `None` when the server has none.
    fn fetch(&self, uid: &str, root: &str) -> BoxFuture<'static, Result<Option<Vec<u8>>, NodeError>>;
}

/// `noListings`.
pub struct NoListings;

impl SdListingStore for NoListings {
    fn upload(&self, _uid: &str, _root: &str, _listing: Vec<u8>) -> BoxFuture<'static, Result<(), NodeError>> {
        Box::pin(async { Ok(()) })
    }
    fn fetch(&self, _uid: &str, _root: &str) -> BoxFuture<'static, Result<Option<Vec<u8>>, NodeError>> {
        Box::pin(async { Ok(None) })
    }
}

/// Runs DolphinTool; its stdout, or its error line. (Each output read whole and decoded once: Node decodes each
/// chunk, see PORT_NOTES.md's deviations.)
async fn run_tool(tool_path: &str, args: &[&str]) -> Result<String, NodeError> {
    // spawn(toolPath, args, { windowsHide: true }): as Node starts it (node_spawn).
    let owned: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let mut child = match node_spawn::spawn(tool_path, &owned, &NodeSpawnOptions { windows_hide: true, ..Default::default() }) {
        Ok(child) => child,
        Err(err) => {
            let failure = SpawnFailure::from_io(&err, tool_path);
            return Err(NodeError::with_code(failure.code.unwrap_or_default(), failure.message));
        }
    };
    let killer = child.killer();
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let both = async {
        let (_, _) = tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err));
        child.wait().await
    };
    let waited = tokio::time::timeout(Duration::from_millis(TOOL_TIMEOUT_MS), both).await;
    let status = match waited {
        Ok(status) => status.map_err(|e| NodeError::from_io_call(&e, "wait"))?,
        Err(_) => {
            killer.kill();
            return Err(NodeError::plain(format!("{} {} took too long.", basename(tool_path), args[0])));
        }
    };
    let out = String::from_utf8_lossy(&out).into_owned();
    if status.code() == Some(0) {
        return Ok(out);
    }
    let err = String::from_utf8_lossy(&err).into_owned();
    let code = status.code().map(|c| c.to_string()).unwrap_or_else(|| "null".to_owned());
    let detail = if !trim(&err).is_empty() {
        trim(&err).to_owned()
    } else if !trim(&out).is_empty() {
        trim(&out).to_owned()
    } else {
        format!("exit code {code}")
    };
    Err(NodeError::plain(format!("{} {}: {}", basename(tool_path), args[0], slice(&detail, 0, Some(200)))))
}

fn temp_file(what: &str) -> String {
    join(&[&ppo_common::node_os::tmpdir(), &format!("brawl-online-{what}-{}.bin", uuid::Uuid::new_v4())])
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A card's root and listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdListing {
    pub root: String,
    pub listing: Vec<u8>,
}

/// The listing of the card at `sd_path` (DolphinTool sdhash --listing), and its root.
pub async fn read_sd_listing(tool_path: &str, sd_path: &str, user_dir: &str) -> Result<SdListing, NodeError> {
    let file = temp_file("sd-listing");
    let result = async {
        let out = run_tool(tool_path, &["sdhash", "-i", sd_path, "-u", user_dir, "-l", &file]).await?;
        let root = trim(&out).to_lowercase();
        if !is_hex64(&root) {
            return Err(NodeError::plain(format!(
                "{} sdhash: no root in \"{}\"",
                basename(tool_path),
                slice(trim(&out), 0, Some(80))
            )));
        }
        let listing = tokio::fs::read(&file).await.map_err(|e| NodeError::from_io(&e, "open", &file))?;
        Ok(SdListing { root, listing })
    }
    .await;
    let _ = ppo_common::node_fs::unlink_path(&file).await;
    result
}

/// DolphinTool sdcompare's answer (a `ModSdCardCheck::Differs`), or `None` for anything else.
pub fn parse_sd_compare(stdout: &str) -> Option<ModSdCardCheck> {
    let value = ppo_common::js_json::parse(trim(stdout)).ok()?;
    let get = |key: &str| match &value {
        JsValue::Object(o) => o.get(key).cloned(),
        _ => None,
    };
    if !matches!(value, JsValue::Object(_) | JsValue::Array(_)) {
        return None;
    }
    let (Some(JsValue::Number(bytes)), Some(JsValue::Number(files)), Some(JsValue::Array(names))) = (get("bytes"), get("files"), get("names")) else {
        return None;
    };
    let names: Vec<String> = names
        .into_iter()
        .filter_map(|n| match n {
            JsValue::String(s) => Some(s),
            _ => None,
        })
        .take(NAMES)
        .collect();
    let files_known = !matches!(get("filesKnown"), Some(JsValue::Bool(false)));
    Some(ModSdCardCheck::Differs { bytes, files, names, files_known })
}

/// What the card at `sd_path` would download of the card `root`, from that card's listing.
pub async fn compare_sd_listing(tool_path: &str, sd_path: &str, user_dir: &str, listing: &[u8], root: &str) -> Result<ModSdCardCheck, NodeError> {
    let file = temp_file("sd-room-listing");
    let result = async {
        tokio::fs::write(&file, listing).await.map_err(|e| NodeError::from_io(&e, "open", &file))?;
        let names = NAMES.to_string();
        let out = run_tool(tool_path, &["sdcompare", "-i", sd_path, "-u", user_dir, "-l", &file, "-r", root, "-n", &names]).await?;
        parse_sd_compare(&out).ok_or_else(|| {
            NodeError::plain(format!("{} sdcompare: unreadable answer \"{}\"", basename(tool_path), slice(trim(&out), 0, Some(80))))
        })
    }
    .await;
    let _ = ppo_common::node_fs::unlink_path(&file).await;
    result
}

/// `${err}` of an Error: "Error: <message>" ("Error" for none).
fn error_text(err: &NodeError) -> String {
    if err.message.is_empty() {
        "Error".to_owned()
    } else {
        format!("Error: {}", err.message)
    }
}

/// The question to ask before joining a room whose card is `room_root` ("" for none) with a game whose card is
/// `own_root` (`None` for none). A listing that cannot be had or compared asks without sizes rather than not at all.
pub async fn check_room_card<F, FF, C, CF>(own_root: Option<&str>, room_root: &str, fetch_listing: F, compare: C, log: Option<&(dyn Fn(&str) + Send + Sync)>) -> ModSdCardCheck
where
    F: FnOnce() -> FF,
    FF: Future<Output = Result<Option<Vec<u8>>, NodeError>>,
    C: FnOnce(Vec<u8>) -> CF,
    CF: Future<Output = Result<ModSdCardCheck, NodeError>>,
{
    // No card on one side: rooms grey that out (room_match); same card: nothing to download.
    let own = own_root.unwrap_or_default();
    if own.is_empty() || room_root.is_empty() || own == room_root {
        return ModSdCardCheck::Same;
    }
    let listing = match fetch_listing().await {
        Ok(Some(listing)) => listing,
        Ok(None) => return ModSdCardCheck::Unknown,
        Err(err) => {
            if let Some(log) = log {
                log(&format!("the room's SD card listing could not be fetched: {}", error_text(&err)));
            }
            return ModSdCardCheck::Unknown;
        }
    };
    match compare(listing).await {
        Ok(ModSdCardCheck::Differs { bytes, .. }) if bytes == 0.0 => ModSdCardCheck::Same,
        Ok(diff) => diff,
        Err(err) => {
            if let Some(log) = log {
                log(&format!("the room's SD card listing could not be compared: {}", error_text(&err)));
            }
            ModSdCardCheck::Unknown
        }
    }
}
