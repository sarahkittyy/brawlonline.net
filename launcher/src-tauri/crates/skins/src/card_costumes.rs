//! Costumes another tool put on the player's Project+ card, as online matches, replays and videos get
//! them (docs/design/skins-library.md §4.3).
//!
//! The P+ Modding Tool and others write skins on the card in the place of Project+'s costumes, with bones
//! that may be slightly off. Hitboxes ride on bones, so such a match is another game on this player's
//! machine: a desync, always this player's with this fighter. So Play's overlay has each of them with
//! exactly the bones of Project+'s costume in that place ([`crate::align::fit`], as the library's skins are), or, where
//! the bones are other ones altogether, with a costume of Project+'s that has the right ones. The card itself
//! isn't changed, and offline games and Training Mode play it as it is.
//!
//! What Project+'s costumes and their bones are is in `stock_skeletons.lzma`
//! (tools/pplus_packs/stock_skeletons.py), so a card on which none of them is left can be put right too.
//! Costumes only the Brawl disc has are compared with the disc's.

use crate::align::{fit, Missing, StockCostume};
use crate::card_overlay::CardFile;
use crate::costume_check::unpack;
use crate::extra_slots::PPLUS_ROOT;
use crate::fighters::FIGHTERS;
use crate::library::sha256_hex;
use crate::pack::{packed_costume, DiscRead};
use crate::stock::CODESET;
use ppo_brawl_assets::fat32_writer::{Fat32Volume, FatWriterEntry};
use ppo_core::Scope;
use serde::{Deserialize, Serialize};
use skin_check::{same_skeletons, Costume, Model};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::UNIX_EPOCH;

const LOG: Scope = Scope::new("skins/card-costumes");

/// Counts up when the same card would get other files.
const RULES: u32 = 1;

/// The release's costumes and skeletons, `Tables` packed (LZMA).
static STOCK: LazyLock<Tables> = LazyLock::new(|| {
    let packed: &[u8] = include_bytes!("stock_skeletons.lzma");
    let mut raw = Vec::new();
    let mut reader = lzma_rust2::LzmaReader::new_mem_limit(packed, u32::MAX, None).expect("stock_skeletons.lzma");
    reader.read_to_end(&mut raw).expect("stock_skeletons.lzma");
    Tables::from_bytes(&raw).expect("stock_skeletons.lzma")
});

/// A costume of the release: its file's sha256 (16 digits), and which skeleton it has (none: skin_check can't
/// read the file).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Own(String, Option<usize>);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Index {
    /// The codeset's sha256 (16 digits): a card with another is another release's.
    codeset: String,
    /// By `<fighter's folder>/<file>`, in small letters.
    costumes: BTreeMap<String, Own>,
    /// The skeletons' sizes.
    skeletons: Vec<usize>,
}

/// What the game's costumes are checked against.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tables {
    index: Index,
    skeletons: Vec<Vec<u8>>,
}

impl Tables {
    /// The costumes of the stock card `vol`.
    pub fn of_card(vol: &Fat32Volume) -> Result<Tables, String> {
        let codeset = vol.read_file(CODESET).map_err(|e| e.to_string())?;
        let mut out = Tables { index: Index { codeset: short(&codeset), ..Index::default() }, ..Tables::default() };
        let mut known: HashMap<Vec<u8>, usize> = HashMap::new();
        for (path, entry) in costume_files(vol)? {
            let file = vol.read_entry(&entry).map_err(|e| e.to_string())?;
            let skeleton = skeleton_of(&file).map(|s| {
                *known.entry(s).or_insert_with_key(|s| {
                    out.index.skeletons.push(s.len());
                    out.skeletons.push(s.clone());
                    out.skeletons.len() - 1
                })
            });
            out.index.costumes.insert(key_of(&path), Own(short(&file), skeleton));
        }
        Ok(out)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let index = serde_json::to_vec(&self.index).expect("plain data");
        let mut out = Vec::new();
        put(&mut out, &index);
        self.skeletons.iter().for_each(|s| out.extend_from_slice(s));
        out
    }

