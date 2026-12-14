//! sd_card_in_place.ts: a downloaded game's one SD card, made ready in place: our plugin and the
//! game's online files (a mod's netplay fixes) are written into the card itself, and the card's own
//! files they replace are kept beside it, a few KB, so the card can be put back as it came (Other
//! Games' Play offline). No copy of the card: a mod's card is 8 GB.
//!
//! Beside `<card>` (`games/<id>/sd.raw`): `<card>.online/state.json` (what is written, what was
//! there) and `<card>.online/originals/<n>.bin` (the card's own files). A new card put in the
//! card's place (an update) makes them stale: `forget_card_in_place` then, by whoever put it there.
//! And a file is only ever put back when the card still has what we wrote there, so a stale record
//! never writes an older release's file into a newer card.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::{ErrorKind, InstallError, InstallResult};
use crate::fsx::{self, blocking};
use crate::sd_card::{prune_game_replays, sd_card_error, sd_card_in_use_error, sha256, PruneOptions, PruneSizes, SdFile, SdFileHash};
use crate::{clock, BoxFuture};
use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_dolphin_base::node_path;
use serde_json::{json, Map, Value};
use std::future::Future;

const STATE_DIR_SUFFIX: &str = ".online";
const STATE_NAME: &str = "state.json";
const ORIGINALS: &str = "originals";

/// One of the card's own files we wrote over: where its bytes are kept (`None`: the card had no such file).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Original {
    pub sd_path: String,
    pub file: Option<String>,
}

/// `state.json` as its reader sees it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InPlaceState {
    pub version: u32,
    /// What the card has of ours now, each with the SHA-256 written.
    pub written: Vec<SdFileHash>,
    pub originals: Vec<Original>,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InPlaceAction {
    Written,
    Restored,
    Unchanged,
}

impl InPlaceAction {
    /// The TypeScript's text.
    pub fn as_str(self) -> &'static str {
        match self {
            InPlaceAction::Written => "written",
            InPlaceAction::Restored => "restored",
            InPlaceAction::Unchanged => "unchanged",
        }
    }
}

/// `prune?: { lowFreeBytes, targetFreeBytes } | false`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum InPlacePrune {
    /// Not given: pruned with `prune_game_replays`' own sizes.
    #[default]
    Default,
    Sizes(PruneSizes),
    /// `false`.
    Off,
}

pub struct InPlaceOptions<'a> {
    /// The game's card (`games/<id>/sd.raw`).
    pub image: &'a str,
    /// What the card must have of ours: the plugin and the game's online files. Empty: the card as it came.
    pub files: &'a [SdFile],
    /// Another of our engines has the card open: nothing is written, and a card that needs a change is refused.
    pub in_use: bool,
    pub log: Option<&'a (dyn Fn(String) + Send + Sync)>,
    /// P+'s replays pruned on a nearly full card (`prune_game_replays`); tests set the sizes.
    pub prune: InPlacePrune,
}

impl<'a> InPlaceOptions<'a> {
    pub fn new(image: &'a str, files: &'a [SdFile]) -> Self {
        Self { image, files, in_use: false, log: None, prune: InPlacePrune::Default }
    }
}

/// `{ image, action }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InPlaceResult {
    pub image: String,
    pub action: InPlaceAction,
}

/// How long a card another program holds without sharing it (Windows) is waited for, and how often it is tried.
pub const CARD_BUSY_WAIT_MS: f64 = 30_000.0;
const CARD_BUSY_RETRY_MS: f64 = 500.0;

/// `{ waitMs, retryMs, log }` of [`wait_for_card`].
#[derive(Default, Clone, Copy)]
pub struct WaitForCard<'a> {
    pub wait_ms: Option<f64>,
    pub retry_ms: Option<f64>,
    pub log: Option<&'a (dyn Fn(String) + Send + Sync)>,
}

/// `await (await fs.promises.open(image, "r")).close()`.
fn open_for_reading(image: &str) -> BoxFuture<'static, InstallResult<()>> {
    let image = image.to_owned();
    Box::pin(async move {
        match tokio::fs::File::open(&image).await {
            Ok(_) => Ok(()),
            Err(err) => Err(InstallError::io(&err, "open", &image)),
        }
    })
}

