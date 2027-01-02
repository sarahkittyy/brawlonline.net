//! The player's skin library (docs/design/skins-library.md §2): the costumes they imported, kept in
//! `<userData>/skins/library/<sha256>.pac` with their pictures beside them, listed in
//! `<userData>/skins/library.json`. An enabled skin is an extra CSS slot of its fighter on this
//! machine (extra_slots.rs), from the next game start on.
//!
//! What is local stays local: a skin's CSS slot and file number are this machine's numbering, worked
//! out again from the card at each start. What another machine may learn of a skin is
//! its base slot, the stock costume the skin stands for, which is what everyone else sees.

use crate::costume_check::{compare_bones, read_costume, BoneCheck};
use crate::costume_slots::costume_file_path;
use crate::extra_slots::{
    place, read_fighter, CardFighter, Image, PlaceError, Placement, SlotRequest, PPLUS_ROOT,
};
use crate::costume_slots::MAX_SLOTS;
use crate::fighters::{by_cosmetic, by_kind};
use crate::import::{decode_png, encode_png, Found};
use crate::pack::{as_projects, base_slot_for, prepare_for_card, skin_name, verify_costume, CardAndDisc, DiscRead};
use crate::stock::Stock;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
pub use ppo_mod_pack::verify::Verdict;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub mod choices;
mod remade;
pub use remade::Remade;

/// The game build a skin is for. Project+ only, for now.
pub const PPLUS: &str = "pplus";
const MANIFEST_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum SkinSource {
    /// Imported from a file on this machine.
    File,
    /// Downloaded from GameBanana (its mod and file ids; the page credits and links it).
    #[serde(rename_all = "camelCase")]
    Gamebanana {
        mod_id: u64,
        file_id: u64,
        page: String,
    },
    /// Downloaded from a link.
    Url { url: String },
}

/// What the import checks found (costume_check.rs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinChecks {
    /// The skeleton against the build's costume of the base slot.
    pub bones: BoneCheck,
    /// Unpacked size, bytes.
    pub unpacked: u64,
    /// It fits beside the fighter's own files.
    pub fits: bool,
    /// The verdict (pack.rs): safe online, offline only, or refused. Absent in
    /// skins added before it (read as the bone and size checks say).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// The codes of what keeps it from being safe online ("skeleton", "tooLarge", ...).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<String>,
    /// The rules they were made under ([`CHECK_RULES`]; 0: before it).
    #[serde(default)]
    pub rules: u32,
    /// What the skeleton could be checked against: 0 nothing, 1 the card, 2 the card and the disc.
    #[serde(default)]
    pub basis: u8,
}

/// Bumped when the checks change (1: skin_check's per-fighter memory limits; 2: the memory a built model
/// takes, the scaling rule and the bones' order, and skins fitted to a stock costume by more than float
/// noise, align.rs; 3: a body that lacks only the stock costume's last bones is given them, align.rs): skins
/// checked under older rules are checked again ([`Library::recheck`]), and the list of checked mods is made
/// again (crates/check_mods).
pub const CHECK_RULES: u32 = 3;

impl SkinChecks {
    /// It may be enabled: the game loads it and it fits (offline; [`SkinChecks::online`] says whether
    /// it may be used online too).
    pub fn usable(&self) -> bool {
        match self.verdict {
            Some(v) => v != Verdict::Refused && self.fits,
            None => self.bones == BoneCheck::Same && self.fits,
        }
    }

    /// Safe online: exactly the stock skeleton, within what online play loads.
    pub fn online(&self) -> bool {
        self.verdict == Some(Verdict::Safe)
    }
}

/// One skin of the library (the manifest's entry).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySkin {
    pub sha256: String,
    pub size: u64,
    /// The game build, "pplus".
    pub build: String,
    /// Masquerade's cosmetic id.
    pub fighter: u32,
    /// gmCharacterKind of the same fighter.
    pub kind: u32,
    /// The build's own CSS slot the skin stands for.
    pub base_slot: u32,
    /// The CSS slot of the costume the player wants the others to see it as. Absent: `base_slot`'s, or of a skin in a
    /// costume's place that costume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<u32>,
    /// Its CSS slot on this machine while enabled (worked out from the card at each start).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<u32>,
    /// The file number it is loaded as on this machine while enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_no: Option<u32>,
    pub enabled: bool,
    pub name: String,
    pub source: SkinSource,
    /// Milliseconds since 1970.
    pub added_at: u64,
    pub checks: SkinChecks,
    /// Which pictures came with it (`<sha256>.csp.png`, `.stc.png`, `.bp.png`).
    #[serde(default)]
    pub has_csp: bool,
    #[serde(default)]
    pub has_stc: bool,
    #[serde(default)]
    pub has_bp: bool,
    /// The pictures the player gave it, by kind (art.rs), and when they last changed (milliseconds since 1970).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pictures_at: Option<u64>,
    /// Who made it, as its source credits them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// The costume's path in what was imported (with `source`, where to find it again).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The SHA-256 of the costume's file as it was in what was imported (before packing and alignment, which
    /// another version of the launcher may do otherwise): the same mod's on another player's machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_sha256: Option<String>,
    /// The other builds it is on in (their catalog ids), and the number of the costume file it
    /// replaces there (replace.rs). `enabled` is Project+'s: the skin is an extra costume there, or takes the
    /// place of the one that [`PPLUS`] has here.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub replaces: BTreeMap<String, u32>,
    /// What made it of a Melee costume (`melee::MADE_BY`): remade.rs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_by: Option<String>,
    /// The pictures of `custom` that are files of the player's: the others were drawn of the skin.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub given: Vec<String>,
    /// Its SHA-256 before it was made again, the latest last: a profile may know it by that.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub was: Vec<String>,
}

/// Hex digits of one part of [`LibrarySkin::ids`] (the core's PeerData::SKIN_ID_CHARS).
const ID_CHARS: usize = 12;

impl LibrarySkin {
    /// What the skin is known by to another player's game (docs/design/skins-library.md §8.1), parts of
    /// [`ID_CHARS`] hex digits one after the other: the file the game loads first, then the file it was made
    /// from, then where it was downloaded. The same mod has at least one of them on both machines.
    pub fn ids(&self) -> String {
        self.ids_with(&self.sha256)
    }