    fn from_bytes(raw: &[u8]) -> Option<Tables> {
        let mut rest = raw;
        let index: Index = serde_json::from_slice(take(&mut rest)?).ok()?;
        let mut skeletons = Vec::new();
        for &size in &index.skeletons {
            let (s, after) = rest.split_at_checked(size)?;
            skeletons.push(s.to_vec());
            rest = after;
        }
        Some(Tables { index, skeletons })
    }

    fn own(&self, path: &str) -> Option<&Own> {
        self.index.costumes.get(&key_of(path))
    }

    fn skeleton(&self, n: usize) -> Option<StockCostume> {
        read_skeleton(self.skeletons.get(n)?)
    }
}

fn short(bytes: &[u8]) -> String {
    sha256_hex(bytes)[..16].to_owned()
}

/// `/Project+/pf/fighter/mario/FitMario06.pac`: `mario/fitmario06.pac`.
fn key_of(path: &str) -> String {
    let mut parts = path.rsplit('/');
    let (file, folder) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    format!("{folder}/{file}").to_lowercase()
}

/// Whether a fighter's file is a costume: numbered, or one of P+'s two alternate ones (`FitMarioAltR.pac`). (A
/// tag's, `FitMario$FF21.pac`, takes the place of any of them: not one that can be compared.)
fn is_costume(file: &str) -> bool {
    let low = file.to_lowercase();
    let Some(stem) = low.strip_prefix("fit").and_then(|f| f.strip_suffix(".pac")) else { return false };
    let numbered = stem.len() > 2 && stem.as_bytes()[stem.len() - 2..].iter().all(u8::is_ascii_digit);
    !stem.contains('$') && (numbered || stem.ends_with("altr") || stem.ends_with("altz"))
}

