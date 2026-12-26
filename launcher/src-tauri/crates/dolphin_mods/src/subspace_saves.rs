//! One Subspace Emissary save per mod, wherever it is played (docs/design/play-anything.md): Home, the Games page and
//! the rooms the player hosts.
//!
//! Two Brawl saves hold a mod's progress. Play and Home's Play offline use the netplay Dolphin's NAND (the "main" save,
//! one for Project+ and every mod of it); a room's host and the Games page's Play offline use the build's store
//! (`<User>/Saves/<16 hex>`). Subspace progress is in two files of its own, `advsv0.bin` and `advsv1.bin` (one file
//! twice), beside the `autosv*.bin` with name tags, controls, rules and records, which online play reads and nothing
//! here touches.
//!
//! So each mod has its Subspace save here, `<User>/SubspaceSaves/<mod>.bin`, and before every start the saves are
//! brought up to date from it and it from them: what a game wrote since the last start is taken first, then the save
//! about to be played gets it. The main save holds one mod's at a time; `main.json` says whose.
//!
//! **No progress is ever overwritten.** A file is replaced only with one that continues it. Where two saves both have
//! progress of their own (every player's first start with this, who had played both ways) the slots of both go into one
//! file, and the files as they were into `SaveBackups/Subspace`. A save made anew (empty, or P+'s template) never takes
//! the place of progress. A file that is not a whole Subspace save is left alone, and with it everything it would go into.
//!
//! The file: 51 slots of 0x4934 bytes and 4 bytes of zeros. A slot ends in the CRC-32 (big-endian) of the rest of it;
//! an empty slot is zeros. Slots 1 to 50 are the game's numbered saves, each with its name (UTF-16 at 0x10); slot 0 is its
//! "Previous Data", the one played last, whether it was saved to a number or not.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::SystemTime;

use ppo_common::node_error::NodeError;
use ppo_common::node_path::{dirname, join};
use ppo_common::online_games::PPLUS_ONLINE_GAME;
use ppo_dolphin_install::brawl_save::{brawl_save_dir, BRAWL_SAVE_DIR};
use ppo_dolphin_install::pplus_release::NETPLAY_SAVE_DIR;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::plus_family::plus_family_builds;
use crate::save_import::{blocking, mkdir_p, save_store_dir};
use crate::types::ModBuild;

const SLOT: usize = 0x4934;
const SLOTS: usize = 51;
const FILE_SIZE: usize = SLOT * SLOTS + 4;
/// The two copies the game keeps.
pub const SUBSPACE_FILES: [&str; 2] = ["advsv0.bin", "advsv1.bin"];
/// In a build's store: what of it the mod's save has already (`Mark`).
const STORE_MARK: &str = ".subspace-save";
/// Brawl NTSC-U, the title of Project+ and its mods.
const BRAWL_TITLE_ID: &str = "0001000052534245";

/// One sync at a time.
static TURN: Mutex<()> = Mutex::new(());

/// A whole Subspace save, and when it was written.
#[derive(Clone)]
struct Save {
    bytes: Vec<u8>,
    time: SystemTime,
}

impl Save {
    fn slot(&self, i: usize) -> &[u8] {
        &self.bytes[i * SLOT..(i + 1) * SLOT]
    }
    fn used(&self, i: usize) -> bool {
        self.slot(i)[..SLOT - 4].iter().any(|&b| b != 0)
    }
    fn named(&self, i: usize) -> bool {
        self.slot(i)[0x10..0x12] != [0, 0]
    }
    fn is_empty(&self) -> bool {
        (0..SLOTS).all(|i| !self.used(i))
    }
    fn sha(&self) -> String {
        crate::hash::hex(&Sha256::digest(&self.bytes))
    }
}

/// `bytes` is a whole Subspace save: its size, and every slot's checksum.
fn is_whole(bytes: &[u8]) -> bool {
    bytes.len() == FILE_SIZE
        && bytes[SLOT * SLOTS..] == [0; 4]
        && bytes[..SLOT * SLOTS].chunks_exact(SLOT).all(|slot| {
            let mut crc = flate2::Crc::new();
            crc.update(&slot[..SLOT - 4]);
            slot[SLOT - 4..] == crc.sum().to_be_bytes()
        })
}

fn is_missing(err: &std::io::Error) -> bool {
    matches!(err.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory)
}