    /// [`Self::ids`] where the game loads another file than the library's (one fitted to another costume), whose
    /// SHA-256 is `loaded`: a player with the library's file must not take it for the same, as its skeleton isn't.
    pub fn ids_with(&self, loaded: &str) -> String {
        let mut out = loaded[..ID_CHARS].to_string();
        if let Some(sha) = self.file_sha256.as_ref().filter(|s| valid_sha(s)) {
            out.push_str(&sha[..ID_CHARS]);
        }
        if let (SkinSource::Gamebanana { file_id, .. }, Some(origin)) = (&self.source, &self.origin) {
            out.push_str(&sha256_hex(format!("gamebanana:{file_id}:{origin}").as_bytes())[..ID_CHARS]);
        }
        out
    }

    fn slot_request(&self) -> SlotRequest {
        SlotRequest { sha256: self.sha256.clone(), kind: self.kind, base_slot: self.base_slot }
    }
}

/// These fighters as the card has them (the ones it has).
fn read_fighters(vol: &Fat32Volume, kinds: impl Iterator<Item = u32>) -> BTreeMap<u32, CardFighter> {
    let kinds: BTreeSet<u32> = kinds.collect();
    kinds.into_iter().filter_map(|k| Some((k, read_fighter(vol, PPLUS_ROOT, k).ok()?))).collect()
}

#[derive(Debug, Clone, Default, Serialize)]
struct Manifest {
    v: u32,
    skins: Vec<LibrarySkin>,
}

#[derive(Deserialize)]
struct ManifestRead {
    skins: Vec<serde_json::Value>,
}

/// The library on disk.
pub struct Library {
    /// `<userData>/skins`.
    folder: PathBuf,
    skins: Vec<LibrarySkin>,
    /// The Brawl disc, for the stock costumes the card leaves to it ([`CardAndDisc`]).
    disc: Option<DiscRead>,
    on_costume: Option<OnCostume>,
    /// [`Library::only_read`].
    kept_as_is: bool,
}

/// Told as [`Library::add`] gets through what was found: the costumes done, and of how many.
pub type OnCostume = std::sync::Arc<dyn Fn(usize, usize) + Send + Sync>;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn valid_sha(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// A picture kind's file suffix.
pub fn picture_suffix(kind: &str) -> Option<&'static str> {
    match kind {
        "csp" => Some("csp.png"),
        "stc" => Some("stc.png"),
        "bp" => Some("bp.png"),
        // Its mod's own, while the player's is in its place (art.rs).
        "csp.mod" => Some("csp.mod.png"),
        "stc.mod" => Some("stc.mod.png"),
        "bp.mod" => Some("bp.mod.png"),
        // (No picture: what a Melee skin was made from, remade.rs. It goes wherever they go.)
        MELEE_FILE => Some(MELEE_FILE),
        _ => None,
    }
}

const MELEE_FILE: &str = "melee";

/// The files a skin may have beside its costume: its pictures, and what it was made from.
const FILES_BESIDE: [&str; 7] = ["csp", "stc", "bp", "csp.mod", "stc.mod", "bp.mod", MELEE_FILE];

/// Why an import added nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "reason")]
pub enum ImportRefusal {
    /// No costume of a fighter this build has.
    NoCostume,
    /// Not a costume file the game reads (`detail` says what).
    NotACostume { path: String, detail: String },
}

/// What one import did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    /// The skins added (or already there).
    pub added: Vec<LibrarySkin>,
    pub refused: Vec<ImportRefusal>,
}

/// `make` of each of `all`, in order, on half the computer's cores (4 at most: a game may be running).
pub(crate) fn on_some_cores<T: Sync, R: Send>(all: &[T], make: impl Fn(usize, &T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2).clamp(1, 4).min(all.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let made = std::sync::Mutex::new(Vec::with_capacity(all.len()));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(one) = all.get(i) else { return };
                let r = make(i, one);
                made.lock().unwrap_or_else(|e| e.into_inner()).push((i, r));
            });
        }
    });
    let mut made = made.into_inner().unwrap_or_else(|e| e.into_inner());
    made.sort_by_key(|m| m.0);
    made.into_iter().map(|m| m.1).collect()
}

/// The most skins on in one game. The game knows a Project+ skin's slot from a map of this many (core
/// Online::Skins::MAX_OWN, the plugin's SKIN_MAP): a slot missing there would reach the other players
/// online as one they don't have. All of them fit on every build's card as Play makes it (card_overlay.rs).
pub const MAX_SKINS_ON: usize = 64;
const TOO_MANY_ON: &str = "64 skins are on.";

impl Library {
    /// The build's stock costumes on `card` (and the disc).
    pub fn stock(&self, card: &Path) -> CardAndDisc {
        CardAndDisc::new(card, self.disc.clone())
    }

    /// Checks stock costumes the card lacks against the Brawl disc's (`disc`).
    pub fn with_disc(mut self, disc: Option<DiscRead>) -> Library {
        self.disc = disc;
        self
    }

    /// Nothing done with this library is saved (a replay's card, which may start while the page changes it).
    pub fn only_read(mut self) -> Library {
        self.kept_as_is = true;
        self
    }

    /// Tells `on_costume` how [`Library::add`] goes.
    pub fn telling(mut self, on_costume: Option<OnCostume>) -> Library {
        self.on_costume = on_costume;
        self
    }

