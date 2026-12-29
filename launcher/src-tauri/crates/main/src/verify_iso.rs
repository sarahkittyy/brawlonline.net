use crate::error::MainError;
use crate::node_stat::mtime_ms;
use ppo_common::copy_file::{hash_file_with_progress, HASH_CHUNK_SIZE};
use ppo_common::file_exists::file_exists;
use ppo_common::js::number_to_string;
use ppo_common::node_error::NodeError;
use ppo_common::preconditions::Preconditions;
use ppo_common::types::IsoValidity;
use ppo_dolphin_base::brawl_disc::BRAWL_NTSC_U_GAME_DATA;
use ppo_dolphin_base::game_data::{describe_game_data, disc_container, ByteProgress, GameData, GameDataFn};
use ppo_dolphin_base::js::{json_stringify_value_pretty, to_iso_string};
use serde_json::{Map, Value};
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IsoHashInfo {
    pub valid: IsoValidity,
    pub name: &'static str,
}

/// The Brawl discs we accept, by their game data (`DolphinTool gamedata`, docs/design/disc-images.md):
/// NTSC-U Super Smash Bros. Brawl, Rev 1 or Rev 2, in any format Dolphin reads (ISO, RVZ, WBFS,
/// WIA, GCZ, a scrubbed image or one converted back to an ISO), as long as every block of the game's
/// data checks out against Nintendo's hashes and the game partition is where the disc has it (it
/// sets the emulated loading times). Both revisions have identical game files; main.dol differs by
/// one word (the disc version the game expects), which has no gameplay effect. Every other disc is
/// rejected (no "unknown, use anyway" as in Slippi), because all players must run the same data
/// for rollback to stay in sync.
///
/// `ACCEPTED_GAME_DATA.get(gameData)`.
pub fn accepted_game_data(game_data: &str) -> Option<IsoHashInfo> {
    BRAWL_NTSC_U_GAME_DATA
        .iter()
        .find(|(hash, _)| *hash == game_data)
        .map(|(_, name)| IsoHashInfo { valid: IsoValidity::Valid, name })
}

/// The full dumps' MD5s: a plain ISO is checked by its MD5 when DolphinTool cannot run (missing,
/// blocked by an antivirus), as before game data was checked.
pub const ACCEPTED_ISO_MD5S: [(&str, IsoHashInfo); 2] = [
    ("d18726e6dfdc8bdbdad540b561051087", IsoHashInfo { valid: IsoValidity::Valid, name: "NTSC-U Rev 1" }),
    ("52ce7160ced2505ad5e397477d0ea4fe", IsoHashInfo { valid: IsoValidity::Valid, name: "NTSC-U Rev 2" }),
];

/// `ACCEPTED_ISO_MD5S.get(md5)`.
pub fn accepted_iso_md5(md5: &str) -> Option<IsoHashInfo> {
    ACCEPTED_ISO_MD5S.iter().find(|(hash, _)| *hash == md5).map(|(_, info)| *info)
}

/// Game ID of NTSC-U Brawl, at offset 0 of the disc header.
const BRAWL_GAME_ID: &str = "RSBE01";
/// Disc revisions we accept (header byte 7).
const ACCEPTED_REVISIONS: [u8; 2] = [1, 2];

/// The first bytes of the file: a plain image's disc header (the game ID, the disc number and the
/// revision), or a compressed image's own header.
async fn read_iso_header(iso_path: &str) -> Result<Vec<u8>, NodeError> {
    let path = iso_path.to_owned();
    tokio::task::spawn_blocking(move || {
        // libuv opens with FILE_FLAG_BACKUP_SEMANTICS, so a folder opens and its read fails
        // (Windows' ERROR_INVALID_FUNCTION, EISDIR): `EISDIR: illegal operation on a directory,
        // read`, with no path (tests/golden/verify_iso_unreadable.json).
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        }
        let mut file = options.open(&path).map_err(|err| NodeError::from_io(&err, "open", &path))?;
        let mut header = [0u8; 8];
        let mut read = 0;
        while read < header.len() {
            match file.read(&mut header[read..]) {
                Ok(0) => break,
                Ok(n) => read += n,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(err) => return Err(NodeError::from_io_call(&err, "read")),
            }
        }
        Ok(header[..read].to_vec())
    })
    .await
    .expect("reading the header does not panic")
}

fn is_accepted_header(header: &[u8]) -> bool {
    header.len() == 8 && &header[..6] == BRAWL_GAME_ID.as_bytes() && ACCEPTED_REVISIONS.contains(&header[7])
}

/// The header for a log line: its bytes, the game ID as text and the revision.
pub fn describe_header(header: &[u8]) -> String {
    let hex = header.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ");
    let id: String =
        header.iter().take(6).map(|&b| if (0x20..0x7f).contains(&b) { b as char } else { '.' }).collect();
    let revision = if header.len() == 8 { format!(", revision {}", header[7]) } else { String::new() };
    format!("[{hex}] (game ID \"{id}\"{revision})")
}