/// Resolves once `image` can be opened. Windows: a program that opened it without sharing (an
/// antivirus reading a card the moment its download finished; bug report #670, EBUSY 2 s after
/// REX's 8 GB card was written) keeps every other open out for a while; it is tried again until
/// `wait_ms` has gone by, then the last error is returned.
pub async fn wait_for_card(image: &str, opts: WaitForCard<'_>) -> InstallResult<()> {
    wait_for_card_using(image, opts, &open_for_reading).await
}

/// [`wait_for_card`] with the open given (the tests' `vi.spyOn(fs.promises, "open")`).
pub async fn wait_for_card_using(
    image: &str,
    opts: WaitForCard<'_>,
    open: &(dyn Fn(&str) -> BoxFuture<'static, InstallResult<()>> + Send + Sync),
) -> InstallResult<()> {
    let wait_ms = opts.wait_ms.unwrap_or(CARD_BUSY_WAIT_MS);
    let retry_ms = opts.retry_ms.unwrap_or(CARD_BUSY_RETRY_MS);
    let started = clock::date_now();
    let mut said = false;
    loop {
        match open(image).await {
            Ok(()) => {
                if said {
                    if let Some(log) = opts.log {
                        log(format!(
                            "{image} could be opened after {} ms",
                            ppo_common::js::number_to_string(clock::date_now() - started)
                        ));
                    }
                }
                return Ok(());
            }
            Err(err) => {
                let code = err.code().to_owned();
                if code != "EBUSY" || clock::date_now() - started >= wait_ms {
                    return Err(err);
                }
                if !said {
                    said = true;
                    if let Some(log) = opts.log {
                        log(format!("{image} is open in another program ({code}): waiting for it"));
                    }
                }
                tokio::time::sleep(ppo_common::js::timeout_duration(retry_ms)).await;
            }
        }
    }
}

/// `<card>.online`, the folder beside the card.
pub fn in_place_state_dir(image: &str) -> String {
    format!("{image}{STATE_DIR_SUFFIX}")
}

fn key(sd_path: &str) -> String {
    sd_path.to_lowercase()
}

/// `key(value.sdPath)` of an entry of the record: the path, or JavaScript's TypeError for an entry without one.
fn sd_path_of(entry: &Value) -> InstallResult<&str> {
    entry
        .get("sdPath")
        .and_then(Value::as_str)
        .ok_or_else(|| InstallError::of(ErrorKind::Type, "Cannot read properties of undefined (reading 'toLowerCase')"))
}

/// The record as the file has it (what this version does not know stays, in its place).
struct State(Map<String, Value>);

impl State {
    fn new() -> State {
        let Value::Object(map) = json!({ "version": 1, "written": [], "originals": [], "updatedAt": "" }) else { unreachable!() };
        State(map)
    }

    fn list(&self, name: &str) -> &[Value] {
        self.0.get(name).and_then(Value::as_array).map_or(&[], Vec::as_slice)
    }

    fn written(&self) -> &[Value] {
        self.list("written")
    }

    fn originals(&self) -> &[Value] {
        self.list("originals")
    }

    fn set_written(&mut self, written: Vec<Value>) {
        self.0.insert("written".into(), Value::Array(written));
    }

    fn set_originals(&mut self, originals: Vec<Value>) {
        self.0.insert("originals".into(), Value::Array(originals));
    }

    fn push_original(&mut self, original: Value) {
        if let Some(Value::Array(list)) = self.0.get_mut("originals") {
            list.push(original);
        }
    }
}

async fn read_state(image: &str) -> Option<State> {
    let file = node_path::join(&[&in_place_state_dir(image), STATE_NAME]);
    match fsx::read_json(&file).await? {
        Value::Object(v)
            if matches!(v.get("version"), Some(Value::Number(n)) if n.as_f64() == Some(1.0))
                && v.get("written").is_some_and(Value::is_array)
                && v.get("originals").is_some_and(Value::is_array) =>
        {
            Some(State(v))
        }
        _ => None,
    }
}

/// The record beside the card, or `None` (also for one whose entries are not `{ sdPath, sha256 }`
/// and `{ sdPath, file }`, which the original hands out as they are).
pub async fn read_in_place_state(image: &str) -> Option<InPlaceState> {
    serde_json::from_value(Value::Object(read_state(image).await?.0)).ok()
}

async fn write_state(image: &str, state: &State) -> InstallResult<()> {
    let dir = in_place_state_dir(image);
    fsx::mkdir_p(&dir).await?;
    let file = node_path::join(&[&dir, STATE_NAME]);
    let tmp = format!("{file}.tmp");
    let mut next = state.0.clone();
    next.insert("updatedAt".into(), json!(clock::iso_now()));
    fsx::write_file_synced(&tmp, format!("{}\n", fsx::json_pretty(&Value::Object(next))).as_bytes()).await?;
    fsx::rename(&tmp, &file).await
}

/// A new card is in the card's place (an update, a download): what we knew of the one before goes.
pub async fn forget_card_in_place(image: &str) -> InstallResult<()> {
    fsx::rm_rf(&in_place_state_dir(image)).await
}

/// Keeps the card's own file at `sd_path` (its bytes, or that it has none) before we write over it.
async fn keep_original(image: &str, state: &mut State, sd_path: &str, data: Option<&[u8]>) -> InstallResult<()> {
    let mut file = None;
    if let Some(data) = data {
        let dir = node_path::join(&[&in_place_state_dir(image), ORIGINALS]);
        fsx::mkdir_p(&dir).await?;
        let used: Vec<&str> = state.originals().iter().filter_map(|o| o.get("file").and_then(Value::as_str)).collect();
        let mut n = 0u32;
        while used.contains(&format!("{n}.bin").as_str()) {
            n += 1;
        }
        let name = format!("{n}.bin");
        fsx::write_file_synced(&node_path::join(&[&dir, &name]), data).await?;
        file = Some(name);
    }
    state.push_original(json!({ "sdPath": sd_path, "file": file }));
    Ok(())
}

/// `original.file ? readFile(...) : null`.
async fn read_original(image: &str, original: &Value) -> InstallResult<Option<Vec<u8>>> {
    match original.get("file") {
        Some(Value::String(file)) if !file.is_empty() => {
            Ok(Some(fsx::read_file(&node_path::join(&[&in_place_state_dir(image), ORIGINALS, file])).await?))
        }
        _ => Ok(None),
    }
}

/// The file at `sd_path` on the card, or `None`.
fn read_card_file(fat: &mut FatImage, sd_path: &str) -> InstallResult<Option<Vec<u8>>> {
    match fat.stat(sd_path)? {
        Some(entry) if !entry.is_directory => Ok(Some(fat.read_file(sd_path)?)),
        _ => Ok(None),
    }
}

/// A write (`Some`) or a delete (`None`) on the card.
#[derive(Clone)]
struct Change {
    sd_path: String,
    data: Option<Vec<u8>>,
}

/// Writes (`data`) and deletes (`None`) files on the card in one go, then checks it: the FAT check
/// finds nothing new and every file reads back as written through the other reader.
async fn apply_to_card(image: &str, changes: Vec<Change>) -> InstallResult<()> {
    let image = image.to_owned();
    blocking(move || {
        let mut vol = Fat32Volume::open_with(&image, true)?;
        let work = (|| -> InstallResult<(Vec<String>, Vec<String>)> {
            let before = vol.check();
            for c in &changes {
                match &c.data {
                    Some(data) => vol.write_file(&c.sd_path, data)?,
                    None => {
                        vol.delete(&c.sd_path)?;
                    }
                }
            }
            vol.flush()?;
            Ok((before, vol.check()))
        })();
        let closed = vol.close();
        let (before, after) = work?;
        closed?;
        let added: Vec<String> = after.into_iter().filter(|p| !before.contains(p)).collect();
        if !added.is_empty() {
            return Err(sd_card_error(format!(
                "FAT check failed after writing {image}: {}",
                added.iter().take(5).map(String::as_str).collect::<Vec<_>>().join("; ")
            )));
        }
        let mut fat = FatImage::open(&image)?;
        let checked = (|| -> InstallResult<()> {
            for c in &changes {
                let has = read_card_file(&mut fat, &c.sd_path)?;
                if has.as_deref().map(sha256) != c.data.as_deref().map(sha256) {
                    return Err(sd_card_error(format!("{} does not read back as written on {image}", c.sd_path)));
                }
            }
            Ok(())
        })();
        let closed = fat.close();
        checked?;
        Ok(closed?)
    })
    .await
}

/// Makes the card have exactly `files` of ours: each written over the card's own (kept first), and
/// each one written before and no longer listed put back as the card had it. With `files` empty,
/// the card is as it came. Checked each time (the files are read back, the FAT walked): what is
/// already right is not written again.
pub async fn prepare_card_in_place(opts: InPlaceOptions<'_>) -> InstallResult<InPlaceResult> {
    let image = opts.image;
    let log = |message: String| {
        if let Some(log) = opts.log {
            log(message);
        }
    };
    if !fsx::stat(image).await.is_ok_and(|meta| meta.is_file()) {
        return Err(sd_card_error(format!("The game's SD card was not found at {image}.")));
    }
    wait_for_card(image, WaitForCard { log: opts.log, ..Default::default() }).await?;
    let mut state = read_state(image).await.unwrap_or_else(State::new);
    let wanted: Vec<String> = opts.files.iter().map(|f| key(&f.sd_path)).collect();
    // A card the game fills with P+'s replays (offline P+ writes one a match) loses the oldest first, as the copy did
    // on each Play (bug report #48): only read when there is room.
    if !opts.in_use && opts.prune != InPlacePrune::Off && !opts.files.is_empty() {
        let sizes = match opts.prune {
            InPlacePrune::Sizes(sizes) => Some(sizes),
            _ => None,
        };
        let pruned = prune_game_replays(
            image,
            PruneOptions {
                low_free_bytes: sizes.map(|s| s.low_free_bytes),
                target_free_bytes: sizes.map(|s| s.target_free_bytes),
                protected_paths: &[],
                log: opts.log,
            },
        )
        .await;
        if let Err(err) = pruned {
            log(format!("Could not delete P+'s old replays on {image}: {}", err.message));
        }
    }

    // What the card has now at each path we wrote or will write.
    let mut paths: Vec<(String, String)> = Vec::new();
    let mut set_path = |sd_path: &str| {
        let k = key(sd_path);
        match paths.iter_mut().find(|(has, _)| *has == k) {
            Some(slot) => slot.1 = sd_path.to_owned(),
            None => paths.push((k, sd_path.to_owned())),
        }
    };
    for w in state.written() {
        set_path(sd_path_of(w)?);
    }
    for f in opts.files {
        set_path(&f.sd_path);
    }
    let (image_path, to_read) = (image.to_owned(), paths.clone());
    let current: Vec<(String, Option<Vec<u8>>)> = blocking(move || {
        let mut fat = FatImage::open(&image_path)?;
        let read = (|| -> InstallResult<Vec<(String, Option<Vec<u8>>)>> {
            let mut current = Vec::new();
            for (k, sd_path) in &to_read {
                current.push((k.clone(), read_card_file(&mut fat, sd_path)?));
            }
            Ok(current)
        })();
        let closed = fat.close();
        let current = read?;
        closed?;
        Ok(current)
    })
    .await?;
    let data_of = |k: &str| current.iter().find(|(has, _)| has == k).and_then(|(_, data)| data.as_deref());
    let hash_of = |k: &str| data_of(k).map(sha256);

    let mut writes: Vec<Change> = Vec::new();
    let mut to_keep: Vec<Change> = Vec::new();
    // Ours that go: the card's own back, where the card still has what we wrote.
    for w in state.written() {
        let sd_path = sd_path_of(w)?;
        let k = key(sd_path);
        if wanted.contains(&k) {
            continue;
        }
        let mut original = None;
        for o in state.originals() {
            if key(sd_path_of(o)?) == k {
                original = Some(o);
                break;
            }
        }
        // hashOf(k) !== w.sha256
        let as_written = match (hash_of(&k), w.get("sha256")) {
            (Some(has), Some(Value::String(written))) => has == *written,
            (None, Some(Value::Null)) => true,
            _ => false,
        };
        let Some(original) = original.filter(|_| as_written) else {
            log(format!("{sd_path} on {image} is not what was written there: left as it is"));
            continue;
        };
        writes.push(Change { sd_path: sd_path.to_owned(), data: read_original(image, original).await? });
    }
    // Ours that must be there.
    for f in opts.files {
        let k = key(&f.sd_path);
        if hash_of(&k).as_deref() == Some(sha256(&f.data).as_str()) {
            continue;
        }
        let mut kept = false;
        for o in state.originals() {
            if key(sd_path_of(o)?) == k {
                kept = true;
                break;
            }
        }
        if !kept {
            to_keep.push(Change { sd_path: f.sd_path.clone(), data: data_of(&k).map(<[u8]>::to_vec) });
        }
        writes.push(Change { sd_path: f.sd_path.clone(), data: Some(f.data.clone()) });
    }
    let recorded = || -> Vec<Value> { opts.files.iter().map(|f| json!({ "sdPath": f.sd_path, "sha256": sha256(&f.data) })).collect() };
    let same_record = serde_json::to_string(&recorded()).ok() == serde_json::to_string(state.written()).ok();

    if writes.is_empty() {
        if !same_record {
            // Already as wanted, with another record (files of ours the card no longer has): only the record changes.
            state.set_written(recorded());
            drop_originals(image, &mut state, &wanted).await?;
            write_state(image, &state).await?;
        }
        return Ok(InPlaceResult { image: image.to_owned(), action: InPlaceAction::Unchanged });
    }
    if opts.in_use {
        return Err(sd_card_in_use_error(format!("The SD card {image} needs a change, but another of our games has it open.")));
    }
    // The card's own files are kept (on disk, synced) before anything is written over them.
    for k in &to_keep {
        keep_original(image, &mut state, &k.sd_path, k.data.as_deref()).await?;
    }
    // Written as "ours" before the card is touched: a write cut short still finds them ours to put back.
    let mut pending: Vec<(String, Value)> = Vec::new();
    let mut set_pending = |k: String, entry: Value| match pending.iter_mut().find(|(has, _)| *has == k) {
        Some(slot) => slot.1 = entry,
        None => pending.push((k, entry)),
    };
    for w in state.written() {
        set_pending(key(sd_path_of(w)?), w.clone());
    }
    for entry in recorded() {
        set_pending(key(sd_path_of(&entry)?), entry);
    }
    state.set_written(pending.into_iter().map(|(_, entry)| entry).collect());
    write_state(image, &state).await?;
    let said = writes
        .iter()
        .map(|w| format!("{} {}", if w.data.is_some() { "wrote" } else { "deleted" }, w.sd_path))
        .collect::<Vec<_>>()
        .join(", ");
    apply_to_card(image, writes).await?;
    state.set_written(recorded());
    drop_originals(image, &mut state, &wanted).await?;
    write_state(image, &state).await?;
    let action = if opts.files.is_empty() { InPlaceAction::Restored } else { InPlaceAction::Written };
    log(format!("SD card {image}: {said} ({})", action.as_str()));
    Ok(InPlaceResult { image: image.to_owned(), action })
}

/// The card's own files that are its again (or that we no longer have there) go from the record, their bytes too.
async fn drop_originals(image: &str, state: &mut State, wanted: &[String]) -> InstallResult<()> {
    let mut kept = Vec::new();
    let mut gone = Vec::new();
    for o in state.originals() {
        if wanted.contains(&key(sd_path_of(o)?)) {
            kept.push(o.clone());
        } else {
            gone.push(o.clone());
        }
    }
    for o in gone {
        if let Some(Value::String(file)) = o.get("file") {
            if !file.is_empty() {
                fsx::rm_force(&node_path::join(&[&in_place_state_dir(image), ORIGINALS, file])).await?;
            }
        }
    }
    state.set_originals(kept);
    Ok(())
}

/// A card that already has `written` of ours on it (our copy of the card, which takes the card's
/// place once, at the first start of a launcher with one card per game): records them as ours,
/// with the card's own files from `original` (the card as it came) kept, so they can be put back.
/// Call before the copy takes the card's place.
pub async fn record_card_in_place(image: &str, original: &str, written: &[SdFileHash]) -> InstallResult<()> {
    let mut state = State::new();
    forget_card_in_place(image).await?;
    let (original, paths) = (original.to_owned(), written.iter().map(|w| w.sd_path.clone()).collect::<Vec<_>>());
    // (the card is read whole first, then its files are kept: the original keeps each as it is read)
    let own = blocking(move || {
        let mut fat = FatImage::open(&original)?;
        let read = (|| -> InstallResult<Vec<Option<Vec<u8>>>> {
            let mut own = Vec::new();
            for p in &paths {
                own.push(read_card_file(&mut fat, p)?);
            }
            Ok(own)
        })();
        let closed = fat.close();
        let own = read?;
        closed?;
        Ok(own)
    })
    .await?;
    for (w, data) in written.iter().zip(&own) {
        keep_original(image, &mut state, &w.sd_path, data.as_deref()).await?;
    }
    state.set_written(written.iter().map(|w| json!({ "sdPath": w.sd_path, "sha256": w.sha256 })).collect());
    write_state(image, &state).await
}

const ONLINE_FILES: &str = "files";
const ONLINE_FILES_RECORD: &str = "files.json";

/// `{ inUse, log }` of [`card_online_files`].
#[derive(Default, Clone, Copy)]
pub struct CardOnlineFiles<'a> {
    pub in_use: bool,
    pub log: Option<&'a (dyn Fn(String) + Send + Sync)>,
}