    /// Opens `<user_data>/skins` (an unreadable manifest is an empty library; it is kept beside as
    /// `library.json.bad`).
    pub fn open(user_data: &Path) -> Library {
        let folder = user_data.join("skins");
        let manifest = folder.join("library.json");
        let skins = match std::fs::read(&manifest) {
            Ok(bytes) => match serde_json::from_slice::<ManifestRead>(&bytes) {
                // (A skin from a source this launcher doesn't know is left out, not the whole list.)
                Ok(m) => m
                    .skins
                    .into_iter()
                    .filter_map(|s| serde_json::from_value::<LibrarySkin>(s).ok())
                    .filter(|s| valid_sha(&s.sha256))
                    .collect(),
                Err(_) => {
                    let _ = std::fs::rename(&manifest, folder.join("library.json.bad"));
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        };
        Library { folder, skins, disc: None, on_costume: None, kept_as_is: false }
    }

    pub fn files(&self) -> PathBuf {
        self.folder.join("library")
    }

    /// A skin's costume file.
    pub fn pac_path(&self, sha256: &str) -> PathBuf {
        self.files().join(format!("{sha256}.pac"))
    }

    /// A skin's picture (`kind`: csp, stc, bp).
    pub fn picture_path(&self, sha256: &str, kind: &str) -> Option<PathBuf> {
        if !valid_sha(sha256) {
            return None;
        }
        Some(
            self.files()
                .join(format!("{sha256}.{}", picture_suffix(kind)?)),
        )
    }

    fn save(&self) -> Result<(), String> {
        if self.kept_as_is {
            return Ok(());
        }
        ppo_common::fs_stat::create_dir_all(&self.folder).map_err(|e| e.to_string())?;
        let data = serde_json::to_vec_pretty(&Manifest {
            v: MANIFEST_VERSION,
            skins: self.skins.clone(),
        })
        .map_err(|e| e.to_string())?;
        // (Unchanged, it keeps its time: snapshots of the games are made again when it changes.)
        if std::fs::read(self.folder.join("library.json")).is_ok_and(|have| have == data) {
            return Ok(());
        }
        let tmp = self.folder.join("library.json.tmp");
        std::fs::write(&tmp, data).map_err(|e| format!("Could not save the skins list: {e}"))?;
        std::fs::rename(&tmp, self.folder.join("library.json"))
            .map_err(|e| format!("Could not save the skins list: {e}"))
    }

    /// Every skin, in the order added.
    pub fn all(&self) -> &[LibrarySkin] {
        &self.skins
    }

    pub fn get(&self, sha256: &str) -> Option<&LibrarySkin> {
        self.skins.iter().find(|s| s.sha256 == sha256)
    }

    /// The enabled skins of `build`, with their CSS slot and file number on this machine (as of the
    /// last [`Library::assign`], which every game start runs).
    pub fn enabled(&self, build: &str) -> Vec<LibrarySkin> {
        self.skins
            .iter()
            .filter(|s| s.enabled && s.build == build && s.slot.is_some())
            .cloned()
            .collect()
    }

    /// The skin a player picked: CSS slot `css_slot` of the fighter with Masquerade id `fighter`.
    pub fn skin_for_slot(&self, build: &str, fighter: u32, css_slot: u32) -> Option<LibrarySkin> {
        self.enabled(build)
            .into_iter()
            .find(|s| s.fighter == fighter && s.slot == Some(css_slot))
    }

    /// The skin the match loads as file number `file_no` of the fighter (the match setup's costume).
    pub fn skin_for_file_no(&self, build: &str, fighter: u32, file_no: u32) -> Option<LibrarySkin> {
        self.enabled(build)
            .into_iter()
            .find(|s| s.fighter == fighter && s.file_no == Some(file_no))
    }

    /// Adds what an import found (checked against `card`'s costumes): the skins added. A skin
    /// already in the library is kept as it is.
    pub fn add(
        &mut self,
        found: Vec<Found>,
        card: Option<&Path>,
        source: SkinSource,
        name: &str,
    ) -> Result<ImportResult, String> {
        let mut result = ImportResult::default();
        if found.is_empty() {
            result.refused.push(ImportRefusal::NoCostume);
            return Ok(result);
        }
        let vol = card.and_then(|c| Fat32Volume::open(c).ok());
        let stock = card.filter(|_| vol.is_some()).map(|c| CardAndDisc::new(c, self.disc.clone()));
        let several = found.len() > 1;
        ppo_common::fs_stat::create_dir_all(self.files())
            .map_err(|e| format!("Could not make the skins folder: {e}"))?;
        let base_slots: Vec<u32> = found.iter().map(|f| base_slot_for(vol.as_ref(), f.fighter, &f.variant)).collect();
        // Kept LZ77-packed, as the game's own costumes are (most then fit online), and aligned with the
        // stock skeleton when only float noise kept it off (pack.rs prepare_for_card). Packing takes
        // about 2 s a costume, so several are made at once.
        let done = std::sync::atomic::AtomicUsize::new(0);
        let prepared = on_some_cores(&found, |i, f| {
            let stock = stock.as_ref().map(|s| s as &dyn Stock);
            let made = as_projects(f, base_slots[i], stock).map(|(pac, slot)| prepare_for_card(&pac, &f.path, f.fighter, slot, stock));
            let done = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if let Some(tell) = &self.on_costume {
                tell(done, found.len());
            }
            made
        });
        for (f, made) in found.into_iter().zip(prepared) {
            let read = made.and_then(|(pac, report, slot)| Ok((read_costume(&pac)?, pac, report, slot)));
            let (costume, pac, report, base_slot) = match read {
                Ok(read) => read,
                Err(detail) => {
                    result.refused.push(ImportRefusal::NotACostume {
                        path: f.path.clone(),
                        detail,
                    });
                    continue;
                }
            };
            let sha = sha256_hex(&pac);
            if let Some(have) = self.get(&sha) {
                if !result.added.iter().any(|s| s.sha256 == sha) {
                    result.added.push(have.clone());
                }
                continue;
            }
            let kind = u32::from(f.fighter.kind);
            if report.verdict == Verdict::Refused {
                let detail = report.findings.iter().map(|x| x.detail.clone()).collect::<Vec<_>>().join("; ");
                result.refused.push(ImportRefusal::NotACostume { path: f.path.clone(), detail });
                continue;
            }
            let checks = self.checks_of(vol.as_ref(), kind, base_slot, &costume, &report);
            std::fs::write(self.pac_path(&sha), &pac)
                .map_err(|e| format!("Could not save the skin: {e}"))?;
            if let Some(melee) = &f.melee {
                self.keep_melee(&sha, &f.path, &f.pac, melee);
            }
            let mut pictures = [false; 3];
            for (i, (img, kind)) in [(&f.csp, "csp"), (&f.stc, "stc"), (&f.bp, "bp")]
                .into_iter()
                .enumerate()
            {
                if let (Some(img), Some(path)) = (img, self.picture_path(&sha, kind)) {
                    if let Ok(png) = encode_png(img) {
                        pictures[i] = std::fs::write(path, png).is_ok();
                    }
                }
            }
            let skin_name = skin_name(name, f.fighter, &f.variant, several);
            let skin = LibrarySkin {
                sha256: sha,
                size: pac.len() as u64,
                build: PPLUS.into(),
                fighter: u32::from(f.fighter.cosmetic),
                kind,
                base_slot,
                fallback: None,
                slot: None,
                file_no: None,
                enabled: false,
                name: skin_name,
                source: source.clone(),
                added_at: now_ms(),
                has_csp: pictures[0],
                has_stc: pictures[1],
                has_bp: pictures[2],
                custom: Vec::new(),
                pictures_at: None,
                checks,
                author: None,
                origin: Some(f.path.clone()),
                file_sha256: Some(sha256_hex(&f.pac)),
                replaces: BTreeMap::new(),
                made_by: f.melee.as_ref().map(|_| crate::melee::MADE_BY.into()),
                given: Vec::new(),
                was: Vec::new(),
            };
            self.skins.push(skin.clone());
            result.added.push(skin);
        }
        self.save()?;
        Ok(result)
    }

    /// How many skins are on in `build`, but for the skin `sha256`.
    fn others_on(&self, build: &str, sha256: &str) -> usize {
        let on = |s: &LibrarySkin| if build == PPLUS { s.enabled } else { s.replaces.contains_key(build) };
        self.skins.iter().filter(|s| s.sha256 != sha256 && on(s)).count()
    }

    /// Turns a skin on or off (a skin whose checks failed stays off, and so does one past [`MAX_SKINS_ON`]).
    pub fn set_enabled(&mut self, sha256: &str, on: bool) -> Result<(), String> {
        let full = self.others_on(PPLUS, sha256) >= MAX_SKINS_ON;
        let skin = self
            .skins
            .iter_mut()
            .find(|s| s.sha256 == sha256)
            .ok_or("No such skin")?;
        if on && !skin.checks.usable() {
            return Err("This skin can't be used".into());
        }
        if on && full {
            return Err(TOO_MANY_ON.into());
        }
        skin.enabled = on;
        skin.replaces.remove(PPLUS);
        if !on {
            skin.slot = None;
            skin.file_no = None;
        }
        self.save()
    }

    /// Runs `add`, and turns on the skins it brought: extra costumes of Project+, as many as there is room
    /// for on `card`, in the order they came. One that was in the library before stays on or off.
    pub fn adding(&mut self, card: &Path, add: impl FnOnce(&mut Library) -> Result<ImportResult, String>) -> Result<ImportResult, String> {
        let had: BTreeSet<String> = self.skins.iter().map(|s| s.sha256.clone()).collect();
        let mut result = add(self)?;
        self.turn_on_new(&had, card)?;
        for s in &mut result.added {
            if let Some(now) = self.get(&s.sha256) {
                *s = now.clone();
            }
        }
        Ok(result)
    }

    fn turn_on_new(&mut self, had: &BTreeSet<String>, card: &Path) -> Result<(), String> {
        let new = |s: &&LibrarySkin| !had.contains(&s.sha256) && !s.enabled && s.checks.usable();
        let new: Vec<SlotRequest> = self.skins.iter().filter(new).map(LibrarySkin::slot_request).collect();
        if new.is_empty() {
            return Ok(());
        }
        let mut on = self.extras();
        // (Without the card the room isn't known: `drop_unplaced` sees to it once it is there.)
        let fighters = Fat32Volume::open(card).ok().map(|vol| read_fighters(&vol, on.iter().chain(&new).map(|r| r.kind)));
        let mut left = MAX_SKINS_ON.saturating_sub(self.skins.iter().filter(|s| s.enabled).count());
        for one in new {
            if left == 0 {
                break;
            }
            on.push(one);
            if fighters.as_ref().is_some_and(|f| place(f, &on).last().is_none_or(|p| p.1.is_err())) {
                on.pop();
                continue;
            }
            left -= 1;
        }
        for s in self.skins.iter_mut().filter(|s| on.iter().any(|r| r.sha256 == s.sha256)) {
            s.enabled = true;
        }
        self.save()
    }

    /// Puts a skin in the place of `build`'s costume `no` of its fighter, instead of another skin
    /// there; `None` takes it off that build. (`no`: the number in the costume file's name.)
    pub fn set_replace(&mut self, sha256: &str, build: &str, no: Option<u32>) -> Result<(), String> {
        let skin = self.get(sha256).ok_or("No such skin")?;
        if no.is_some() && !skin.checks.usable() {
            return Err("This skin can't be used".into());
        }
        let fighter = skin.fighter;
        // (One that takes another skin's place adds none.)
        let takes = |s: &LibrarySkin| s.fighter == fighter && s.replaces.get(build) == no.as_ref();
        if no.is_some() && self.others_on(build, sha256) >= MAX_SKINS_ON && !self.skins.iter().any(|s| s.sha256 != sha256 && takes(s)) {
            return Err(TOO_MANY_ON.into());
        }
        for s in &mut self.skins {
            let same_place = no.is_some() && s.fighter == fighter && s.replaces.get(build) == no.as_ref();
            if s.sha256 == sha256 || same_place {
                s.replaces.remove(build);
                if build == PPLUS {
                    (s.enabled, s.slot, s.file_no) = (false, None, None);
                }
            }
            if let (true, Some(no)) = (s.sha256 == sha256, no) {
                s.replaces.insert(build.to_owned(), no);
                s.enabled |= build == PPLUS;
            }
        }
        self.save()
    }

    /// What the other players see the skin as ([`LibrarySkin::fallback`]).
    pub fn set_fallback(&mut self, sha256: &str, slot: Option<u32>) -> Result<(), String> {
        self.change(sha256, |s| s.fallback = slot)
    }

    /// The costumes of `fighter` that skins replace in `build`, but for the skin `sha256`'s.
    pub fn replaced(&self, build: &str, fighter: u32, sha256: &str) -> Vec<u32> {
        self.skins.iter().filter(|s| s.fighter == fighter && s.sha256 != sha256).filter_map(|s| s.replaces.get(build).copied()).collect()
    }

    /// Credits `author` on the skins `shas` (an install from a source that names one).
    pub fn set_author(&mut self, shas: &[String], author: &str) -> Result<(), String> {
        let author = author.trim();
        if author.is_empty() {
            return Ok(());
        }
        for s in self.skins.iter_mut().filter(|s| shas.contains(&s.sha256) && s.author.is_none()) {
            s.author = Some(author.to_owned());
        }
        self.save()
    }

    /// What a check here can compare skeletons with ([`SkinChecks::basis`]).
    fn basis(&self, vol: Option<&Fat32Volume>) -> u8 {
        match (vol, &self.disc) {
            (None, _) => 0,
            (Some(_), None) => 1,
            (Some(_), Some(_)) => 2,
        }
    }

    /// The basis of these checks. A costume that found no stock one to be compared with on a card that is
    /// there (another tool replaced them) is checked again each time: they may be back.
    fn basis_of(&self, vol: Option<&Fat32Volume>, checks: &SkinChecks) -> u8 {
        match self.basis(vol) {
            2 if checks.findings.iter().any(|f| f == "noCard") => 1,
            basis => basis,
        }
    }

    /// The checks of a costume standing for base slot `base_slot`, which `report` is of.
    fn checks_of(&self, vol: Option<&Fat32Volume>, kind: u32, base_slot: u32, costume: &crate::costume_check::Costume, report: &ppo_mod_pack::verify::Report) -> SkinChecks {
        let mut checks = check(vol, kind, base_slot, &costume.bones, costume.unpacked.len() as u64);
        checks.verdict = Some(report.verdict);
        checks.findings = report.findings.iter().map(|x| x.code.clone()).collect();
        checks.basis = self.basis_of(vol, &checks);
        checks
    }

    /// Checks again the skins checked under older rules ([`CHECK_RULES`]) or before the card (or the
    /// disc) could show the stock skeleton: without it a skin added first would stay offline only.
    /// An own skin the stock skeleton now aligns is kept aligned (a new sha256, its pictures moved
    /// along); a skin now refused is turned off. Each skin is checked once per rules and basis.
    /// Returns how many skins changed.
    pub fn recheck(&mut self, card: Option<&Path>) -> Result<usize, String> {
        let waiting = |c: &SkinChecks| c.verdict.is_none() || c.bones == BoneCheck::Unknown || c.findings.iter().any(|f| f == "noCard");
        // Most of the time nothing is due: the card is not even opened.
        let best = if self.disc.is_some() { 2 } else { 1 };
        if !self.skins.iter().any(|s| s.checks.rules < CHECK_RULES || (s.checks.basis < best && waiting(&s.checks))) {
            return Ok(0);
        }
        let vol = card.and_then(|c| Fat32Volume::open(c).ok());
        let basis = self.basis(vol.as_ref());
        let due: Vec<usize> = (0..self.skins.len())
            .filter(|&i| {
                let c = &self.skins[i].checks;
                c.rules < CHECK_RULES || (basis > c.basis && waiting(c))
            })
            .collect();
        if due.is_empty() {
            return Ok(0);
        }
        let stock = card.filter(|_| vol.is_some()).map(|c| CardAndDisc::new(c, self.disc.clone()));
        let stock = stock.as_ref().map(|s| s as &dyn Stock);
        let mut changed = 0;
        for i in due {
            let skin = self.skins[i].clone();
            let Some(fighter) = by_cosmetic(skin.fighter) else { continue };
            let Ok(pac) = std::fs::read(self.pac_path(&skin.sha256)) else { continue };
            let (mut new_pac, mut report, base_slot) = prepare_for_card(&pac, "library", fighter, skin.base_slot, stock);
            let mut new_sha = skin.sha256.clone();
            if new_pac != pac {
                new_sha = sha256_hex(&new_pac);
                if self.get(&new_sha).is_some() {
                    // The aligned skin is in the library already: this one stays as it is.
                    report = verify_costume(&pac, "library", fighter, base_slot, stock);
                    new_pac = pac.clone();
                    new_sha = skin.sha256.clone();
                }
            }
            let mut checks = match read_costume(&new_pac) {
                Ok(c) => check(vol.as_ref(), skin.kind, base_slot, &c.bones, c.unpacked.len() as u64),
                Err(_) => skin.checks.clone(),
            };
            checks.verdict = Some(report.verdict);
            checks.findings = report.findings.iter().map(|x| x.code.clone()).collect();
            checks.rules = CHECK_RULES;
            checks.basis = self.basis_of(vol.as_ref(), &checks);
            let mut new = skin.clone();
            new.base_slot = base_slot;
            if new_sha != skin.sha256 {
                std::fs::write(self.pac_path(&new_sha), &new_pac).map_err(|e| format!("Could not save the skin: {e}"))?;
                for kind in FILES_BESIDE {
                    if let (Some(from), Some(to)) = (self.picture_path(&skin.sha256, kind), self.picture_path(&new_sha, kind)) {
                        let _ = std::fs::rename(from, to);
                    }
                }
                let _ = std::fs::remove_file(self.pac_path(&skin.sha256));
                new.sha256 = new_sha;
                new.size = new_pac.len() as u64;
            }
            new.checks = checks;
            if !new.checks.usable() {
                new.enabled = false;
                new.replaces.remove(PPLUS);
            }
            if new.sha256 != skin.sha256 || new.enabled != skin.enabled || new.checks.verdict != skin.checks.verdict || new.checks.fits != skin.checks.fits {
                changed += 1;
            }
            self.skins[i] = new;
        }
        self.save()?;
        Ok(changed)
    }

    /// Changes a skin's entry.
    pub(crate) fn change(&mut self, sha256: &str, how: impl FnOnce(&mut LibrarySkin)) -> Result<(), String> {
        how(self.skins.iter_mut().find(|s| s.sha256 == sha256).ok_or("No such skin")?);
        self.save()
    }

    /// Renames a skin.
    pub fn rename(&mut self, sha256: &str, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err("Invalid name".into());
        }
        self.skins
            .iter_mut()
            .find(|s| s.sha256 == sha256)
            .ok_or("No such skin")?
            .name = name.to_string();
        self.save()
    }

    /// Adds skins of another library (looked.rs), these or all: what is here of them now.
    pub fn take(&mut self, from: &Library, shas: Option<&[String]>) -> Result<Vec<LibrarySkin>, String> {
        let mut out = Vec::new();
        ppo_common::fs_stat::create_dir_all(self.files()).map_err(|e| format!("Could not make the skins folder: {e}"))?;
        for skin in from.all().iter().filter(|s| shas.is_none_or(|w| w.contains(&s.sha256))) {
            if self.get(&skin.sha256).is_none() {
                std::fs::copy(from.pac_path(&skin.sha256), self.pac_path(&skin.sha256)).map_err(|e| format!("Could not save the skin: {e}"))?;
                for kind in FILES_BESIDE {
                    if let (Some(a), Some(b)) = (from.picture_path(&skin.sha256, kind), self.picture_path(&skin.sha256, kind)) {
                        let _ = std::fs::copy(a, b);
                    }
                }
                self.skins.push(LibrarySkin { added_at: now_ms(), ..skin.clone() });
            }
            out.extend(self.get(&skin.sha256).cloned());
        }
        self.save()?;
        Ok(out)
    }

    /// Removes these skins and their files.
    pub fn remove_all(&mut self, shas: &[String]) -> Result<(), String> {
        let gone: Vec<String> = self.skins.iter().filter(|s| shas.contains(&s.sha256)).map(|s| s.sha256.clone()).collect();
        for sha in &gone {
            self.remove(sha)?;
        }
        Ok(())
    }

    /// Removes a skin and its files.
    pub fn remove(&mut self, sha256: &str) -> Result<(), String> {
        let Some(at) = self.skins.iter().position(|s| s.sha256 == sha256) else { return Ok(()) };
        let gone = self.skins.remove(at);
        for sha in gone.was.iter().filter(|w| valid_sha(w) && self.get(w).is_none()).chain([&gone.sha256]) {
            self.remove_files(sha);
        }
        self.save()
    }

    /// The skins that are extra costumes of Project+, in the order they were added.
    fn extras(&self) -> Vec<SlotRequest> {
        let extra = |s: &&LibrarySkin| s.enabled && s.build == PPLUS && !s.replaces.contains_key(PPLUS);
        self.skins.iter().filter(extra).map(LibrarySkin::slot_request).collect()
    }

    /// How many more skins like each one Project+ has room for on `card`, on top of its own costumes. (Nothing
    /// without the card.)
    pub fn extra_room(&self, card: &Path) -> BTreeMap<String, usize> {
        let Ok(vol) = Fat32Volume::open(card) else { return BTreeMap::new() };
        let on = self.extras();
        let fighters = read_fighters(&vol, self.skins.iter().map(|s| s.kind));
        // (The same for each skin that stands for the same costume.)
        let mut known: BTreeMap<(u32, u32), usize> = BTreeMap::new();
        let mut out = BTreeMap::new();
        for s in self.skins.iter().filter(|s| fighters.contains_key(&s.kind)) {
            let room = *known.entry((s.kind, s.base_slot)).or_insert_with(|| {
                let more = std::iter::repeat_n(s.slot_request(), MAX_SLOTS);
                let all: Vec<SlotRequest> = on.iter().cloned().chain(more).collect();
                let own = all.len() - MAX_SLOTS;
                place(&fighters, &all)[own..].iter().filter(|p| p.1.is_ok()).count()
            });
            out.insert(s.sha256.clone(), room);
        }
        out
    }

    /// Turns off the skins that are on but that Project+ has no room for: they don't show in the game.
    pub fn drop_unplaced(&mut self, card: &Path) -> Result<usize, String> {
        let on = self.extras();
        if on.is_empty() {
            return Ok(0);
        }
        let vol = Fat32Volume::open(card).map_err(|e| format!("Could not read the SD card: {e}"))?;
        let placed = place(&read_fighters(&vol, on.iter().map(|r| r.kind)), &on);
        let full: Vec<String> = placed.into_iter().filter(|p| p.1 == Err(PlaceError::Full)).map(|p| p.0).collect();
        if !full.is_empty() {
            for s in self.skins.iter_mut().filter(|s| full.contains(&s.sha256)) {
                (s.enabled, s.slot, s.file_no) = (false, None, None);
            }
            self.save()?;
        }
        Ok(full.len())
    }

    /// The skins on in Project+ in the place of one of its costumes, and the number of its file.
    pub fn replacing(&self) -> Vec<(&LibrarySkin, u32)> {
        self.skins.iter().filter(|s| s.enabled).filter_map(|s| Some((s, *s.replaces.get(PPLUS)?))).collect()
    }

    /// Works out every extra skin's CSS slot and file number on `card` (in the order they were
    /// added) and saves them: what the game will have at its next start. Answers the placements.
    pub fn assign(
        &mut self,
        card: &Path,
    ) -> Result<(BTreeMap<u32, CardFighter>, Vec<Placement>), String> {
        let vol =
            Fat32Volume::open(card).map_err(|e| format!("Could not read the SD card: {e}"))?;
        let requests = self.extras();
        let fighters = read_fighters(&vol, requests.iter().map(|r| r.kind));
        let placed: BTreeMap<String, Result<Placement, PlaceError>> =
            place(&fighters, &requests).into_iter().collect();
        let mut out = Vec::new();
        for s in self.skins.iter_mut() {
            match placed.get(&s.sha256) {
                Some(Ok(p)) => {
                    s.slot = Some(p.slot);
                    s.file_no = Some(p.file_no);
                    out.push(p.clone());
                }
                _ => {
                    s.slot = None;
                    s.file_no = None;
                }
            }
        }
        self.save()?;
        Ok((fighters, out))
    }

    /// A skin's pictures, read back.
    pub fn pictures(&self, sha256: &str) -> [Option<Image>; 3] {
        ["csp", "stc", "bp"].map(|k| {
            self.picture_path(sha256, k)
                .and_then(|p| std::fs::read(p).ok())
                .and_then(|b| decode_png(&b).ok())
        })
    }
}

/// Within what the game's memory holds for a costume of the fighter `kind` (skin_check's limit), as far as the
/// file goes: what its model takes on top is the verdict's to say.
fn fits_fighter(kind: u32, unpacked: u64) -> bool {
    by_kind(kind).and_then(|f| skin_check::max_memory(f.cosmetic)).is_some_and(|max| unpacked <= max as u64)
}

/// The checks of a skin of `kind` standing for base slot `base_slot`, against the card's costume
/// of that slot (`vol`: the card; none, Unknown).
pub fn check(
    vol: Option<&Fat32Volume>,
    kind: u32,
    base_slot: u32,
    bones: &[crate::costume_check::Bone],
    unpacked: u64,
) -> SkinChecks {
    let Some(vol) = vol else {
        return SkinChecks {
            bones: BoneCheck::Unknown,
            unpacked,
            fits: fits_fighter(kind, unpacked),
            verdict: None,
            findings: Vec::new(),
            rules: CHECK_RULES,
            basis: 0,
        };
    };
    let stock_bones = read_fighter(vol, PPLUS_ROOT, kind).ok().and_then(|f| {
        let no = f.list.get(base_slot as usize).or(f.list.first())?.1;
        let file = vol
            .read_file(&costume_file_path(PPLUS_ROOT, kind, u32::from(no))?)
            .ok()?;
        read_costume(&file).ok()
    });
    SkinChecks {
        bones: stock_bones
            .map(|s| compare_bones(bones, &s.bones))
            .unwrap_or(BoneCheck::Unknown),
        unpacked,
        fits: fits_fighter(kind, unpacked),
        verdict: None,
        findings: Vec::new(),
        rules: CHECK_RULES,
        basis: 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fighters::FIGHTERS;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("skins-library-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        p
    }

    fn found(variant: &str, tx: f32) -> Found {
        Found {
            fighter: &FIGHTERS[0],
            variant: variant.into(),
            path: format!("FitMario{variant}.pac"),
            // (skin_check's fixture: pack.rs's checks pass it; `tx` moves the hip.)
            pac: {
                let mut b = skin_check::fixtures::bones(3);
                b[2].x = tx;
                skin_check::fixtures::lz11_literals(&skin_check::fixtures::costume(&b, (tx * 10.0) as u8))
            },
            melee: None,
            csp: Some(Image {
                width: 2,
                height: 2,
                rgba: vec![9; 16],
            }),
            stc: None,
            bp: None,
        }
    }

    /// The same mod on two machines has an id in common, also when the file each game loads differs.
    #[test]
    fn a_skins_ids() {
        let dir = tmp("ids");
        let mut lib = Library::open(&dir);
        let source = |file_id| SkinSource::Gamebanana { mod_id: 1, file_id, page: String::new() };
        let mut skin = lib.add(vec![found("Gold", 1.0)], None, source(5), "Gold").unwrap().added.remove(0);
        let ids = skin.ids();
        assert_eq!(ids.len(), 3 * ID_CHARS);
        assert!(ids.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert_eq!(&ids[..ID_CHARS], &skin.sha256[..ID_CHARS]);
        assert_eq!(ids[ID_CHARS..2 * ID_CHARS], sha256_hex(&found("Gold", 1.0).pac)[..ID_CHARS]);
        let download = ids[2 * ID_CHARS..].to_owned();
        // A skin of a library from before `file_sha256`.
        skin.file_sha256 = None;
        assert_eq!(skin.ids(), format!("{}{download}", &skin.sha256[..ID_CHARS]));
        // Another download, another costume of the same one, and a file of the player's own.
        skin.source = source(6);
        assert!(!skin.ids().ends_with(&download));
        skin.source = source(5);
        skin.origin = Some("FitMario03.pac".into());
        assert!(!skin.ids().ends_with(&download));
        skin.source = SkinSource::File;
        assert_eq!(skin.ids(), skin.sha256[..ID_CHARS]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn adds_lists_and_removes() {
        let dir = tmp("add");
        let mut lib = Library::open(&dir);
        let r = lib
            .add(
                vec![found("Gold", 1.0), found("Metal", 2.0)],
                None,
                SkinSource::File,
                "Metal Mario",
            )
            .unwrap();
        assert_eq!(r.added.len(), 2);
        assert_eq!(r.added[0].name, "Metal Mario (Gold)");
        assert_eq!(r.added[1].name, "Metal Mario");
        assert_eq!((r.added[0].fighter, r.added[0].kind), (0, 0));
        assert!(r.added[0].has_csp && !r.added[0].has_stc);
        // Without a card the skeleton is not known: offline only (never used online).
        assert_eq!(r.added[0].checks.bones, BoneCheck::Unknown);
        assert_eq!(r.added[0].checks.verdict, Some(Verdict::OfflineOnly));
        assert_eq!(r.added[0].checks.findings, ["noCard"]);
        assert!(!r.added[0].checks.online());
        assert_eq!(r.added[0].origin.as_deref(), Some("FitMarioGold.pac"));
        lib.set_enabled(&r.added[0].sha256, true).unwrap();
        lib.set_enabled(&r.added[0].sha256, false).unwrap();
        // The same file again is the same skin.
        let again = lib
            .add(vec![found("Gold", 1.0)], None, SkinSource::File, "")
            .unwrap();
        assert_eq!(again.added[0].sha256, r.added[0].sha256);
        assert_eq!(lib.all().len(), 2);
        // Saved and read back.
        let lib2 = Library::open(&dir);
        assert_eq!(lib2.all(), lib.all());
        assert!(ppo_common::fs_stat::is_file(lib2.pac_path(&r.added[1].sha256)));
        lib.remove(&r.added[1].sha256).unwrap();
        assert!(!ppo_common::fs_stat::exists(lib.pac_path(&r.added[1].sha256)));
        assert_eq!(Library::open(&dir).all().len(), 1);
        let none = lib.add(vec![], None, SkinSource::File, "").unwrap();
        assert_eq!(none.refused, vec![ImportRefusal::NoCostume]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sixty_four_skins_on_a_game_at_most() {
        let dir = tmp("most");
        let mut lib = Library::open(&dir);
        let found: Vec<Found> = (0..=MAX_SKINS_ON).map(|i| found(&format!("S{i}"), i as f32 / 10.0)).collect();
        let shas: Vec<String> = lib.add(found, None, SkinSource::File, "").unwrap().added.into_iter().map(|s| s.sha256).collect();
        assert_eq!(lib.all().len(), MAX_SKINS_ON + 1);
        let (last, first) = (&shas[MAX_SKINS_ON], &shas[..MAX_SKINS_ON]);
        for (i, sha) in first.iter().enumerate() {
            lib.set_enabled(sha, true).unwrap();
            lib.set_replace(sha, "cobalt-x", Some(i as u32)).unwrap();
        }
        assert_eq!(lib.set_enabled(last, true).unwrap_err(), TOO_MANY_ON);
        assert_eq!(lib.set_replace(last, "cobalt-x", Some(90)).unwrap_err(), TOO_MANY_ON);
        assert!(!lib.get(last).unwrap().enabled);
        // On already, in another skin's place, in another game, or once one is off: fine.
        lib.set_enabled(&first[0], true).unwrap();
        lib.set_replace(last, "cobalt-x", Some(3)).unwrap();
        assert!(!lib.get(&first[3]).unwrap().replaces.contains_key("cobalt-x"));
        lib.set_replace(last, "vbrawl", Some(0)).unwrap();
        lib.set_enabled(&first[0], false).unwrap();
        lib.set_enabled(last, true).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_skins_are_on_while_there_is_room() {
        use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
        let dir = tmp("new-on");
        ppo_common::fs_stat::create_dir_all(&dir).unwrap();
        // A card whose Mario has two slots left.
        let card = dir.join("sd.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        let mut masq = [0, 0].repeat(MAX_SLOTS - 2);
        masq.extend([0x0c, 0]);
        vol.write_file(&crate::costume_slots::masq_path(PPLUS_ROOT, 0).unwrap(), &masq).unwrap();
        vol.close().unwrap();
        let mut lib = Library::open(&dir);
        let mut add = |lib: &mut Library, which: &[u8]| {
            let found = which.iter().map(|i| found(&format!("S{i}"), f32::from(*i))).collect();
            let r = lib.adding(&card, |lib| lib.add(found, Some(&card), SkinSource::File, "")).unwrap();
            r.added.iter().map(|s| (s.sha256.clone(), s.enabled)).collect::<Vec<_>>()
        };
        let on = |skins: &[(String, bool)]| skins.iter().map(|s| s.1).collect::<Vec<_>>();
        let first = add(&mut lib, &[1]);
        assert_eq!(on(&first), [true]);
        // One turned off stays off when it is brought in again.
        lib.set_enabled(&first[0].0, false).unwrap();
        assert_eq!(on(&add(&mut lib, &[1])), [false]);
        // As many of several as fit, and none once the fighter is full.
        assert_eq!(on(&add(&mut lib, &[2, 3, 4])), [true, true, false]);
        assert_eq!(on(&add(&mut lib, &[5])), [false]);
        assert_eq!(lib.drop_unplaced(&card).unwrap(), 0);
        assert_eq!(Library::open(&dir).all(), lib.all());
        // Without a card, up to what a game can have.
        let mut other = Library::open(&dir.join("other"));
        let many: Vec<Found> = (0..=MAX_SKINS_ON).map(|i| found(&format!("S{i}"), i as f32 / 10.0)).collect();
        let r = other.adding(Path::new(""), |lib| lib.add(many, None, SkinSource::File, "")).unwrap();
        assert_eq!(r.added.iter().filter(|s| s.enabled).count(), MAX_SKINS_ON);
        assert!(!r.added[MAX_SKINS_ON].enabled);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_manifest_is_kept_aside() {
        let dir = tmp("bad");
        ppo_common::fs_stat::create_dir_all(dir.join("skins")).unwrap();
        std::fs::write(dir.join("skins/library.json"), b"{ not json").unwrap();
        assert!(Library::open(&dir).all().is_empty());
        assert!(ppo_common::fs_stat::is_file(dir.join("skins/library.json.bad")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_a_skin_by_slot_and_file_number() {
        let dir = tmp("slots");
        let mut lib = Library::open(&dir);
        let r = lib
            .add(vec![found("Gold", 1.0)], None, SkinSource::File, "")
            .unwrap();
        let sha = r.added[0].sha256.clone();
        // As a game start leaves it.
        let s = lib.skins.iter_mut().find(|s| s.sha256 == sha).unwrap();
        s.enabled = true;
        s.slot = Some(18);
        s.file_no = Some(50);
        assert_eq!(
            lib.skin_for_slot(PPLUS, 0, 18).map(|s| s.sha256),
            Some(sha.clone())
        );
        assert_eq!(
            lib.skin_for_file_no(PPLUS, 0, 50).map(|s| s.sha256),
            Some(sha.clone())
        );
        assert!(lib.skin_for_slot(PPLUS, 0, 17).is_none());
        assert!(lib.skin_for_slot("cobalt", 0, 18).is_none());
        assert_eq!(lib.enabled(PPLUS).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn checks_again_once_the_card_shows_the_stock_skeleton() {
        use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
        let dir = tmp("recheck");
        let mut lib = Library::open(&dir);
        let r = lib.add(vec![found("Gold", 1.0), found("Metal", 2.0)], None, SkinSource::File, "").unwrap();
        assert!(r.added.iter().all(|s| s.checks.findings == ["noCard"] && s.checks.rules == CHECK_RULES));
        // Still no card: nothing to check against.
        assert_eq!(lib.recheck(None).unwrap(), 0);
        // A card whose Mario has Gold's skeleton.
        let card = dir.join("sd.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        vol.write_file(&crate::costume_slots::masq_path(PPLUS_ROOT, 0).unwrap(), &[0, 0, 0x0c, 0]).unwrap();
        let mut bones = skin_check::fixtures::bones(3);
        bones[2].x = 1.0;
        let stock = skin_check::fixtures::lz11_literals(&skin_check::fixtures::costume(&bones, 0));
        vol.write_file(&costume_file_path(PPLUS_ROOT, 0, 0).unwrap(), &stock).unwrap();
        vol.close().unwrap();
        assert_eq!(lib.recheck(Some(&card)).unwrap(), 1);
        let gold = lib.get(&r.added[0].sha256).unwrap();
        assert_eq!(gold.checks.verdict, Some(Verdict::Safe));
        assert_eq!(gold.checks.basis, 1);
        let metal = lib.get(&r.added[1].sha256).unwrap();
        assert_eq!(metal.checks.findings, ["skeleton"]);
        // Checked once: the same card again changes nothing, and it is kept.
        assert_eq!(lib.recheck(Some(&card)).unwrap(), 0);
        assert_eq!(Library::open(&dir).get(&r.added[0].sha256).unwrap().checks.verdict, Some(Verdict::Safe));
        // On a Project+ card a costume that is not Project+'s own is no stock one.
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        vol.write_file("/Project+/NETPLAY.GCT", b"codes").unwrap();
        vol.close().unwrap();
        let mut other = Library::open(&dir.join("other"));
        let r2 = other.add(vec![found("Gold", 1.0)], Some(&card), SkinSource::File, "").unwrap();
        assert_eq!((r2.added[0].checks.verdict, r2.added[0].checks.findings.clone()), (Some(Verdict::OfflineOnly), vec!["noCard".to_string()]));
        // Skins checked under older rules are checked again.
        lib.skins[1].checks.rules = 0;
        lib.skins[1].checks.fits = false;
        assert_eq!(lib.recheck(Some(&card)).unwrap(), 1);
        assert!(lib.skins[1].checks.fits);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
