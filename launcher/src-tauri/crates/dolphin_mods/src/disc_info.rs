//! What a disc image is (docs/design/brawl-mods.md §4), read with DolphinTool so every format Dolphin plays works
//! the same: `header -j` (the game ID, the internal name, the revision; a Wii disc has a title ID) and `verify -a
//! sha1` (the SHA-1 of the disc's contents). A plain disc image's SHA-1 is the file's, hashed here with progress.
//!
//! The port of `mods/disc_info.ts`. Errors are `NodeError`s (DolphinTool's runner's `DolphinError`s carried over
//! with their message and code).

use std::sync::Arc;

use futures::future::BoxFuture;
use ppo_common::js::{slice, trim};
use ppo_common::js_value::JsValue;
use ppo_common::node_error::NodeError;
use ppo_dolphin_base::brawl_disc::{brawl_ntsc_u_game_data, BRAWL_NTSC_U_DISC};
use ppo_dolphin_base::dolphin_tool::{exec_tool_fn, with_scratch_user_folder, ExecFn};
use ppo_dolphin_base::error::DolphinError;
use ppo_dolphin_base::game_data::{read_game_data, ByteProgress, GameData};
use serde::Serialize;

use crate::save_import::title_id_hex;
use crate::types::DiscPlatform;
use crate::wad::{is_wad_path, wad_identity};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscInfo {
    pub game_id: String,
    /// The disc's internal name ("New SUPER MARIO BROS. Wii").
    pub title: String,
    #[serde(with = "crate::serde_js::number")]
    pub revision: f64,
    pub platform: DiscPlatform,
    /// A Wii game's title ID (16 hex digits), where its save is kept; `None` for a GameCube disc.
    pub title_id: Option<String>,
}

const HEADER_TIMEOUT_MS: u64 = 60_000;
/// A dual-layer disc from a slow drive.
const VERIFY_TIMEOUT_MS: u64 = 30 * 60_000;

const NOT_A_DISC: &str = "This file is not a GameCube or Wii disc image Dolphin can read.";

fn from_dolphin(err: DolphinError) -> NodeError {
    NodeError::with_code(err.code.unwrap_or_default(), err.message)
}

/// Parses `DolphinTool header -j`.
pub fn parse_header_json(text: &str) -> Result<DiscInfo, NodeError> {
    let json = ppo_common::js_json::parse(text).map_err(|_| NodeError::plain(NOT_A_DISC))?;
    let get = |key: &str| json.as_object().and_then(|o| o.get(key)).cloned().unwrap_or(JsValue::Undefined);
    let game_id = match get("game_id") {
        JsValue::String(s) => s,
        _ => String::new(),
    };
    if !(4..=6).contains(&game_id.len()) || !game_id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) {
        return Err(NodeError::plain(NOT_A_DISC));
    }
    let title = match get("internal_name") {
        JsValue::String(s) => trim(&s).to_owned(),
        _ => String::new(),
    };
    let revision = match get("revision") {
        JsValue::Number(n) if n.is_finite() && n.fract() == 0.0 => n,
        _ => 0.0,
    };
    let title_id_value = get("title_id");
    // Wii discs and WADs both have title IDs.
    let title_id = match title_id_value {
        JsValue::Number(n) if n.is_finite() && n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0 => Some(title_id_hex(n)?),
        _ => None,
    };
    let platform = if matches!(title_id_value, JsValue::Number(_)) { DiscPlatform::Wii } else { DiscPlatform::Gamecube };
    Ok(DiscInfo { title: if title.is_empty() { game_id.clone() } else { title }, game_id, revision, platform, title_id })
}

pub async fn read_disc_info(tool_path: &str, disc_path: &str, exec: Option<ExecFn>) -> Result<DiscInfo, NodeError> {
    let exec = exec.unwrap_or_else(exec_tool_fn);
    let args = vec!["header".to_owned(), "-i".to_owned(), disc_path.to_owned(), "-j".to_owned()];
    let out = exec(tool_path.to_owned(), args, HEADER_TIMEOUT_MS).await.map_err(from_dolphin)?;
    parse_header_json(&out)
}

/// The magic numbers of a disc's header (Dolphin's DiscIO/VolumeWii.h and VolumeGC.h).
const WII_DISC_MAGIC: u32 = 0x5d1c_9ea3;
const GC_DISC_MAGIC: u32 = 0xc233_9f3d;

/// `/\.part\d+\.iso$/i`.
fn is_split_part(p: &str) -> bool {
    let b = p.as_bytes();
    if b.len() < 4 || !b[b.len() - 4..].eq_ignore_ascii_case(b".iso") {
        return false;
    }
    let before = &b[..b.len() - 4];
    let digits = before.iter().rev().take_while(|c| c.is_ascii_digit()).count();
    let head = &before[..before.len() - digits];
    digits > 0 && head.len() >= 5 && head[head.len() - 5..].eq_ignore_ascii_case(b".part")
}

/// Whether the file holds the disc's bytes as they are: its header's magic is where the disc has it.
pub async fn is_plain_disc_image(disc_path: &str) -> Result<bool, NodeError> {
    let p = disc_path.to_owned();
    crate::save_import::blocking(move || is_plain_disc_image_sync(&p)).await
}