fn read_file(file: &str) -> Result<Option<(Vec<u8>, SystemTime)>, NodeError> {
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(err) if is_missing(&err) => return Ok(None),
        Err(err) => return Err(NodeError::from_io_read_file(&err, file)),
    };
    let time = ppo_common::fs_stat::metadata(file).and_then(|m| m.modified()).map_err(|err| NodeError::from_io(&err, "stat", file))?;
    Ok(Some((bytes, time)))
}

/// The save in `dir` (a title's `data` folder): None without one, an error for one that is not whole. Of two copies that
/// differ (the game stopped between them) the newer whole one.
fn read_pair(dir: &str) -> Result<Option<Save>, NodeError> {
    let mut found = false;
    let mut best: Option<Save> = None;
    for name in SUBSPACE_FILES {
        let Some((bytes, time)) = read_file(&join(&[dir, name]))? else {
            continue;
        };
        found = true;
        if is_whole(&bytes) && best.as_ref().is_none_or(|b| time > b.time) {
            best = Some(Save { bytes, time });
        }
    }
    match best {
        None if found => Err(NodeError::plain(format!("the Subspace save in {dir} is not whole"))),
        best => Ok(best),
    }
}

/// Written whole beside `file`, then renamed over it, with the save's own time (the game switch's snapshots go by the
/// size and time of these files).
fn write_save(file: &str, save: &Save) -> Result<(), NodeError> {
    use std::io::Write;
    mkdir_p(&dirname(file))?;
    let temp = format!("{file}.writing");
    let written = fs::File::create(&temp).and_then(|mut f| {
        f.write_all(&save.bytes)?;
        f.set_modified(save.time)?;
        f.sync_all()
    });
    if let Err(err) = written {
        let _ = fs::remove_file(&temp);
        return Err(NodeError::from_io(&err, "open", file));
    }
    ppo_common::node_fs::rename_sync(Path::new(&temp), Path::new(file))
}

fn write_pair(dir: &str, save: &Save) -> Result<(), NodeError> {
    for name in SUBSPACE_FILES {
        write_save(&join(&[dir, name]), save)?;
    }
    Ok(())
}

fn read_json<T: for<'a> Deserialize<'a> + Default>(file: &str) -> T {
    fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_json<T: Serialize>(file: &str, value: &T) -> Result<(), NodeError> {
    mkdir_p(&dirname(file))?;
    let temp = format!("{file}.writing");
    fs::write(&temp, serde_json::to_vec(value).expect("a mark is JSON")).map_err(|err| NodeError::from_io(&err, "open", &temp))?;
    ppo_common::node_fs::rename_sync(Path::new(&temp), Path::new(file))
}

/// A save as last synced: its SHA-256, and the mod's save's then. One whose bytes are others now was played since.
#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
struct Mark {
    own: String,
    game: String,
}

/// `main.json`.
#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
struct MainMark {
    /// Whose progress the main save holds; none: from before this, any mod's (`shared.bin`).
    owner: Option<String>,
    #[serde(flatten)]
    mark: Mark,
}

/// Both files' saves in one: `first` as it is, and each save of `second` it lacks in a free number, the Previous Data
/// last (it is one of the numbers too, unless the player never saved it to one). Whether all fitted.
fn merge(first: &Save, second: &Save, template: Option<&Save>) -> (Save, bool) {
    let mut out = first.clone();
    let mut fits = true;
    for i in (1..SLOTS).chain([0]) {
        // (A makers' save can have one nobody named, and P+'s has its own.)
        let not_a_players = i == 0 && (!second.named(0) || template.is_some_and(|t| t.slot(0) == second.slot(0)));
        if !second.used(i) || not_a_players || (0..SLOTS).any(|k| out.slot(k) == second.slot(i)) {
            continue;
        }
        match (1..SLOTS).find(|&k| !out.used(k)) {
            Some(free) => out.bytes[free * SLOT..(free + 1) * SLOT].copy_from_slice(second.slot(i)),
            None => fits = false,
        }
    }
    if out.bytes != first.bytes {
        out.time = first.time.max(second.time);
    }
    (out, fits)
}

struct Sync<'a> {
    user: &'a str,
    /// The main save's `data` folder.
    main: String,
    template: Option<Save>,
    log: &'a dyn Fn(&str),
}

impl<'a> Sync<'a> {
    fn new(user: &'a str, nand_root: &str, log: &'a dyn Fn(&str)) -> Self {
        let mut parts = vec![user, NETPLAY_SAVE_DIR];
        parts.extend(BRAWL_SAVE_DIR);
        Sync { user, main: brawl_save_dir(nand_root), template: read_pair(&join(&parts)).ok().flatten(), log }
    }