/// Every costume file of the card, by path.
fn costume_files(vol: &Fat32Volume) -> Result<Vec<(String, FatWriterEntry)>, String> {
    let root = format!("{PPLUS_ROOT}/pf/fighter");
    let Some(dir) = vol.lookup(&root).map_err(|e| e.to_string())?.filter(|d| d.is_directory) else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for folder in vol.list_dir(dir.first_cluster).map_err(|e| e.to_string())?.into_iter().filter(|f| f.is_directory && !f.name.starts_with('.')) {
        let files = vol.list_dir(folder.first_cluster).map_err(|e| e.to_string())?;
        out.extend(files.into_iter().filter(|f| !f.is_directory && is_costume(&f.name)).map(|f| (format!("{root}/{}/{}", folder.name, f.name), f)));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn put(out: &mut Vec<u8>, part: &[u8]) {
    out.extend_from_slice(&(part.len() as u32).to_be_bytes());
    out.extend_from_slice(part);
}

fn take<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (size, after) = rest.split_at_checked(4)?;
    let (part, after) = after.split_at_checked(u32::from_be_bytes(size.try_into().ok()?) as usize)?;
    *rest = after;
    Some(part)
}

fn number(rest: &mut &[u8]) -> Option<usize> {
    Some(u32::from_be_bytes(take(rest)?.try_into().ok()?) as usize)
}

/// What `fit` and `same_skeletons` need of a stock costume, without its meshes and textures: the archive with its
/// models' entries emptied, each model's bones, and the misc data.
fn skeleton_of(file: &[u8]) -> Option<Vec<u8>> {
    let costume = skin_check::check_costume(file).ok()?;
    let arc = unpack(file).ok()?;
    let count = usize::from(u16::from_be_bytes(arc.get(6..8)?.try_into().ok()?));
    // (Without the archive's name, so that costumes with the same bones have the same bytes.)
    let mut bare = arc.get(..0x40)?.to_vec();
    bare[8..].fill(0);
    let mut at = 0x40usize;
    for i in 0..count {
        let size = u32::from_be_bytes(arc.get(at + 4..at + 8)?.try_into().ok()?) as usize;
        let start = bare.len();
        if costume.misc.iter().any(|(m, _)| *m == i) {
            bare.extend_from_slice(arc.get(at..at + 0x20 + size)?);
            bare.resize(bare.len().next_multiple_of(0x20), 0);
        } else {
            bare.extend_from_slice(arc.get(at..at + 0x20)?);
            bare[start + 4..start + 8].fill(0);
        }
        at = (at + 0x20 + size).next_multiple_of(0x20);
    }
    let mut out = Vec::new();
    put(&mut out, &bare);
    let n = |out: &mut Vec<u8>, v: usize| put(out, &(v as u32).to_be_bytes());
    n(&mut out, costume.models.len());
    for m in &costume.models {
        n(&mut out, m.entry);
        n(&mut out, m.bones);
        n(&mut out, m.scaling_rule as usize);
        put(&mut out, m.name.as_bytes());
        put(&mut out, &m.skeleton);
    }
    n(&mut out, costume.misc.len());
    for (entry, misc) in &costume.misc {
        n(&mut out, *entry);
        put(&mut out, misc);
    }
    Some(out)
}

fn read_skeleton(raw: &[u8]) -> Option<StockCostume> {
    let rest = &mut &raw[..];
    let bare = take(rest)?;
    let mut models = Vec::new();
    for _ in 0..number(rest)? {
        models.push(Model {
            entry: number(rest)?,
            bones: number(rest)?,
            scaling_rule: number(rest)? as u32,
            name: String::from_utf8_lossy(take(rest)?).into_owned(),
            skeleton: take(rest)?.to_vec(),
            order: Ok(()),
            built: 0,
        });
    }
    let mut misc = Vec::new();
    for _ in 0..number(rest)? {
        misc.push((number(rest)?, take(rest)?.to_vec()));
    }
    let costume = Costume { stored: bare.len(), unpacked: bare.len(), compressed: false, models, misc };
    StockCostume::of(bare, costume).ok()
}

/// What a changed costume is online.
#[derive(Debug, PartialEq)]
enum Online {
    /// It has the right bones as it is.
    AsItIs,
    Fitted(Vec<u8>),
    /// Another costume's file.
    Other(Vec<u8>, String),
    No(String),
}

/// `file`, with the bones of `stock`; `others`: Project+'s own costumes with the same ones that are on the card.
fn online(file: &[u8], stock: &StockCostume, others: &[(String, Vec<u8>)]) -> Online {
    let plain = file.starts_with(b"ARC\0");
    let pack = |arc: Vec<u8>| if plain { arc } else { packed_costume(&arc) };
    let read = skin_check::check_costume(file).ok().zip(unpack(file).ok());
    let mut why = "it can't be read".to_owned();
    if let Some((costume, arc)) = &read {
        match same_skeletons(costume, stock) {
            Ok(()) => return Online::AsItIs,
            Err(e) => why = e,
        }
        // (What is more than bones, a shadow's model, is in a whole costume alone.)
        let whole = || others.first().and_then(|(_, f)| StockCostume::read(f).ok());
        if let Some(a) = fit(arc, costume, stock, Missing::Refuse).or_else(|| fit(arc, costume, &whole()?, Missing::Refuse)) {
            return Online::Fitted(pack(a.arc));
        }
    }
    match others.first() {
        Some((name, f)) => Online::Other(f.clone(), format!("{why}; {name} in its place")),
        None => Online::No(why),
    }
}

/// The files made for a card, kept in a folder of its own.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Made {
    /// The card and the rules they were made for.
    of: String,
    /// The path on the card, and the file here (none: the card's plays, `why`).
    files: Vec<MadeFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct MadeFile {
    path: String,
    file: Option<String>,
    why: String,
}

fn stamp(card: &Path, disc: bool) -> Option<String> {
    let meta = ppo_common::fs_stat::metadata(card).ok()?;
    let time = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(format!("{RULES} {} {} {} {disc}", STOCK.index.codeset, meta.len(), time.as_millis()))
}

/// The files that put the costumes of the Project+ card `card` right for a match online, for its overlay. What was
/// made is kept in `user_data`, so a card that hasn't changed isn't read again.
pub fn online_costumes(user_data: &Path, card: &Path, disc: Option<&DiscRead>) -> Result<Vec<CardFile>, String> {
    from_tables(&STOCK, user_data, card, disc)
}

fn from_tables(stock: &Tables, user_data: &Path, card: &Path, disc: Option<&DiscRead>) -> Result<Vec<CardFile>, String> {
    let dir = user_data.join("skins").join("card-costumes").join(short(card.to_string_lossy().as_bytes()));
    let index = dir.join("index.json");
    let of = stamp(card, disc.is_some()).ok_or("Could not read the SD card")?;
    let kept: Option<Made> = std::fs::read(&index).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if let Some(files) = kept.filter(|m| m.of == of).and_then(|m| read_made(&dir, &m)) {
        return Ok(files);
    }
    let vol = Fat32Volume::open(card).map_err(|e| format!("Could not read the SD card: {e}"))?;
    let ours = matches!(vol.lookup(CODESET), Ok(Some(_))) && vol.read_file(CODESET).is_ok_and(|b| short(&b) == stock.index.codeset);
    let files = if ours { make(stock, &vol, &dir, disc)? } else { Vec::new() };
    let _ = ppo_common::fs_stat::create_dir_all(&dir);
    let made = Made { of, files };
    // (Files of costumes that have changed since.)
    let used: BTreeSet<&str> = made.files.iter().filter_map(|f| f.file.as_deref()).collect();
    for old in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = old.file_name().to_string_lossy().into_owned();
        if name.ends_with(".pac") && !used.contains(name.as_str()) {
            let _ = std::fs::remove_file(old.path());
        }
    }
    for f in &made.files {
        LOG.warn(format!("{}: {}", f.path, f.why));
    }
    write_whole(&index, &serde_json::to_vec_pretty(&made).map_err(|e| e.to_string())?)?;
    read_made(&dir, &made).ok_or_else(|| "The costumes made for online play can't be read".to_owned())
}