pub fn is_plain_disc_image_sync(disc_path: &str) -> Result<bool, NodeError> {
    use std::io::Read;
    if is_split_part(disc_path) {
        return Ok(false);
    }
    let mut file = std::fs::File::open(disc_path).map_err(|e| {
        // (libuv opens a folder; reading it fails.)
        if std::fs::metadata(disc_path).is_ok_and(|m| m.is_dir()) {
            NodeError::is_a_directory("read")
        } else {
            NodeError::from_io(&e, "open", disc_path)
        }
    })?;
    let mut header = [0u8; 0x20];
    let mut read = 0;
    while read < header.len() {
        match file.read(&mut header[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(e) => return Err(NodeError::from_io_call(&e, "read")),
        }
    }
    if read < header.len() {
        return Ok(false);
    }
    let word = |at: usize| u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
    Ok(word(0x18) == WII_DISC_MAGIC || word(0x1c) == GC_DISC_MAGIC)
}

/// The SHA-1 (hex) of the disc's contents: the file's for a plain image (`on_progress` follows it), else
/// DolphinTool's.
pub async fn disc_content_sha1_with_progress(tool_path: &str, disc_path: &str, on_progress: Option<ByteProgress>, exec: Option<ExecFn>) -> Result<String, NodeError> {
    if is_plain_disc_image(disc_path).await? {
        let progress: Option<Box<ppo_common::copy_file::ByteProgress<'_, NodeError>>> = on_progress.map(|p| {
            Box::new(move |done: u64, total: u64| {
                p(done as f64, total as f64);
                Ok(())
            }) as Box<ppo_common::copy_file::ByteProgress<'_, NodeError>>
        });
        return ppo_common::copy_file::hash_file_with_progress(disc_path, "sha1", progress, ppo_common::copy_file::HASH_CHUNK_SIZE).await;
    }
    disc_content_sha1(tool_path, disc_path, exec).await
}

/// The SHA-1 (hex) of the disc's contents, from DolphinTool (any format).
pub async fn disc_content_sha1(tool_path: &str, disc_path: &str, exec: Option<ExecFn>) -> Result<String, NodeError> {
    let exec = exec.unwrap_or_else(exec_tool_fn);
    let (tool, disc) = (tool_path.to_owned(), disc_path.to_owned());
    let out = with_scratch_user_folder(|user_dir| {
        let args = ["verify", "-u", &user_dir, "-i", &disc, "-a", "sha1"].iter().map(|s| (*s).to_owned()).collect();
        exec(tool, args, VERIFY_TIMEOUT_MS)
    })
    .await
    .map_err(from_dolphin)?;
    let hash = trim(&out).to_lowercase();
    if !(hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))) {
        return Err(NodeError::plain(format!("Could not check the disc: {}", slice(trim(&out), 0, Some(200)))));
    }
    Ok(hash)
}

/// `(toolPath, discPath, onProgress?) => GameData` (`readGameData`).
pub type ReadGameDataFn = Arc<dyn Fn(String, String, Option<ByteProgress>) -> BoxFuture<'static, Result<GameData, NodeError>> + Send + Sync>;
/// `(toolPath, discPath, onProgress?) => sha1` (`discContentSha1WithProgress`).
pub type ContentSha1Fn = Arc<dyn Fn(String, String, Option<ByteProgress>) -> BoxFuture<'static, Result<String, NodeError>> + Send + Sync>;

pub fn read_game_data_fn() -> ReadGameDataFn {
    Arc::new(|tool, disc, progress| Box::pin(async move { read_game_data(&tool, &disc, progress).await.map_err(from_dolphin) }))
}

pub fn disc_content_sha1_fn() -> ContentSha1Fn {
    Arc::new(|tool, disc, progress| Box::pin(async move { disc_content_sha1_with_progress(&tool, &disc, progress, None).await }))
}

/// A build's disc part, as rooms compare discs (docs/design/disc-images.md): a Wii disc's game data (NTSC-U
/// Brawl's Rev 1 and Rev 2 as one), else its contents' SHA-1; a WAD what its TMD says the machine runs.
pub async fn disc_identity(
    tool_path: &str,
    disc_path: &str,
    on_progress: Option<ByteProgress>,
    read: Option<ReadGameDataFn>,
    content_sha1: Option<ContentSha1Fn>,
) -> Result<String, NodeError> {
    if is_wad_path(disc_path) {
        return wad_identity(disc_path).await;
    }
    let read = read.unwrap_or_else(read_game_data_fn);
    let data = read(tool_path.to_owned(), disc_path.to_owned(), on_progress.clone()).await?;
    if let Some(game_data) = data.game_data.filter(|g| !g.is_empty()) {
        return Ok(if brawl_ntsc_u_game_data(&game_data).is_some() { BRAWL_NTSC_U_DISC.to_owned() } else { game_data });
    }
    let content_sha1 = content_sha1.unwrap_or_else(disc_content_sha1_fn);
    content_sha1(tool_path.to_owned(), disc_path.to_owned(), on_progress).await
}

/// A Brawl disc (any region or revision): mods for Brawl boot it through their launcher.
pub fn is_brawl_game_id(game_id: Option<&str>) -> bool {
    game_id.is_some_and(|g| !g.is_empty() && g.starts_with("RSB"))
}