/// Fast check of a plain image's disc header, so other games fail without reading 8 GB.
pub async fn check_iso_header(iso_path: &str) -> Result<bool, MainError> {
    Ok(is_accepted_header(&read_iso_header(iso_path).await?))
}

pub fn md5_to_validity(md5: &str) -> IsoValidity {
    accepted_iso_md5(&md5.to_lowercase()).map_or(IsoValidity::Invalid, |info| info.valid)
}

/// A check's result with what it saw, for the log: a rejected image says why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsoCheck {
    pub valid: IsoValidity,
    pub detail: String,
}

/// Whether a disc's game data is an accepted Brawl disc's, with the reason for the log.
pub fn judge_game_data(data: &GameData) -> IsoCheck {
    let accepted = data.game_data.as_deref().filter(|g| !g.is_empty()).and_then(accepted_game_data);
    let detail = describe_game_data(data);
    match accepted {
        Some(accepted) => IsoCheck { valid: accepted.valid, detail: format!("{detail} ({})", accepted.name) },
        None => IsoCheck { valid: IsoValidity::Invalid, detail: format!("{detail}: not an accepted Brawl disc") },
    }
}

/// `onProgress` gets the bytes read (8.5 GB, ~25 s); it is not called when a plain image's header
/// already shows another game. `gameData` reads the disc with DolphinTool: without it (or when it
/// fails on a plain image), a plain image is checked by its MD5 and anything else is rejected.
pub async fn verify_iso_detailed(
    iso_path: &str,
    on_progress: Option<ByteProgress>,
    game_data: Option<GameDataFn>,
) -> Result<IsoCheck, MainError> {
    let exists = file_exists(iso_path).await;
    Preconditions::check_state(exists, format!("Error verifying ISO: File {iso_path} does not exist"))?;
    let size = ppo_common::fs_stat::metadata_async(iso_path).await.map_err(|err| NodeError::from_io(&err, "stat", &fs_error_path(iso_path)))?.len();

    let header = read_iso_header(iso_path).await?;
    let container = disc_container(&header);
    if container.is_none() && !is_accepted_header(&header) {
        return Ok(IsoCheck {
            valid: IsoValidity::Invalid,
            detail: format!(
                "{size} bytes, header {} is not {BRAWL_GAME_ID} revision 1 or 2",
                describe_header(&header)
            ),
        });
    }

    let format = container.unwrap_or("plain image");
    let mut tool_error = String::new();
    if let Some(game_data) = game_data {
        match game_data(iso_path.to_owned(), on_progress.clone()).await {
            Ok(data) => {
                let judged = judge_game_data(&data);
                return Ok(IsoCheck { valid: judged.valid, detail: format!("{size} bytes, {format}, {}", judged.detail) });
            }
            Err(err) => {
                if container.is_some() {
                    return Err(err.into());
                }
                tool_error = format!("; DolphinTool failed ({}), MD5 instead", err.message);
            }
        }
    } else if container.is_some() {
        return Ok(IsoCheck {
            valid: IsoValidity::Invalid,
            detail: format!("{size} bytes, {format}: DolphinTool is needed to read it"),
        });
    }

    let hashed = Arc::new(AtomicU64::new(0));
    let md5 = {
        let hashed = hashed.clone();
        let report = move |done: u64, total: u64| -> Result<(), NodeError> {
            hashed.store(done, Ordering::Relaxed);
            if let Some(on_progress) = &on_progress {
                on_progress(done as f64, total as f64);
            }
            Ok(())
        };
        hash_file_with_progress::<NodeError>(iso_path, "md5", Some(Box::new(report)), HASH_CHUNK_SIZE).await
    };
    let hashed = hashed.load(Ordering::Relaxed);
    let md5 = match md5 {
        Ok(md5) => md5,
        Err(err) => {
            return Err(MainError {
                // (`${err}` of an Error is "Error: " and its message.)
                message: format!("Error reading ISO file {iso_path} after {hashed} of {size} bytes: Error: {}", err.message),
                code: (!err.code.is_empty()).then(|| err.code.clone()),
            });
        }
    };
    let accepted = accepted_iso_md5(&md5);
    let read = if hashed == size { format!("{size} bytes") } else { format!("read {hashed} of {size} bytes") };
    Ok(match accepted {
        Some(accepted) => {
            IsoCheck { valid: accepted.valid, detail: format!("{read}, MD5 {md5} ({}){tool_error}", accepted.name) }
        }
        None => IsoCheck {
            valid: IsoValidity::Invalid,
            detail: format!(
                "{read}, header {}, MD5 {md5} is not an accepted image{tool_error}",
                describe_header(&header)
            ),
        },
    })
}

