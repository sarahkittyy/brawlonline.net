//! launcher/src/dolphin/game_data.ts
//!
//! What a disc gives the game, whatever file holds it (docs/design/disc-images.md), from
//! `DolphinTool gamedata`: a Wii disc's game partition, where it starts on the disc and its TMD,
//! once every block the game can read has checked out against the partition's hashes. An ISO, an
//! RVZ, a WBFS, a scrubbed image and an image converted back to an ISO of one disc have the same
//! `gameData`; a disc whose game data was changed, lost or moved has another or none. A GameCube
//! disc has no hashes to check: its `gameData` is null.

use crate::dolphin_tool::{hidden_command, with_scratch_user_folder};
use crate::error::{DolphinError, DolphinResult};
use crate::js::{js_trim, number_to_string, number_to_string_hex, string_to_number, JsNumber};
use crate::node_path;
use crate::spawn_refused::SpawnFailure;
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncReadExt;

// (In brawl_disc.rs, which the page's side uses too.)
pub use crate::brawl_disc::{BRAWL_NTSC_U_DISC, BRAWL_NTSC_U_GAME_DATA};

/// A dual-layer disc in a slow format on a USB hard drive.
const GAME_DATA_TIMEOUT_MS: u64 = 30 * 60_000;

/// Where a retail Wii disc's game partition starts. Anywhere else, the emulated loading times differ.
pub const WII_DATA_PARTITION_OFFSET: u64 = 0xf800000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiscPlatform {
    Wii,
    Gamecube,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameData {
    pub game_id: String,
    pub revision: JsNumber,
    pub platform: DiscPlatform,
    /// The game partition's offset on the disc (Wii).
    pub data_offset: Option<JsNumber>,
    /// SHA-1 of the game partition's TMD (Wii).
    pub tmd_sha1: Option<String>,
    /// Whether the partition's H3 table matches its TMD (Wii).
    pub h3_ok: bool,
    /// Blocks of the game partition the game reads whose hashes fail (Wii; null if none were checked).
    pub used_block_errors: Option<JsNumber>,
    /// Blocks the game never reads whose hashes fail: a scrubbed image or a WBFS has thousands.
    pub unused_block_errors: Option<JsNumber>,
    /// The disc's game data (40 hex digits), or null when it did not check out (or for a GameCube disc).
    pub game_data: Option<String>,
}

/// utils/copy_file.ts `ByteProgress`: `(done, total)`.
pub type ByteProgress = Arc<dyn Fn(f64, f64) + Send + Sync>;

/// `(discPath, onProgress?)`.
pub type GameDataFn = Arc<dyn Fn(String, Option<ByteProgress>) -> BoxFuture<'static, DolphinResult<GameData>> + Send + Sync>;

fn num(v: Option<&Value>) -> Option<JsNumber> {
    v.and_then(Value::as_f64).filter(|x| x.is_finite()).map(JsNumber)
}

fn hex40(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
        .map(str::to_string)
}

fn not_a_disc() -> DolphinError {
    DolphinError::new("This file is not a GameCube or Wii disc image Dolphin can read.")
}

/// Parses `DolphinTool gamedata`'s JSON.
pub fn parse_game_data(text: &str) -> DolphinResult<GameData> {
    let json: Value = serde_json::from_str(text).map_err(|_| not_a_disc())?;
    let o = |key: &str| json.as_object().and_then(|o| o.get(key));
    let game_id = o("game_id").and_then(Value::as_str).unwrap_or("");
    // /^[A-Z0-9]{4,6}$/
    if !((4..=6).contains(&game_id.len()) && game_id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())) {
        return Err(not_a_disc());
    }
    Ok(GameData {
        game_id: game_id.to_string(),
        revision: num(o("revision")).unwrap_or(JsNumber(0.0)),
        platform: if o("platform").and_then(Value::as_str) == Some("wii") { DiscPlatform::Wii } else { DiscPlatform::Gamecube },
        data_offset: num(o("data_offset")),
        tmd_sha1: hex40(o("tmd_sha1")),
        h3_ok: o("h3_ok") == Some(&Value::Bool(true)),
        used_block_errors: num(o("used_block_errors")),
        unused_block_errors: num(o("unused_block_errors")),
        game_data: hex40(o("game_data")),
    })
}

/// `parseToolProgress`'s answer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolProgress {
    pub done: f64,
    pub total: f64,
}

/// Parses DolphinTool's "progress <done> <total>" lines (stderr).
pub fn parse_tool_progress(line: &str) -> Option<ToolProgress> {
    // /^progress (\d+) (\d+)$/ on line.trim()
    let rest = js_trim(line).strip_prefix("progress ")?;
    let (done, total) = rest.split_once(' ')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (digits(done) && digits(total)).then(|| ToolProgress { done: string_to_number(done), total: string_to_number(total) })
}

/// Why a disc's game data did not check out, for the log ("" when it did).
pub fn describe_game_data_problem(d: &GameData) -> String {
    if d.game_data.as_deref().is_some_and(|g| !g.is_empty()) {
        return String::new();
    }
    if d.platform != DiscPlatform::Wii {
        return "a GameCube disc has no hashes to check".to_string();
    }
    if !d.h3_ok {
        return "the game partition's hash table does not match its TMD".to_string();
    }
    match d.used_block_errors {
        None => "the game partition could not be read".to_string(),
        Some(errors) => {
            format!("{} blocks of the game's data fail their hash check (damaged or modified)", number_to_string(errors.0))
        }
    }
}