fn read_made(dir: &Path, made: &Made) -> Option<Vec<CardFile>> {
    let file = |f: &MadeFile| f.file.as_ref().map(|name| std::fs::read(dir.join(name)).map(|data| CardFile { path: f.path.clone(), data }));
    made.files.iter().filter_map(file).collect::<std::io::Result<_>>().ok()
}

fn write_whole(file: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp: PathBuf = file.with_extension("tmp");
    std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, file)).map_err(|e| format!("{}: {e}", file.display()))
}

/// `work` on each of `items`, on a few threads; the answers in their order.
fn side_by_side<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().div_ceil(2)).min(items.len()).max(1);
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(items.len()));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some((n, item)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|n| Some((n, items.get(n)?))) {
                    let r = work(item);
                    done.lock().unwrap().push((n, r));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|(n, _)| *n);
    done.into_iter().map(|(_, r)| r).collect()
}

/// The disc's costume that `path` stands for, where Project+ has none of its own.
fn of_disc(path: &str, disc: Option<&DiscRead>) -> Option<Vec<u8>> {
    let key = key_of(path);
    let (folder, file) = key.split_once('/')?;
    let fighter = FIGHTERS.iter().find(|f| f.folder.eq_ignore_ascii_case(folder))?;
    let no = file.strip_prefix(&format!("fit{}", fighter.name.to_lowercase()))?.strip_suffix(".pac")?;
    (no.len() == 2 && no.bytes().all(|b| b.is_ascii_digit())).then(|| disc?(&format!("fighter/{}/Fit{}{no}.pac", fighter.folder, fighter.name))).flatten()
}