pub async fn verify_iso(
    iso_path: &str,
    on_progress: Option<ByteProgress>,
    game_data: Option<GameDataFn>,
) -> Result<IsoValidity, MainError> {
    Ok(verify_iso_detailed(iso_path, on_progress, game_data).await?.valid)
}

/// 2 since images are checked by their game data: an older entry (an RVZ refused by its name, a
/// scrubbed image refused by its MD5) is checked again. 3 since the DolphinTool that reads a WBFS
/// without Brawl's Masterpieces partitions (USB Loader GX, bug report #110): a rejection from
/// before is checked again, an accepted v2 image stays accepted. 4 since the DolphinTool that sees
/// an image cut short (bug report #975): an accepted plain image smaller than the disc is checked
/// again, every other v3 result stays, so no one with a whole image waits for a second check. 5 since
/// the DolphinTool that accepts a dump of only Brawl's first layer, which lacks only movies (bug report
/// #1120): a plain image smaller than the disc that v4 refused is checked again.
const CACHE_VERSION: f64 = 5.0;

/// The size of a dual-layer Wii disc, which Brawl is: a whole plain image (`DL_DVD_SIZE` in DiscIO).
const WHOLE_DISC_BYTES: f64 = 8_511_160_320.0;

/// Whether an entry may be of an image cut short: a plain image smaller than the disc (a compressed
/// one says its disc's size, and its missing data failed the check).
fn may_be_cut_short(entry: &Map<String, Value>) -> bool {
    let plain = entry.get("detail").and_then(Value::as_str).is_some_and(|detail| detail.contains(" bytes, plain image, "));
    plain && entry.get("size").and_then(Value::as_f64).is_some_and(|size| size < WHOLE_DISC_BYTES)
}

fn validity_of(value: Option<&Value>) -> Option<IsoValidity> {
    match value?.as_str()? {
        "VALID" => Some(IsoValidity::Valid),
        "UNKNOWN" => Some(IsoValidity::Unknown),
        "INVALID" => Some(IsoValidity::Invalid),
        "UNVALIDATED" => Some(IsoValidity::Unvalidated),
        _ => None,
    }
}

/// Whether a kept result still stands under this version's check (see [`CACHE_VERSION`]).
fn is_current(entry: &Map<String, Value>) -> bool {
    let v = entry.get("v").and_then(Value::as_f64);
    let accepted = entry.get("valid").and_then(Value::as_str) == Some("VALID");
    v == Some(CACHE_VERSION)
        || (v == Some(4.0) && (accepted || !may_be_cut_short(entry)))
        || (v == Some(3.0) && !may_be_cut_short(entry))
        || (v == Some(2.0) && accepted && !may_be_cut_short(entry))
}

/// `${value}` of a value read from JSON.
fn template_text(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        // Array.prototype.join: null is "".
        Value::Array(items) => {
            items.iter().map(|v| if v.is_null() { String::new() } else { template_text(v) }).collect::<Vec<_>>().join(",")
        }
        Value::Object(_) => "[object Object]".into(),
    }
}

/// `value ?? fallback`.
fn or_else<'a>(value: Option<&'a Value>) -> Option<&'a Value> {
    value.filter(|v| !v.is_null())
}

/// Whether a key is an array index to JavaScript ("0", "17", not "01"): such keys of an object come
/// first, in number order, whatever order they were written in.
fn array_index(key: &str) -> Option<u32> {
    if key.is_empty() || (key.len() > 1 && key.starts_with('0')) || !key.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    key.parse::<u32>().ok().filter(|n| *n != u32::MAX)
}

/// The value with every object's keys in the order `Object.keys` has them after `JSON.parse`.
fn in_javascript_key_order(value: Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.into_iter().map(in_javascript_key_order).collect()),
        Value::Object(map) => {
            let mut indices: Vec<(u32, String, Value)> = Vec::new();
            let mut rest: Vec<(String, Value)> = Vec::new();
            for (key, item) in map {
                let item = in_javascript_key_order(item);
                match array_index(&key) {
                    Some(index) => indices.push((index, key, item)),
                    None => rest.push((key, item)),
                }
            }
            indices.sort_by_key(|(index, _, _)| *index);
            Value::Object(indices.into_iter().map(|(_, key, item)| (key, item)).chain(rest).collect())
        }
        other => other,
    }
}

/// What `typeof value` and `${value}` give in V8's "Cannot create property" message.
fn primitive_for_message(value: &Value) -> (&'static str, String) {
    match value {
        Value::Bool(b) => ("boolean", b.to_string()),
        Value::Number(_) => ("number", template_text(value)),
        _ => ("string", template_text(value)),
    }
}