/// One line for the log: what the disc is and how its check went.
pub fn describe_game_data(d: &GameData) -> String {
    let mut parts = vec![format!("game ID {}", d.game_id), format!("revision {}", number_to_string(d.revision.0))];
    if let Some(data_offset) = d.data_offset {
        parts.push(format!("game partition at 0x{}", number_to_string_hex(data_offset.0)));
    }
    parts.push(match d.game_data.as_deref().filter(|g| !g.is_empty()) {
        Some(game_data) => format!("game data {game_data}"),
        None => format!("no game data ({})", describe_game_data_problem(d)),
    });
    // (`if (d.unusedBlockErrors)`: not for 0.)
    if let Some(unused) = d.unused_block_errors.filter(|n| n.0 != 0.0 && !n.0.is_nan()) {
        parts.push(format!("{} unused blocks scrubbed", number_to_string(unused.0)));
    }
    parts.join(", ")
}

/// Runs `DolphinTool gamedata` on any disc image Dolphin reads, reporting the bytes read.
pub async fn read_game_data(tool_path: &str, disc_path: &str, on_progress: Option<ByteProgress>) -> DolphinResult<GameData> {
    with_scratch_user_folder(|user_dir| run_game_data(tool_path, disc_path, user_dir, on_progress)).await
}

/// `/\r?\n/`: the next line's end in `text` and where the following line starts.
fn line_end(text: &str) -> Option<(usize, usize)> {
    let at = text.find('\n')?;
    Some((if at > 0 && text.as_bytes()[at - 1] == b'\r' { at - 1 } else { at }, at + 1))
}

async fn run_game_data(tool_path: &str, disc_path: &str, user_dir: String, on_progress: Option<ByteProgress>) -> DolphinResult<GameData> {
    let args: Vec<String> = ["gamedata", "-u", &user_dir, "-i", disc_path, "-p"].iter().map(|s| s.to_string()).collect();
    let mut command = hidden_command(tool_path, &args);
    command.stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = command.spawn().map_err(|err| {
        let failure = SpawnFailure::from_io(&err, tool_path);
        DolphinError { message: failure.message, code: Some(crate::node_errors::node_error_code(&err)) }
    })?;
    let mut stdout_pipe = child.stdout.take().expect("a piped stdout");
    let mut stderr_pipe = child.stderr.take().expect("a piped stderr");
    let run = async {
        let read_out = async {
            let mut out = Vec::new();
            let _ = stdout_pipe.read_to_end(&mut out).await;
            String::from_utf8_lossy(&out).into_owned()
        };
        let read_err = async {
            let mut err = String::new();
            let mut pending = String::new();
            let mut chunk = [0u8; 8 * 1024];
            loop {
                let n = match stderr_pipe.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                pending.push_str(&String::from_utf8_lossy(&chunk[..n]));
                while let Some((end, next)) = line_end(&pending) {
                    let line = pending[..end].to_string();
                    pending.drain(..next);
                    match parse_tool_progress(&line) {
                        Some(p) => {
                            if let Some(on_progress) = &on_progress {
                                on_progress(p.done, p.total);
                            }
                        }
                        None => {
                            let trimmed = js_trim(&line);
                            if !trimmed.is_empty() {
                                err.push_str(trimmed);
                                err.push('\n');
                            }
                        }
                    }
                }
            }
            err
        };
        let (out, err) = tokio::join!(read_out, read_err);
        (out, err, child.wait().await)
    };
    let Ok((out, err, status)) = tokio::time::timeout(Duration::from_millis(GAME_DATA_TIMEOUT_MS), run).await else {
        // (The child is ended as this returns: `kill_on_drop`.)
        return Err(DolphinError::new("Checking the disc took too long."));
    };
    let code = status.ok().and_then(|status| status.code());
    if code != Some(0) {
        let exit = match code {
            Some(code) => format!("exit code {code}"),
            None => "exit code null".to_string(),
        };
        let detail = [js_trim(&err), js_trim(&out)].into_iter().find(|s| !s.is_empty()).map(str::to_string).unwrap_or(exit);
        // `detail.slice(0, 200)`: UTF-16 units.
        let units: Vec<u16> = detail.encode_utf16().take(200).collect();
        return Err(DolphinError::new(format!(
            "{}: could not read the disc: {}",
            node_path::basename(tool_path),
            String::from_utf16_lossy(&units)
        )));
    }
    parse_game_data(js_trim(&out))
}

/// The container a disc image file starts with (Dolphin's DiscIO blob formats), or `None` for a plain
/// image (the disc's own bytes, an ISO or GCM, starting with the game ID).
pub fn disc_container(header: &[u8]) -> Option<&'static str> {
    if header.len() < 4 {
        return None;
    }
    match &header[..4] {
        b"WBFS" => return Some("WBFS"),
        b"RVZ\x01" => return Some("RVZ"),
        b"WIA\x01" => return Some("WIA"),
        b"CISO" => return Some("CISO"),
        b"EGGS" => return Some("NFS"),
        _ => {}
    }
    let first = [header[0], header[1], header[2], header[3]];
    if u32::from_le_bytes(first) == 0xb10bc001 {
        return Some("GCZ");
    }
    if u32::from_be_bytes(first) == 0xae0f38a2 {
        return Some("TGC");
    }
    None
}