fn make(stock: &Tables, vol: &Fat32Volume, dir: &Path, disc: Option<&DiscRead>) -> Result<Vec<MadeFile>, String> {
    let files = costume_files(vol)?;
    let shas = side_by_side(&files, |(_, e)| vol.read_entry(e).map(|b| short(&b)).ok());
    // Project+'s own that are left, and their skeletons.
    let mut own: Vec<(usize, &(String, FatWriterEntry))> = Vec::new();
    let mut changed = Vec::new();
    for (file, sha) in files.iter().zip(shas) {
        let sha = sha.ok_or_else(|| format!("{} can't be read", file.0))?;
        match stock.own(&file.0) {
            Some(o) if o.0 == sha => {
                if let Some(n) = o.1 {
                    own.push((n, file));
                }
            }
            o => changed.push((file, sha, o)),
        }
    }
    if changed.is_empty() {
        return Ok(Vec::new());
    }
    ppo_common::fs_stat::create_dir_all(dir).map_err(|e| e.to_string())?;
    let folder = |p: &str| p.rsplit_once('/').map(|(f, _)| f.to_lowercase());
    let name = |p: &str| p.rsplit('/').next().unwrap_or_default().to_owned();
    let made = side_by_side(&changed, |((path, entry), sha, of)| {
        let here = |made: Online| {
            let (data, why) = match made {
                Online::AsItIs => return None,
                Online::No(why) => return Some(MadeFile { path: path.clone(), file: None, why: format!("not Project+'s, and may desync online: {why}") }),
                Online::Fitted(data) => (data, "not Project+'s: played online with the bones of the costume it replaces".to_owned()),
                Online::Other(data, why) => (data, format!("not Project+'s, not shown online: {why}")),
            };
            let file = format!("{sha}-{}", name(path));
            let written = write_whole(&dir.join(&file), &data);
            Some(match written {
                Ok(()) => MadeFile { path: path.clone(), file: Some(file), why },
                Err(e) => MadeFile { path: path.clone(), file: None, why: e },
            })
        };
        let bytes = vol.read_entry(entry).ok()?;
        match of {
            // (A file skin_check can't read, in Project+'s own form too: what a fighter holds.)
            Some(Own(_, None)) => None,
            Some(Own(_, Some(n))) => {
                let base = stock.skeleton(*n)?;
                let like = |m: usize| m == *n || stock.skeleton(m).is_some_and(|s| same_skeletons(&s, &base).is_ok());
                let of_card = own.iter().find(|(m, (p, _))| folder(p) == folder(path) && like(*m));
                let others: Vec<_> = of_card.and_then(|(_, (p, e))| Some((name(p), vol.read_entry(e).ok()?))).into_iter().collect();
                here(online(&bytes, &base, &others))
            }
            None => {
                // (None there either: a costume added to the game's, which no other player has.)
                let theirs = of_disc(path, disc)?;
                let base = StockCostume::read(&theirs).ok()?;
                here(online(&bytes, &base, &[("the disc's costume".to_owned(), theirs)]))
            }
        }
    });
    Ok(made.into_iter().flatten().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::online::testing::temp_dir;
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
    use skin_check::fixtures::{bones, costume, lz11_literals, Bone};

    fn at(folder: &str, file: &str) -> String {
        format!("/Project+/pf/fighter/{folder}/{file}")
    }

    /// 3 bones with the hip at `hip`.
    fn with_hip(hip: f32, fill: u8) -> Vec<u8> {
        let mut b = bones(3);
        b[2] = Bone { x: hip, ..b[2].clone() };
        costume(&b, fill)
    }

    fn write(card: &Path, files: &[(String, Vec<u8>)]) {
        let mut vol = Fat32Volume::open_with(card, true).unwrap();
        for (path, data) in files {
            vol.write_file(path, data).unwrap();
        }
        vol.close().unwrap();
    }

    /// Mario's 00 and 01 with the same bones, 02 and AltR with others, and what the release has of them.
    fn stock_card(dir: &Path) -> (PathBuf, Tables) {
        let card = dir.join("sd.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mario = |file| at("mario", file);
        write(&card, &[
            (CODESET.to_owned(), b"codes".to_vec()),
            (mario("FitMario00.pac"), lz11_literals(&with_hip(2.0, 0))),
            (mario("FitMario01.pac"), lz11_literals(&with_hip(2.0, 1))),
            (mario("FitMario02.pac"), lz11_literals(&with_hip(2.5, 2))),
            (mario("FitMarioAltR.pac"), lz11_literals(&with_hip(2.5, 3))),
            (mario("FitMarioMotionEtc.pac"), b"x".to_vec()),
        ]);
        let vol = Fat32Volume::open(&card).unwrap();
        let stock = Tables::of_card(&vol).unwrap();
        assert_eq!((stock.index.costumes.len(), stock.skeletons.len()), (4, 2));
        (card, Tables::from_bytes(&stock.to_bytes()).unwrap())
    }

    fn made(stock: &Tables, dir: &Path, card: &Path, disc: Option<&DiscRead>) -> Vec<CardFile> {
        let mut files = from_tables(stock, dir, card, disc).unwrap();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        files
    }

    fn same_bones(file: &[u8], other: &[u8]) -> bool {
        same_skeletons(&skin_check::check_costume(file).unwrap(), &skin_check::check_costume(other).unwrap()).is_ok()
    }

    #[test]
    fn a_changed_costume_gets_the_bones_of_the_one_it_replaces() {
        let dir = temp_dir("card-costumes");
        let (card, stock) = stock_card(&dir);
        assert!(made(&stock, &dir, &card, None).is_empty());

        // Every one of them replaced: 00 with bones a hair off, 01 with the right ones, 02 with a hair off and
        // unpacked, AltR with another skeleton (and no costume of Project+'s left that has the right one).
        write(&card, &[
            (at("mario", "FitMario00.pac"), lz11_literals(&with_hip(2.0001, 9))),
            (at("mario", "FitMario01.pac"), lz11_literals(&with_hip(2.0, 9))),
            (at("mario", "FitMario02.pac"), with_hip(2.5001, 9)),
            (at("mario", "FitMarioAltR.pac"), lz11_literals(&with_hip(7.0, 9))),
        ]);
        let files = made(&stock, &dir, &card, None);
        assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), [at("mario", "FitMario00.pac"), at("mario", "FitMario02.pac")]);
        assert!(same_bones(&files[0].data, &with_hip(2.0, 0)) && files[0].data[0] == 0x11);
        assert!(same_bones(&files[1].data, &with_hip(2.5, 0)) && files[1].data.starts_with(b"ARC\0"));
        // The look is the player's still.
        assert_eq!(unpack(&files[0].data).unwrap(), with_hip(2.0, 9));
        // (Kept: the next start reads what was made.)
        assert_eq!(made(&stock, &dir, &card, None).len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_costume_with_other_bones_is_not_shown_online() {
        let dir = temp_dir("card-costumes-other");
        let (card, stock) = stock_card(&dir);
        write(&card, &[(at("mario", "FitMario00.pac"), lz11_literals(&with_hip(7.0, 9))), (at("mario", "FitMario02.pac"), b"no costume".to_vec())]);
        let files = made(&stock, &dir, &card, None);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].data, lz11_literals(&with_hip(2.0, 1)));
        assert_eq!(files[1].data, lz11_literals(&with_hip(2.5, 3)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_costume_over_the_discs_gets_the_discs_bones() {
        let dir = temp_dir("card-costumes-disc");
        let (card, stock) = stock_card(&dir);
        write(&card, &[
            (at("fox", "FitFox00.pac"), lz11_literals(&with_hip(2.0001, 9))),
            // One the game doesn't have, and a tag's.
            (at("fox", "FitFox77.pac"), lz11_literals(&with_hip(2.0001, 9))),
            (at("fox", "FitFox$FF21.pac"), lz11_literals(&with_hip(2.0001, 9))),
        ]);
        assert!(made(&stock, &dir, &card, None).is_empty());
        let disc: DiscRead = std::sync::Arc::new(|p: &str| (p == "fighter/fox/FitFox00.pac").then(|| with_hip(2.0, 0)));
        let files = made(&stock, &dir, &card, Some(&disc));
        assert_eq!(files.len(), 1);
        assert!(same_bones(&files[0].data, &with_hip(2.0, 0)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn another_releases_card_is_left_alone() {
        let dir = temp_dir("card-costumes-release");
        let (card, stock) = stock_card(&dir);
        write(&card, &[(CODESET.to_owned(), b"other codes".to_vec()), (at("mario", "FitMario00.pac"), lz11_literals(&with_hip(2.0001, 9)))]);
        assert!(made(&stock, &dir, &card, None).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_file_is_the_launchers_release() {
        // (stock_costumes.txt has the release's name and the same shas of its numbered costumes.)
        let list = include_str!("stock_costumes.txt");
        for line in list.lines().skip(1) {
            let (name, sha) = line.split_once(' ').unwrap();
            assert_eq!(STOCK.index.costumes[name].0, sha, "{name}: run tools/pplus_packs/stock_skeletons.py");
        }
        let skeletons = STOCK.index.costumes.values().filter_map(|o| STOCK.skeleton(o.1?)).count();
        assert!(skeletons > 700, "{skeletons}");
    }
}