/// [`verify_iso_cached`]'s answer: an [`IsoCheck`] and whether it came from the cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedIsoCheck {
    pub valid: IsoValidity,
    pub detail: String,
    pub cached: bool,
}

/// `verifyIsoDetailed` with a small on-disk cache keyed by path, size and modification
/// time: reading an 8.5 GB Brawl image takes a while, and the launcher checks the
/// ISO on every start. A cached result says so in its detail.
pub async fn verify_iso_cached(
    iso_path: &str,
    cache_file: &str,
    on_progress: Option<ByteProgress>,
    game_data: Option<GameDataFn>,
) -> Result<CachedIsoCheck, MainError> {
    verify_iso_cached_at(iso_path, cache_file, on_progress, game_data, ppo_dolphin_base::js::date_now).await
}

/// The path an `fs` error names: on Windows Node names the resolved path (`path.toNamespacedPath`
/// resolves it, so a relative path gets the current folder and `/` becomes `\`), elsewhere it as given.
fn fs_error_path(path: &str) -> String {
    if cfg!(windows) {
        ppo_common::node_path::resolve(&[path])
    } else {
        path.to_string()
    }
}

/// [`verify_iso_cached`] with the clock (`Date.now()`) given, for tests.
pub async fn verify_iso_cached_at(
    iso_path: &str,
    cache_file: &str,
    on_progress: Option<ByteProgress>,
    game_data: Option<GameDataFn>,
    now: impl Fn() -> i64,
) -> Result<CachedIsoCheck, MainError> {
    let stat = ppo_common::fs_stat::metadata_async(iso_path).await.map_err(|err| NodeError::from_io(&err, "stat", &fs_error_path(iso_path)))?;
    let size = stat.len() as f64;
    let mtime = mtime_ms(&stat);
    // (A file that cannot be read or is not JSON: an empty cache.)
    let mut cache: Value = match tokio::fs::read(cache_file).await {
        Ok(bytes) => {
            // (readFile(..., "utf8") keeps a byte order mark, which JSON.parse refuses, as serde_json does.)
            let text = String::from_utf8_lossy(&bytes);
            serde_json::from_str(&text).map(in_javascript_key_order).unwrap_or_else(|_| Value::Object(Map::new()))
        }
        Err(_) => Value::Object(Map::new()),
    };
    // `cache[isoPath]`: of an object its entry; `null` has no properties to read.
    let hit = match &cache {
        Value::Null => {
            return Err(MainError::new(format!("Cannot read properties of null (reading '{iso_path}')")));
        }
        Value::Object(map) => map.get(iso_path).and_then(Value::as_object),
        _ => None,
    };
    if let Some(hit) = hit {
        if is_current(hit)
            && hit.get("size").and_then(Value::as_f64) == Some(size)
            && hit.get("mtimeMs").and_then(Value::as_f64) == Some(mtime)
        {
            // (An entry whose `valid` is none of IsoValidity's values is checked again.)
            if let Some(valid) = validity_of(hit.get("valid")) {
                let checked_at = or_else(hit.get("checkedAt")).map_or("result".to_string(), template_text);
                let detail = match or_else(hit.get("detail")) {
                    Some(detail) => template_text(detail),
                    None => format!("{} bytes", number_to_string(size)),
                };
                return Ok(CachedIsoCheck { valid, detail: format!("cached {checked_at}: {detail}"), cached: true });
            }
        }
    }
    let result = verify_iso_detailed(iso_path, on_progress, game_data).await?;
    let mut entry = Map::new();
    entry.insert("v".into(), Value::from(CACHE_VERSION));
    entry.insert("size".into(), Value::from(size));
    entry.insert("mtimeMs".into(), Value::from(mtime));
    entry.insert("valid".into(), Value::from(result.valid.as_str()));
    entry.insert("detail".into(), Value::from(result.detail.clone()));
    entry.insert("checkedAt".into(), Value::from(to_iso_string(now())));
    match &mut cache {
        Value::Object(map) => {
            // (An existing key keeps its place; a new one goes last, or among the index keys if it is one.)
            map.insert(iso_path.to_owned(), Value::Object(entry));
            if array_index(iso_path).is_some() {
                cache = in_javascript_key_order(std::mem::take(&mut cache));
            }
        }
        // A property set on an array is not written by JSON.stringify.
        Value::Array(_) => {}
        // Strict mode: a property cannot be set on a number, a text or a boolean.
        other => {
            let (kind, text) = primitive_for_message(other);
            return Err(MainError::new(format!("Cannot create property '{iso_path}' on {kind} '{text}'")));
        }
    }
    // The cache is an optimisation only: a failed write is ignored.
    let _ = tokio::fs::write(cache_file, json_stringify_value_pretty(&cache, 2)).await;
    Ok(CachedIsoCheck { valid: result.valid, detail: result.detail, cached: false })
}