    fn file(&self, name: &str) -> String {
        join(&[self.user, "SubspaceSaves", name])
    }

    fn read_own(&self, name: &str) -> Result<Option<Save>, NodeError> {
        let file = self.file(name);
        match read_file(&file)? {
            Some((bytes, time)) if is_whole(&bytes) => Ok(Some(Save { bytes, time })),
            Some(_) => Err(NodeError::plain(format!("{file} is not a whole Subspace save"))),
            None => Ok(None),
        }
    }

    /// A save nobody has played: empty, or P+'s template as it comes.
    fn is_new(&self, save: &Save) -> bool {
        save.is_empty() || self.template.as_ref().is_some_and(|t| t.bytes == save.bytes)
    }

    /// A save with nothing of the player's in it: only P+'s template's slots (each mod's makers' save has some of them).
    fn is_unplayed(&self, save: &Save) -> bool {
        let templates = |i: usize| self.template.as_ref().is_some_and(|t| (0..SLOTS).any(|k| t.slot(k) == save.slot(i)));
        (0..SLOTS).all(|i| !save.used(i) || (i == 0 && !save.named(0)) || templates(i))
    }

    /// The files as they are, kept: `SaveBackups/Subspace/<time>-<what>.bin`.
    fn back_up(&self, what: &str, save: &Save) -> Result<(), NodeError> {
        let stamp = ppo_common::js_date::to_iso_string(ppo_common::js::date_now()).unwrap_or_default().replace([':', '.'], "-");
        let name = format!("{stamp}-{what}-{}.bin", &save.sha()[..8]);
        write_save(&join(&[self.user, "SaveBackups", "Subspace", &name]), save)
    }

    /// Two saves with progress of their own as one, both kept as they were.
    fn join_saves(&self, game: &str, a: &Save, b: &Save) -> Result<Save, NodeError> {
        if a.bytes == b.bytes {
            return Ok(a.clone());
        }
        // The one played first in the list; of two played ones, the newer.
        let a_first = match (self.is_unplayed(a), self.is_unplayed(b)) {
            (true, false) => false,
            (false, true) => true,
            _ => a.time >= b.time,
        };
        let (first, second) = if a_first { (a, b) } else { (b, a) };
        let (joined, fits) = merge(first, second, self.template.as_ref());
        if !self.is_unplayed(a) && !self.is_unplayed(b) {
            self.back_up(game, a)?;
            self.back_up(game, b)?;
            (self.log)(&format!(
                "Subspace: {game} had progress in two saves, now in one{}; both as they were are in SaveBackups/Subspace",
                if fits { "" } else { " (the slots are full: some are only in the backup)" }
            ));
        }
        Ok(joined)
    }

    /// The mod's save after `save`, one of the saves it is played on, was played: `mark` is what was last synced with it.
    fn take(&self, game: &str, current: Option<Save>, save: &Save, mark: Option<&Mark>) -> Result<Save, NodeError> {
        let Some(current) = current else {
            return Ok(save.clone());
        };
        let sha = save.sha();
        if current.bytes == save.bytes || mark.is_some_and(|m| m.own == sha) {
            return Ok(current);
        }
        // Made anew (a damaged save replaced, a new NAND): not the end of the progress.
        if self.is_new(save) && !self.is_new(&current) {
            return Ok(current);
        }
        // A mod's makers' save, with P+'s finished ones: a player who starts with none gets none from it.
        if current.is_empty() && self.is_unplayed(save) {
            return Ok(current);
        }
        match mark {
            // It was given the mod's save, which is that one still: it continues it.
            Some(m) if m.own == m.game && m.game == current.sha() => Ok(save.clone()),
            _ => self.join_saves(game, &current, save),
        }
    }

    fn put(&self, name: &str, before: Option<&Save>, save: &Save) -> Result<(), NodeError> {
        if before.is_some_and(|b| b.bytes == save.bytes) {
            return Ok(());
        }
        write_save(&self.file(name), save)
    }