/// The files the record lists, when it is this key's and each is whole.
async fn kept_online_files(dir: &str, record_file: &str, cache_key: &str) -> Option<Vec<SdFile>> {
    let record = fsx::read_json(record_file).await?;
    if record.get("key").and_then(Value::as_str) != Some(cache_key) {
        return None;
    }
    let mut files = Vec::new();
    for f in record.get("files")?.as_array()? {
        let data = fsx::read_file(&node_path::join(&[dir, f.get("file")?.as_str()?])).await.ok()?;
        if f.get("sha256").and_then(Value::as_str) != Some(sha256(&data).as_str()) {
            return None;
        }
        files.push(SdFile { sd_path: f.get("sdPath")?.as_str()?.to_owned(), data });
    }
    Some(files)
}

/// The game's online files (a mod's netplay fixes: netplay_menu and the others), kept beside the
/// card: they are made from the card's own files, which the card no longer has once they are
/// written into it. Made again when `cache_key` changes (another launcher: its fixes can differ),
/// from the card as it came: the card is put back first (needs `in_use` false then, else the
/// in-use error).
pub async fn card_online_files<F, Fut>(image: &str, cache_key: &str, make: F, opts: CardOnlineFiles<'_>) -> InstallResult<Vec<SdFile>>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = InstallResult<Vec<SdFile>>>,
{
    let dir = node_path::join(&[&in_place_state_dir(image), ONLINE_FILES]);
    let record_file = node_path::join(&[&in_place_state_dir(image), ONLINE_FILES_RECORD]);
    if let Some(files) = kept_online_files(&dir, &record_file, cache_key).await {
        return Ok(files);
    }
    // From the card's own files: ours come off first.
    prepare_card_in_place(InPlaceOptions { image, files: &[], in_use: opts.in_use, log: opts.log, prune: InPlacePrune::Off }).await?;
    let files = make().await?;
    fsx::rm_force(&record_file).await?;
    fsx::rm_rf(&dir).await?;
    fsx::mkdir_p(&dir).await?;
    let mut listed = Vec::new();
    for (n, f) in files.iter().enumerate() {
        fsx::write_file(&node_path::join(&[&dir, &format!("{n}.bin")]), &f.data).await?;
        listed.push(json!({ "sdPath": f.sd_path, "file": format!("{n}.bin"), "sha256": sha256(&f.data) }));
    }
    let record = json!({ "key": cache_key, "files": listed });
    let tmp = format!("{record_file}.tmp");
    fsx::write_file(&tmp, format!("{}\n", fsx::json_pretty(&record)).as_bytes()).await?;
    fsx::rename(&tmp, &record_file).await?;
    Ok(files)
}