    /// What was played on the main save since the last start goes to the mod it is of, or (from before this) to
    /// `shared.bin`, which every mod's save starts with, as they all played on it.
    fn take_main(&self) -> Result<(), NodeError> {
        let Some(save) = read_pair(&self.main)? else {
            return Ok(());
        };
        let file = self.file("main.json");
        let was: MainMark = read_json(&file);
        let sha = save.sha();
        if was.mark.own == sha {
            return Ok(());
        }
        let name = was.owner.as_ref().map_or_else(|| "shared.bin".to_owned(), |game| format!("{game}.bin"));
        let before = self.read_own(&name)?;
        let mark = (!was.mark.own.is_empty()).then_some(&was.mark);
        let after = self.take(was.owner.as_deref().unwrap_or("shared"), before.clone(), &save, mark)?;
        self.put(&name, before.as_ref(), &after)?;
        write_json(&file, &MainMark { owner: was.owner, mark: Mark { own: sha, game: after.sha() } })
    }

    /// The mod's save with what every save of it has, the build stores' too.
    fn collect(&self, game: &str, stores: &[String]) -> Result<Option<Save>, NodeError> {
        self.take_main()?;
        let name = format!("{game}.bin");
        let before = self.read_own(&name)?;
        let mut now = before.clone();
        let taken_file = self.file("shared.json");
        let mut taken: BTreeMap<String, String> = read_json(&taken_file);
        let shared = self.read_own("shared.bin")?;
        let shared_sha = shared.as_ref().map(Save::sha);
        let new_shared = shared_sha.is_some() && taken.get(game) != shared_sha.as_ref();
        if let (Some(shared), true) = (&shared, new_shared) {
            now = Some(self.take(game, now, shared, None)?);
        }
        let mut marks = Vec::new();
        for store in stores {
            // One that cannot be read is left as it is; the others go on.
            let save = match read_pair(&store_data(store)) {
                Ok(Some(save)) => save,
                Ok(None) => continue,
                Err(err) => {
                    (self.log)(&format!("Subspace: {}", err.message));
                    continue;
                }
            };
            let was = read_mark(store);
            now = Some(self.take(game, now, &save, was.as_ref())?);
            marks.push((store, save.sha(), was));
        }
        let Some(now) = now else {
            return Ok(None);
        };
        self.put(&name, before.as_ref(), &now)?;
        // (After the mod's save: stopped before these, the next start takes the same again and finds it there.)
        if let (Some(sha), true) = (shared_sha, new_shared) {
            taken.insert(game.to_owned(), sha);
            write_json(&taken_file, &taken)?;
        }
        for (store, own, was) in marks {
            // Unplayed since its mark, it still continues the mod's save of then.
            if was.as_ref().is_none_or(|w| w.own != own) {
                write_json(&join(&[store, STORE_MARK]), &Mark { own, game: now.sha() })?;
            }
        }
        Ok(Some(now))
    }

    fn give(&self, dir: &str, save: &Save) -> Result<(), NodeError> {
        let same = |name: &str| fs::read(join(&[dir, name])).is_ok_and(|b| b == save.bytes);
        if SUBSPACE_FILES.iter().all(|name| same(name)) {
            return Ok(());
        }
        write_pair(dir, save)
    }
}

fn read_mark(store: &str) -> Option<Mark> {
    let mark: Mark = read_json(&join(&[store, STORE_MARK]));
    (!mark.own.is_empty()).then_some(mark)
}

fn store_data(store: &str) -> String {
    brawl_save_dir(store)
}

/// The mod whose Subspace save a build plays: one Home plays too (Project+, or a mod of it), by its catalog game, so a
/// new release keeps it. None for every other game: its rooms and Play offline play one store already.
pub fn subspace_game(build: &ModBuild) -> Option<String> {
    if build.title_id.clone().flatten().is_some_and(|t| !t.eq_ignore_ascii_case(BRAWL_TITLE_ID)) {
        return None;
    }
    if build.built_in == Some(true) && build.catalog_id.is_none() {
        return build.built_in_game.is_none().then(|| PPLUS_ONLINE_GAME.to_owned());
    }
    let family = build.plus_family.clone().flatten();
    let known = plus_family_builds();
    known
        .iter()
        .find(|b| family.as_deref() == Some(b.id.as_str()))
        .or_else(|| known.iter().find(|b| build.catalog_id.is_some() && b.catalog_id == build.catalog_id))
        .map(|b| b.catalog_id.clone().unwrap_or_else(|| b.id.clone()))
}

/// The stores of `game`'s builds in the player's list.
pub fn subspace_stores(builds: &[ModBuild], game: &str, user_folder: &str) -> Vec<String> {
    let mut stores: Vec<String> = Vec::new();
    for build in builds {
        if let Some(hash) = build.hash.as_deref().filter(|h| !h.is_empty()) {
            let store = save_store_dir(user_folder, hash);
            if subspace_game(build).as_deref() == Some(game) && !stores.contains(&store) {
                stores.push(store);
            }
        }
    }
    stores
}

/// Before `game` starts on the main save (Play, Home's Play offline): its Subspace files are the mod's, with what its
/// rooms got since. Run while no game uses that save.
pub async fn subspace_before_main(user_folder: &str, nand_root: &str, game: &str, stores: Vec<String>, log: impl Fn(&str) + Send + 'static) -> Result<(), NodeError> {
    let (user, nand, game) = (user_folder.to_owned(), nand_root.to_owned(), game.to_owned());
    blocking(move || subspace_before_main_sync(&user, &nand, &game, &stores, &log)).await
}

pub fn subspace_before_main_sync(user_folder: &str, nand_root: &str, game: &str, stores: &[String], log: &dyn Fn(&str)) -> Result<(), NodeError> {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let sync = Sync::new(user_folder, nand_root, log);
    let Some(save) = sync.collect(game, stores)? else {
        return Ok(());
    };
    let file = sync.file("main.json");
    let was: MainMark = read_json(&file);
    let sha = save.sha();
    // Whose it is goes down first, with the files as they are (`collect` took them): stopped before the last line, the
    // next start takes neither another mod's files for this one's nor this one's for another's.
    if was.owner.as_deref() != Some(game) || was.mark.own != sha {
        let own = read_pair(&sync.main)?.map(|s| s.sha()).unwrap_or_default();
        write_json(&file, &MainMark { owner: Some(game.to_owned()), mark: Mark { own, game: String::new() } })?;
    }
    sync.give(&sync.main, &save)?;
    let mark = MainMark { owner: Some(game.to_owned()), mark: Mark { own: sha.clone(), game: sha } };
    if was != mark {
        write_json(&file, &mark)?;
    }
    Ok(())
}

/// Before `game` starts on its build's `store` (a room the player hosts, the Games page's Play offline): the store's
/// Subspace files are the mod's. With no save in the store yet, they come back instead, for the save it starts from.
pub async fn subspace_before_store(user_folder: &str, nand_root: &str, game: &str, store: &str, log: impl Fn(&str) + Send + 'static) -> Result<Option<Vec<u8>>, NodeError> {
    let (user, nand, game, store) = (user_folder.to_owned(), nand_root.to_owned(), game.to_owned(), store.to_owned());
    blocking(move || subspace_before_store_sync(&user, &nand, &game, &store, &log)).await
}

pub fn subspace_before_store_sync(user_folder: &str, nand_root: &str, game: &str, store: &str, log: &dyn Fn(&str)) -> Result<Option<Vec<u8>>, NodeError> {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let sync = Sync::new(user_folder, nand_root, log);
    let data = store_data(store);
    // (One that is not whole stops here, left as it is.)
    read_pair(&data)?;
    let Some(save) = sync.collect(game, &[store.to_owned()])? else {
        return Ok(None);
    };
    let has_save = fs::read_dir(&data).is_ok_and(|mut entries| entries.next().is_some());
    if has_save {
        sync.give(&data, &save)?;
    }
    let sha = save.sha();
    let mark = Mark { own: sha.clone(), game: sha };
    if read_mark(store).as_ref() != Some(&mark) {
        write_json(&join(&[store, STORE_MARK]), &mark)?;
    }
    Ok((!has_save).then_some(save.bytes))
}

/// `source`'s save files (a title's `data` folder, without collect.vff) with `subspace` as its Subspace files, in a
/// folder of its own: what a room starts from while the build's store has no save.
pub async fn with_subspace(user_folder: &str, source: &str, subspace: Vec<u8>) -> Result<String, NodeError> {
    let (dir, source) = (join(&[user_folder, "SubspaceSaves", "start"]), source.to_owned());
    blocking(move || {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let _ = fs::remove_dir_all(&dir);
        mkdir_p(&dir)?;
        for entry in fs::read_dir(&source).map_err(|err| NodeError::from_io(&err, "scandir", &source))?.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type().is_ok_and(|t| t.is_file()) && name != crate::room_save::COLLECT_VFF {
                let from = join(&[&source, &name]);
                fs::copy(&from, join(&[&dir, &name])).map_err(|err| NodeError::from_io(&err, "copyfile", &from))?;
            }
        }
        write_pair(&dir, &Save { bytes: subspace, time: SystemTime::now() })?;
        Ok(dir)
    })
    .await
}
