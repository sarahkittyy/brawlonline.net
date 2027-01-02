//! The Skins page's library endpoints (docs/design/skins-library.md): the player's own skins
//! (library.rs), the Install list (listing.rs), thumbnails (thumbnail_service.rs), and the card list
//! a Dolphin starts with (`card_list`; card_list.rs), with Project+'s overlay (`play_overlay`).

use crate::art::{picture_of, KINDS};
use crate::art_service::{self, Art, ArtDeps, ArtService};
use crate::build_online::{online_in, slots_in, turn_on};
use crate::card_costumes::online_costumes;
use crate::build_pictures::costumes_shown;
use crate::card_list::{write_list, BuildCard, ListUse, PlayerFiles, VANILLA};
use crate::checked::Checked;
use crate::card_overlay::{play_room, write_play_overlay, CardFile, VirtualFile};
use crate::costume_slots::costume_file_no;
use crate::extra_slots::{overlay_files, read_fighter, replace_pictures, Placement, ReplacedLook, SkinData, PPLUS_ROOT};
use crate::fighters::{by_cosmetic, by_kind, missing_from, Fighter};
use crate::import::{find_skins, ArchiveFile, Found};
use crate::installs::{turn_of, Installs, Looking, Telling};
use crate::ipc::*;
use crate::library::{ImportRefusal, ImportResult, Library, LibrarySkin, OnCostume, SkinSource, MAX_SKINS_ON, PPLUS};
use crate::looked;
use crate::own_mods::{own_id, source_of_id, OwnMods, BRAWL_ONLINE};
use crate::texture_skins;
use crate::stock_pictures::StockPictures;
use crate::listing::{gamebanana_about, gamebanana_downloads, gamebanana_item, gamebanana_mod, readable_name, Gamebanana, ListingFile, ListingQuery, ListingSort, SkinListing, MAX_DOWNLOAD};
use crate::nucleus::{count_install, fetch_nucleus, nucleus_about, nucleus_id, nucleus_item, post_of, Nucleus, NUCLEUS};
use crate::sites::Sites;
use crate::online::play_files::{self, OnlineSkin};
use crate::online::{online_files, pictures};
use crate::pack::DiscRead;
use crate::replace::{default_slot, named_number, BuildCostumes, ReplaceSlot};
use ppo_mod_pack::sources::{fetch_link, parse_source, OnBytes, SourceRef};
use ppo_mod_pack::verify::Verdict;
use crate::thumbnail_service::{ThumbDeps, ThumbnailService};
use base64::Engine;
use ppo_core::Scope;
use ppo_ipc::{Events, IpcError, Registry};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use serde::Deserialize;
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::btree_map::{BTreeMap, Entry};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub mod shared;

const LOG: Scope = Scope::new("skins/library");

/// Whether Play's Project+ gets the library's skins. On: the lock-in carries the stock slot an extra
/// slot stands for, so another machine never looks for a costume it doesn't have, and a skin only
/// this player has shows on this machine alone (harness test_skin_online.py: 0 desyncs).
/// `PPO_SKINS_IN_GAME=0` turns it off.
pub fn skins_in_game() -> bool {
    std::env::var("PPO_SKINS_IN_GAME").map_or(true, |v| v != "0")
}

/// Writes the list of `builds`' cards a Dolphin starts with, for `use_` (card_list.rs), and answers its
/// file. `more`: the player's other files for a build's card (their music).
pub fn card_list(
    user_data: &Path,
    online_dir: &Path,
    builds: &[BuildCard],
    use_: ListUse,
    more: &dyn Fn(&BuildCard) -> PlayerFiles,
) -> Result<PathBuf, String> {
    let pplus = |build: &BuildCard, out: &Path, more: &PlayerFiles| {
        let mut more = more.clone();
        if use_ != ListUse::Training {
            // Costumes another tool put on the card, with the bones every other player's have.
            match online_costumes(user_data, &build.card, disc_of_settings().as_ref()) {
                Ok(files) if files.is_empty() => {}
                Ok(files) => {
                    LOG.info(format!("Play: {} costumes of the card's own put right for online play", files.len()));
                    more.files.extend(files);
                }
                Err(e) => LOG.error(format!("Play: the card's costumes were not checked: {e}")),
            }
        }
        match use_ {
            ListUse::Play { .. } => play_overlay(user_data, &build.card, online_dir, out, &more),
            ListUse::Replays { .. } | ListUse::Renders => replay_overlay(user_data, &build.card, online_dir, out, &more),
            _ => make_overlay(user_data, &build.card, out, &more).map(|made| made.is_some()),
        }
    };
    write_list(user_data, &open_library(user_data), builds, disc_of_settings().as_ref(), use_, &pplus, more)
}

/// The overlay Play starts Project+ with, written to `out`: the enabled
/// skins in extra slots of `card` or in its costumes' places (while [`skins_in_game`]), and under the names the game plugin's tag
/// records open online (online::play_files). `Online/skins.json` in `online_dir` tells the game of
/// those slots. `more` goes on the card with them. False when there is nothing to add.
pub fn play_overlay(user_data: &Path, card: &Path, online_dir: &Path, out: &Path, more: &PlayerFiles) -> Result<bool, String> {
    tell_game(make_overlay(user_data, card, out, more), online_dir)
}

/// [`play_overlay`] for replays and watched games: nothing is picked there, so the skins get no extra slots, only
/// the files the game opens for a player who played in one (§8.1), and those in a costume's place.
fn replay_overlay(user_data: &Path, card: &Path, online_dir: &Path, out: &Path, more: &PlayerFiles) -> Result<bool, String> {
    let library = open_library(user_data).only_read();
    let made = if skins_in_game() && library.all().iter().any(|s| s.enabled) {
        skins_overlay(user_data, card, out, more, library, false)
    } else {
        without_skins(card, out, more)
    };
    tell_game(made, online_dir)
}

/// Writes `Online/skins.json` in `online_dir` for the overlay `made`. False when there is none.
fn tell_game(made: Result<Option<play_files::PlayFiles>, String>, online_dir: &Path) -> Result<bool, String> {
    // (Also without skins, or when they can't be used: the last start's slots go.)
    let none = play_files::PlayFiles::default();
    let told = made.as_ref().ok().and_then(|m| m.as_ref()).unwrap_or(&none);
    online_files::write_skins_file(online_dir, &told.own, &told.replaced).map_err(|e| format!("Could not write skins.json: {e}"))?;
    Ok(made?.is_some())
}

/// An overlay with `more` alone; None when that is nothing.
fn without_skins(card: &Path, out: &Path, more: &PlayerFiles) -> Result<Option<play_files::PlayFiles>, String> {
    if more.is_empty() {
        return Ok(None);
    }
    write_play_overlay(card, &more.files, &more.hosted, out).map(|()| Some(play_files::PlayFiles::default()))
}

/// Writes [`play_overlay`]'s file; the skins in it.
fn make_overlay(user_data: &Path, card: &Path, out: &Path, more: &PlayerFiles) -> Result<Option<play_files::PlayFiles>, String> {
    let mut library = open_library(user_data);
    // Skins added before the card or the disc could show their skeleton, or under older rules.
    match library.recheck(Some(card)) {
        Ok(0) => {}
        Ok(n) => LOG.info(format!("Play: {n} skins checked again")),
        Err(e) => LOG.warn(format!("Play: skins not checked again: {e}")),
    }
    if !skins_in_game() || !library.all().iter().any(|s| s.enabled) {
        return without_skins(card, out, more);
    }
    match library.drop_unplaced(card)? {
        0 => {}
        n => LOG.warn(format!("Play: no room for {n} skins, turned off")),
    }
    skins_overlay(user_data, card, out, more, library, true)
}

/// Writes the overlay with the skins of `library` that are on; `extra_slots`: they can be picked too.
fn skins_overlay(
    user_data: &Path,
    card: &Path,
    out: &Path,
    more: &PlayerFiles,
    mut library: Library,
    extra_slots: bool,
) -> Result<Option<play_files::PlayFiles>, String> {
    let (fighters, placements) = library.assign(card)?;
    let vol = open_card(card)?;
    let mut files = Vec::new();
    if extra_slots {
        let skins: Vec<SkinData> = placements.iter().map(|p| skin_data(&library, p)).collect::<Result<_, _>>()?;
        files = overlay_files(&vol, PPLUS_ROOT, &fighters, &skins, disc_of_settings().as_ref())?;
        LOG.info(format!("Play: {} skins in extra slots ({} files)", skins.len(), files.len()));
    }
    let replaced = replace_costumes(&library, &vol, &mut files, true, |_, _| true)?;
    if files.is_empty() && placements.is_empty() {
        return without_skins(card, out, more);
    }
    // The same skins under their marker names, for online matches, with CARD_MARGIN left for the game's own
    // writes (or a quarter of what is free on a fuller card, one that can't be made larger).
    let free = play_room(card)?;
    let extra: u64 = files.iter().map(|f| f.data.len() as u64).sum();
    let room = free.saturating_sub(extra + more.size() + play_files::CARD_MARGIN.min(free / 4));
    let dir = pictures::pictures_dir(user_data);
    library_pictures(&library, &dir);
    let mut costumes = Costumes::default();
    let mut placed = Vec::new();
    for p in placements {
        if let Some(skin) = library.get(&p.sha256) {
            placed.push((p, costumes.online_skin(&library, &vol, skin.clone(), None)?));
        }
    }
    let replaced: Vec<_> = replaced
        .into_iter()
        .map(|(skin, no, css)| Ok((costumes.online_skin(&library, &vol, skin, Some(no))?, css)))
        .collect::<Result<_, String>>()?;
    let play = play_files::plan(PPLUS_ROOT, &placed, &replaced, &|sha| library.pac_path(sha), &|sha| pictures::host_path(&dir, sha), room);
    // (A skin in a costume's place goes before what the card's own costume there would be.)
    let taken: std::collections::HashSet<String> = files.iter().map(|f| f.path.to_lowercase()).collect();
    files.extend(play.files.iter().cloned());
    files.extend(more.files.iter().filter(|f| !taken.contains(&f.path.to_lowercase())).cloned());
    let hosted: Vec<_> = play.virtual_files.iter().chain(&more.hosted).cloned().collect();
    write_play_overlay(card, &files, &hosted, out)?;
    LOG.info(format!("Play: {} of {} skins show online", play.virtual_files.len() + play.files.len(), play.own.len() + replaced.len()));
    log_skins(out, skins_text(&library, &play));
    Ok(Some(play))
}

/// The skins of a game start, one a line, for bug reports: the fighter, the slot, the name, where it came from, and
/// whether it shows online (else why not). The game's own log names a skin by its slot and the first part of its ids.
fn skins_text(library: &Library, play: &play_files::PlayFiles) -> Vec<String> {
    let line = |kind: u32, slot: u32, ids: &str, place: String, online: bool| {
        let skin = library.get(play.skins.get(&(kind, slot))?)?;
        let fighter = by_kind(kind).map_or("?", |f| f.name);
        let from = match &skin.source {
            SkinSource::Gamebanana { mod_id, file_id, .. } => format!("GameBanana mod {mod_id} file {file_id}"),
            SkinSource::File => "a file".to_string(),
            SkinSource::Url { .. } => "a link".to_string(),
        };
        let shows = match (online, skin.checks.online()) {
            (true, _) => "online".to_string(),
            (false, true) => "offline only: no room on the card".to_string(),
            (false, false) => format!("offline only: {}", skin.checks.findings.join(", ")),
        };
        let id: String = ids.chars().take(12).collect();
        Some(format!("{fighter} {place} ({id}) \"{}\", {from}, {shows}", skin.name))
    };
    let own = play.own.iter().filter_map(|o| line(o.kind, o.slot, &o.ids, format!("slot {}", o.slot), o.online));
    let replaced = play.replaced.iter().filter_map(|r| {
        let seen = r.base_slot.map(|b| format!(", costume {b} to the others")).unwrap_or_default();
        line(r.kind, r.slot, &r.ids, format!("slot {} in the place of costumes {:?}{seen}", r.slot, r.costumes), true)
    });
    own.chain(replaced).collect()
}

/// `lines` in the log for the overlay `out`, when they aren't what it had last. Warnings, as the log file of a release
/// keeps nothing below.
fn log_skins(out: &Path, lines: Vec<String>) {
    static LAST: std::sync::Mutex<BTreeMap<PathBuf, Vec<String>>> = std::sync::Mutex::new(BTreeMap::new());
    let mut last = LAST.lock().unwrap();
    if last.get(out) == Some(&lines) {
        return;
    }
    LOG.warn(format!("{} skins in the game ({})", lines.len(), out.file_stem().unwrap_or_default().to_string_lossy()));
    for line in &lines {
        LOG.warn(format!("  {line}"));
    }
    last.insert(out.to_path_buf(), lines);
}

/// The skins on a card for a real Wii ([`console_files`]).
pub struct ConsoleSkins {
    pub files: Vec<CardFile>,
    /// Those that are the library's as they are.
    pub hosted: Vec<VirtualFile>,
    /// How many are on it.
    pub on: usize,
    /// The names of those that found no slot or costume there, or are too large to load in a match in a costume's place.
    pub left_out: Vec<String>,
}

/// The largest packed costume a Wii can load in an online match. Zelda and Sheik load theirs as they change into each
/// other, and what the plugin leaves free to unpack it in is `Costume` in game-code/PPOnline/source/wii/rb_mem.cpp
/// (0x10d000) less the heap's own headers. Every other costume loads before the match, when there is more room.
const WII_MATCH_STORED: usize = 0x10_CE00;

/// Whether a Wii has the room for this costume of fighter `kind`. (A plain file isn't unpacked, so it needs none.)
fn loads_on_wii(kind: u32, data: &[u8], online: bool) -> bool {
    !online || !matches!(kind, 0x0e | 0x0f) || data.starts_with(b"ARC\0") || data.len() <= WII_MATCH_STORED
}

/// The file on a Wii's card that tells the plugin of its extra slots (skins.cpp readCard).
pub const WII_SLOTS: &str = "/Project+/pf/plugins/bo-skins.bin";

/// Which card for a real Wii the skins are for ([`console_files`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConsoleCard {
    /// With Brawl Online.
    pub online: bool,
    /// Skins can have extra costume slots there: without Brawl Online, or with a plugin that reads [`WII_SLOTS`]. One from
    /// before would give the other player the number of a slot they don't have.
    pub slots: bool,
}

/// The files that put the skins that are on in Project+ on a card for a real Wii: in extra slots as on this PC, or in the
/// place of the costume the player put them in. Without extra slots there every skin takes a costume's place, one that is
/// still free. `choices`: another profile's skins than those on now. The library stays as it is.
pub fn console_files(user_data: &Path, card: &Path, to: ConsoleCard, choices: Option<&[crate::library::choices::SkinChoice]>) -> Result<ConsoleSkins, String> {
    let online = to.online;
    let mut library = open_library(user_data).only_read();
    if let Err(e) = library.recheck(Some(card)) {
        LOG.warn(format!("Wii: skins not checked again: {e}"));
    }
    if let Some(choices) = choices {
        library.choose(choices)?;
    }
    let wanted: Vec<LibrarySkin> = library.all().iter().filter(|s| s.enabled).cloned().collect();
    let mut out = ConsoleSkins { files: Vec::new(), hosted: Vec::new(), on: 0, left_out: Vec::new() };
    if wanted.is_empty() {
        return Ok(out);
    }
    let vol = open_card(card)?;
    let mut costumes = Costumes::default();
    let mut placements = Vec::new();
    if to.slots {
        let (fighters, placed) = library.assign(card)?;
        let skins: Vec<SkinData> = placed.iter().map(|p| skin_data(&library, p)).collect::<Result<_, _>>()?;
        out.files = overlay_files(&vol, PPLUS_ROOT, &fighters, &skins, disc_of_settings().as_ref())?;
        placements = placed;
    } else {
        for skin in wanted.iter().filter(|s| !s.replaces.contains_key(PPLUS)) {
            let of = costumes.of(&vol, skin.kind)?;
            let pac = std::fs::read(library.pac_path(&skin.sha256)).map_err(|e| e.to_string())?;
            let taken = library.replaced(PPLUS, skin.fighter, &skin.sha256);
            let mut slots = of.costumes.slots(&pac);
            slots.retain(|s| (s.online || !online) && !taken.contains(&s.no));
            let named = by_kind(skin.kind).and_then(|f| named_number(skin.origin.as_deref(), f));
            if let Some(no) = default_slot(&slots, named, &taken) {
                library.set_replace(&skin.sha256, PPLUS, Some(no))?;
            }
        }
    }
    let replaced = replace_costumes(&library, &vol, &mut out.files, online, |kind, data| loads_on_wii(kind, data, online))?;
    let is_on = |s: &LibrarySkin| placements.iter().any(|p| p.sha256 == s.sha256) || replaced.iter().any(|(r, _, _)| r.sha256 == s.sha256);
    out.left_out = wanted.iter().filter(|s| !is_on(s)).map(|s| s.name.clone()).collect();
    out.on = placements.len() + replaced.len();
    if online && to.slots {
        console_online(&library, &vol, &mut costumes, placements, replaced, &mut out)?;
    }
    Ok(out)
}

/// What the plugin on a Wii's card needs for the skins in matches online, as [`skins_overlay`] has it for a PC's: their
/// files under their markers, which costume the others see for each, and the pictures. (It doesn't know other players'
/// skins, so one in a costume's place needs this only when the others are to see another costume.)
fn console_online(
    library: &Library,
    vol: &Fat32Volume,
    costumes: &mut Costumes,
    placements: Vec<Placement>,
    replaced: Vec<(LibrarySkin, u32, Vec<u32>)>,
    out: &mut ConsoleSkins,
) -> Result<(), String> {
    let mut skin_of = |skin: LibrarySkin, place: Option<u32>| -> Result<OnlineSkin, String> {
        let mut of = costumes.online_skin(library, vol, skin, place)?;
        let loads = match &of.fitted {
            Some(data) => loads_on_wii(of.skin.kind, data, true),
            None => loads_on_wii(of.skin.kind, &std::fs::read(library.pac_path(&of.skin.sha256)).map_err(|e| e.to_string())?, true),
        };
        if !loads {
            LOG.warn(format!("Wii: {} is too large for a match online", of.skin.name));
            of.skin.checks.verdict = Some(Verdict::OfflineOnly);
        }
        Ok(of)
    };
    let mut placed = Vec::new();
    for p in placements {
        if let Some(skin) = library.get(&p.sha256) {
            placed.push((p, skin_of(skin.clone(), None)?));
        }
    }
    let mut seen_as_another = Vec::new();
    for (skin, no, css) in replaced.into_iter().filter(|(s, _, _)| s.fallback.is_some()) {
        seen_as_another.push((skin_of(skin, Some(no))?, css));
    }
    let play = play_files::plan(PPLUS_ROOT, &placed, &seen_as_another, &|sha| library.pac_path(sha), &|_| PathBuf::new(), u64::MAX);
    for ((kind, slot), sha) in &play.skins {
        let [_, stc, bp] = library.pictures(sha);
        if let Some(data) = pictures::console_file(stc.as_ref(), bp.as_ref())? {
            out.files.push(CardFile { path: format!("{PPLUS_ROOT}/pf/plugins/skins/{kind:02X}{slot:02X}.brres"), data });
        }
    }
    out.files.push(CardFile { path: WII_SLOTS.into(), data: slots_file(&play) });
    out.files.extend(play.files);
    out.hosted.extend(play.virtual_files);
    Ok(())
}

/// [`WII_SLOTS`]: "BOSK", how many, and for each slot what the plugin's map has (ppom.h SkinSlot).
fn slots_file(play: &play_files::PlayFiles) -> Vec<u8> {
    let own = play.own.iter().map(|o| [o.kind, o.slot, o.base_slot, u32::from(o.online), 0]);
    let replaced = play.replaced.iter().filter_map(|r| Some((r, r.base_slot?))).flat_map(|(r, base)| r.costumes.iter().map(move |c| [r.kind, *c, base, 1, r.slot]));
    let entries: Vec<[u8; 8]> = own.chain(replaced).take(MAX_SKINS_ON).map(|e| [e[0] as u8, e[1] as u8, e[2] as u8, e[3] as u8, e[4] as u8, 0, 0, 0]).collect();
    [&b"BOSK"[..], &(entries.len() as u32).to_be_bytes(), &entries.concat()].concat()
}

/// A placed skin's files out of the library.
fn skin_data(library: &Library, p: &Placement) -> Result<SkinData, String> {
    let pac = std::fs::read(library.pac_path(&p.sha256)).map_err(|e| e.to_string())?;
    let [csp, stc, bp] = library.pictures(&p.sha256);
    Ok(SkinData { placement: p.clone(), pac, csp, stc, bp })
}

/// Puts the skins that take the place of a costume of Project+'s in `files`, with their pictures. Everyone who
/// plays that costume has the skin here, so only skins that may show online there do (`online`), and only files
/// that `loads` (fighter, file) says yes to. Answers those skins, each with the costume's number and the CSS slots that show it.
fn replace_costumes(
    library: &Library,
    vol: &Fat32Volume,
    files: &mut Vec<CardFile>,
    online: bool,
    loads: impl Fn(u32, &[u8]) -> bool,
) -> Result<Vec<(LibrarySkin, u32, Vec<u32>)>, String> {
    let mut done = Vec::new();
    let mut looks = Vec::new();
    let mut costumes = Costumes::default();
    for (skin, no) in library.replacing() {
        let of = costumes.of(vol, skin.kind)?;
        let pac = std::fs::read(library.pac_path(&skin.sha256)).map_err(|e| e.to_string())?;
        match of.costumes.file_for(&pac, no) {
            Some((file, safe)) if (safe || !online) && loads(skin.kind, &file.data) => {
                files.push(file);
                let [csp, stc, bp] = library.pictures(&skin.sha256);
                done.push((skin.clone(), no, of.css_slots(no)));
                looks.push(ReplacedLook { kind: skin.kind, slots: of.css_slots(no), csp, stc, bp });
            }
            _ => LOG.warn(format!("Play: {} can't replace costume {no} of {}", skin.name, of.costumes.describe())),
        }
    }
    if !looks.is_empty() {
        LOG.info(format!("Play: {} costumes replaced", looks.len()));
    }
    replace_pictures(vol, PPLUS_ROOT, files, &looks)?;
    Ok(done)
}

/// A fighter's costume files in Project+, and the CSS slots that load them.
struct PplusCostumes {
    costumes: BuildCostumes,
    /// The number in the name of each CSS slot's file.
    files: Vec<u32>,
}

impl PplusCostumes {
    fn read(vol: &Fat32Volume, kind: u32) -> Result<PplusCostumes, String> {
        let fighter = by_kind(kind).ok_or("Unknown fighter")?;
        let list = read_fighter(vol, PPLUS_ROOT, kind)?.list;
        let files: Vec<u32> = list.iter().map(|p| costume_file_no(kind, u32::from(p.1))).collect();
        let only = files.iter().copied().collect();
        let costumes = BuildCostumes::read(vol, PPLUS_ROOT, fighter, disc_of_settings().as_ref(), Some(&only))?;
        Ok(PplusCostumes { costumes, files })
    }

    fn css_slots(&self, no: u32) -> Vec<u32> {
        (0..).zip(&self.files).filter(|(_, n)| **n == no).map(|(slot, _)| slot).collect()
    }

    /// Whether the other players may see `skin` (`pac`) as the costume of CSS slot `slot`. Their machines play the match
    /// with that costume's skeleton, so the skin must fit it, as to take its place. (One for offline play is on nobody's
    /// port online: any.)
    fn may_stand_for(&self, skin: &LibrarySkin, pac: &[u8], slot: u32) -> bool {
        self.files.get(slot as usize).is_some_and(|no| !skin.checks.online() || self.costumes.online_for(pac, *no).is_some())
    }
}

/// The fighters' costumes, each read once.
#[derive(Default)]
struct Costumes(BTreeMap<u32, PplusCostumes>);

impl Costumes {
    fn of(&mut self, vol: &Fat32Volume, kind: u32) -> Result<&PplusCostumes, String> {
        Ok(match self.0.entry(kind) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => e.insert(PplusCostumes::read(vol, kind)?),
        })
    }

    /// `skin` for this start's online matches: fitted to the costume the others see, the one the player chose or else
    /// costume `place`, which it has the place of. The choice is left out when it can't be that (any more: the card has
    /// another Project+, or the skin was fitted again).
    fn online_skin(&mut self, library: &Library, vol: &Fat32Volume, mut skin: LibrarySkin, place: Option<u32>) -> Result<OnlineSkin, String> {
        if !skin.checks.online() || (skin.fallback.is_none() && place.is_none()) {
            return Ok(OnlineSkin { skin, fitted: None });
        }
        let of = self.of(vol, skin.kind)?;
        let pac = std::fs::read(library.pac_path(&skin.sha256)).map_err(|e| e.to_string())?;
        let mut file = skin.fallback.and_then(|slot| of.costumes.online_for(&pac, *of.files.get(slot as usize)?));
        if let (Some(slot), None) = (skin.fallback, &file) {
            LOG.warn(format!("Play: the others can't see {} as costume {slot}", skin.name));
            skin.fallback = None;
        }
        if file.is_none() {
            file = place.and_then(|no| of.costumes.online_for(&pac, no));
        }
        let fitted = match file {
            Some(Cow::Owned(fitted)) => Some(fitted),
            _ => None,
        };
        Ok(OnlineSkin { skin, fitted })
    }
}

fn open_card(card: &Path) -> Result<Fat32Volume, String> {
    Fat32Volume::open(card).map_err(|e| format!("Could not read the SD card: {e}"))
}

/// The pictures files for a match (online::pictures) of the skins turned on that have pictures and
/// none yet, made at Play's start; those of skins no longer in the library go.
fn library_pictures(library: &Library, dir: &Path) {
    for skin in library.all() {
        if !skin.enabled || pictures::has(dir, &skin.sha256, skin.pictures_at) {
            continue;
        }
        let [csp, stc, bp] = library.pictures(&skin.sha256);
        match pictures::pictures_file(csp.as_ref(), stc.as_ref(), bp.as_ref()) {
            Ok(Some(file)) => {
                if let Err(e) = pictures::write(dir, &skin.sha256, &file) {
                    LOG.warn(format!("Could not write a skin's pictures file: {e}"));
                }
            }
            // (Its last one was taken off.)
            Ok(None) => pictures::remove(dir, &skin.sha256),
            Err(e) => LOG.warn(format!("No pictures file for a skin: {e}")),
        }
    }
    pictures::prune(dir, &library.all().iter().map(|s| s.sha256.clone()).collect());
}

/// Settings' disc image and DolphinTool, asked when a library is opened.
pub type DiscSource = Arc<dyn Fn() -> Option<(String, String)> + Send + Sync>;

pub struct LibrarySetup {
    pub user_data: PathBuf,
    /// The launcher's Project+ card.
    pub card: Arc<dyn Fn() -> String + Send + Sync>,
    /// The netplay Dolphin's User folder (texture_skins.rs keeps pictures in its textures).
    pub netplay_user: Arc<dyn Fn() -> String + Send + Sync>,
    /// The website's address (checked.rs).
    pub website: String,
    /// The mods on our own server.
    pub own: Arc<OwnMods>,
    /// The other Brawl builds installed.
    pub builds: BuildsSource,
    pub launch_thumbs: crate::thumbnail_service::LaunchThumbs,
    /// The render Dolphin is another's (a video being made, the live preview showing).
    pub render_busy: Arc<dyn Fn() -> bool + Send + Sync>,
    /// A game is open (Play's).
    pub playing: Arc<dyn Fn() -> bool + Send + Sync>,
    /// The Brawl disc and DolphinTool (Settings' disc image), for stock costumes the card leaves to
    /// the disc.
    pub disc: DiscSource,
}

/// [`LibrarySetup::disc`], for every library opened by the endpoints.
static DISC: std::sync::OnceLock<DiscSource> = std::sync::OnceLock::new();

/// The other Brawl builds installed, as asked now.
pub type BuildsSource = Arc<dyn Fn() -> Vec<BuildCard> + Send + Sync>;

/// Sets the disc for a tool that uses this module without the endpoints.
pub fn use_disc(disc: DiscSource) {
    let _ = DISC.set(disc);
}

fn disc_of_settings() -> Option<DiscRead> {
    DISC.get().and_then(|d| d()).map(|(disc, tool)| crate::pack::disc_reader(&disc, Some(&tool)))
}

fn open_library(user_data: &Path) -> Library {
    Library::open(user_data).with_disc(disc_of_settings())
}

/// The costumes of `fighter` that `build` has, `vol` being its card.
pub(crate) fn build_costumes(vol: &Fat32Volume, build: &BuildCard, fighter: &'static Fighter, disc: Option<&DiscRead>) -> Result<BuildCostumes, String> {
    BuildCostumes::read(vol, &format!("/{}", build.folder), fighter, disc, None)
}

/// The costumes of `build` that the skin `sha256` may replace, and the number its file is named after.
fn replace_slots(library: &Library, build: &BuildCard, sha256: &str) -> Result<(Vec<ReplaceSlot>, Option<u32>), String> {
    let skin = library.get(sha256).ok_or("No such skin")?;
    let fighter = by_cosmetic(skin.fighter).ok_or("Unknown fighter")?;
    if missing_from(&build.id).contains(&fighter.kind) {
        return Ok((Vec::new(), None));
    }
    let pac = std::fs::read(library.pac_path(sha256)).map_err(|e| e.to_string())?;
    let vol = open_card(&build.card)?;
    let costumes = build_costumes(&vol, build, fighter, disc_of_settings().as_ref())?;
    Ok((costumes.slots(&pac), named_number(skin.origin.as_deref(), fighter)))
}

/// The costumes of `build` that the skin `sha256` may replace, for the page: in the order of its character select, with
/// their places there and portraits. Those not on it (or of a build whose order isn't known) are last, by their numbers.
fn build_slots(library: &Library, build: &BuildCard, sha256: &str) -> Result<Value, String> {
    let slots = replace_slots(library, build, sha256)?.0;
    let kind = library.get(sha256).ok_or("No such skin")?.kind;
    let root = format!("/{}", build.folder);
    let shown = costumes_shown(&open_card(&build.card)?, &root, build.folder == VANILLA, disc_of_settings().as_ref(), kind);
    let mut slots: Vec<(Vec<u32>, ReplaceSlot)> = slots
        .into_iter()
        .map(|s| ((0u32..).zip(&shown).filter(|(_, c)| c.file == s.no).map(|(css, _)| css).collect(), s))
        .collect();
    slots.sort_by_key(|(css, s)| (css.first().copied().unwrap_or(u32::MAX), s.no));
    let portrait = |css: &u32| shown[*css as usize].portrait.as_deref().map(png_url);
    let one = |(css, s): &(Vec<u32>, ReplaceSlot)| json!({ "no": s.no, "online": s.online, "css": css, "portraits": css.iter().filter_map(portrait).collect::<Vec<_>>() });
    Ok(slots.iter().map(one).collect())
}

/// The costumes of Project+ that the skin `sha256` may replace, in the order of the character select screen, each
/// with the portraits of the CSS slots that load it.
fn pplus_slots(library: &Library, card: &Path, stock: &StockPictures, sha256: &str) -> Result<Value, String> {
    let skin = library.get(sha256).ok_or("No such skin")?;
    let pac = std::fs::read(library.pac_path(sha256)).map_err(|e| e.to_string())?;
    let of = PplusCostumes::read(&open_card(card)?, skin.kind)?;
    let mut slots: Vec<(Vec<u32>, ReplaceSlot)> = of.costumes.slots(&pac).into_iter().map(|s| (of.css_slots(s.no), s)).collect();
    slots.sort_by_key(|(css, _)| css.first().copied());
    let all: Vec<(u32, u32)> = slots.iter().flat_map(|(css, _)| css).map(|s| (skin.kind, *s)).collect();
    let pictures = stock.of(card, &all);
    let portrait = |css: &u32| pictures.get(&(skin.kind, *css)).and_then(|p| p[0].as_ref()).map(|png| png_url(png));
    let others = |s: &ReplaceSlot| !skin.checks.online() || s.online;
    let one = |(css, s): &(Vec<u32>, ReplaceSlot)| json!({ "no": s.no, "online": s.online, "others": others(s), "css": css, "portraits": css.iter().filter_map(portrait).collect::<Vec<_>>() });
    Ok(slots.iter().map(one).collect())
}

/// Whether the skin `sha256` may take the place of Project+'s costume `no`.
fn may_replace(library: &Library, card: &Path, sha256: &str, no: u32) -> Result<bool, String> {
    let skin = library.get(sha256).ok_or("No such skin")?;
    let pac = std::fs::read(library.pac_path(sha256)).map_err(|e| e.to_string())?;
    let of = PplusCostumes::read(&open_card(card)?, skin.kind)?;
    Ok(of.costumes.file_for(&pac, no).is_some_and(|(_, online)| online))
}

#[derive(Deserialize)]
struct EnablePayload {
    sha256: String,
    on: bool,
}

#[derive(Deserialize)]
struct ShaPayload {
    sha256: String,
}

#[derive(Deserialize)]
struct BuildPayload {
    build: String,
}

#[derive(Deserialize)]
struct ReplaceSlotsPayload {
    sha256: String,
    build: String,
}

#[derive(Deserialize)]
struct FallbackPayload {
    sha256: String,
    #[serde(default)]
    slot: Option<u32>,
}

#[derive(Deserialize)]
struct TurnPayload {
    shas: Vec<String>,
    build: String,
    on: bool,
}

#[derive(Deserialize)]
struct ReplacePayload {
    sha256: String,
    build: String,
    on: bool,
    /// The costume's number; absent: the best one for the skin.
    #[serde(default)]
    no: Option<u32>,
}

#[derive(Deserialize)]
struct ListingPayload {
    /// gmCharacterKind; none: every fighter.
    #[serde(default)]
    kind: Option<u32>,
    #[serde(default)]
    search: Option<String>,
    page: u32,
    #[serde(default)]
    sort: ListingSort,
    #[serde(default)]
    featured: bool,
    /// Only those added since (seconds since 1970).
    #[serde(default)]
    since: Option<u64>,
    /// Only these sites'; none: every one's.
    #[serde(default)]
    sources: Vec<String>,
}

#[derive(Deserialize)]
struct PathPayload {
    path: String,
}

#[derive(Deserialize)]
struct DownloadsPayload {
    ids: Vec<String>,
}

#[derive(Deserialize)]
struct InstallPayload {
    id: String,
    name: String,
    #[serde(default)]
    author: Option<String>,
    /// Only these of its skins.
    #[serde(default)]
    shas: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct AboutPayload {
    id: String,
}

#[derive(Deserialize)]
struct ThumbsPayload {
    shas: Vec<String>,
}

#[derive(Deserialize)]
struct PicturesPayload {
    shas: Vec<String>,
    /// A mod looked at (looked.rs), whose skins they are.
    #[serde(default)]
    looked: Option<String>,
}

#[derive(Deserialize)]
struct PicturePayload {
    sha256: String,
    kind: String,
    /// The picture's file.
    #[serde(default)]
    path: Option<String>,
}

#[derive(Deserialize)]
struct MakePayload {
    wanted: Vec<Asked>,
    /// The page's Auto switch asks, not the player.
    #[serde(default)]
    auto: bool,
}

#[derive(Deserialize)]
struct Asked {
    sha256: String,
    kinds: Vec<String>,
}

/// The kinds of picture asked to be made of each skin (its sha256).
type Wanted = Arc<std::sync::Mutex<BTreeMap<String, std::collections::BTreeSet<String>>>>;

/// Skins drawn (art_service.rs): the pictures `wanted` of each go in the library, and the page is told.
fn art_drawn(wanted: &Wanted, lock: &Lock, user_data: &Path, events: &Events) -> Arc<dyn Fn(String, Option<Art>) + Send + Sync> {
    let (wanted, lock, user_data, events) = (wanted.clone(), lock.clone(), user_data.to_owned(), events.clone());
    Arc::new(move |sha, art| {
        // (Cancelled, or made with another asked for while it was drawn.)
        let Some(kinds) = wanted.lock().unwrap_or_else(|e| e.into_inner()).remove(&sha) else { return };
        let (lock, user_data, events) = (lock.clone(), user_data.clone(), events.clone());
        tokio::spawn(async move {
            let id = sha.clone();
            let kept = match art {
                Some(art) => {
                    with_library(&lock, &user_data, move |lib| {
                        let mut asked = KINDS.iter().zip(&art).filter(|(k, _)| kinds.contains(**k));
                        asked.try_for_each(|(k, img)| lib.set_drawn(&sha, k, img))
                    })
                    .await
                }
                None => Err(IpcError::new("it could not be drawn")),
            };
            if let Err(e) = &kept {
                LOG.warn(format!("No pictures made of {id}: {}", e.message));
            }
            events.emit(SKINS_PICTURES_MADE, json!({ "sha256": id, "made": kept.is_ok() }));
        });
    })
}

/// Takes `cancelled` out of the pictures `wanted`. Answers the skins of whom none are left.
fn unwant(wanted: &Wanted, cancelled: Vec<Asked>) -> Vec<String> {
    let mut all = wanted.lock().unwrap_or_else(|e| e.into_inner());
    let mut none_left = Vec::new();
    for Asked { sha256, kinds } in cancelled {
        let Some(of) = all.get_mut(&sha256) else { continue };
        of.retain(|k| !kinds.contains(k));
        if of.is_empty() {
            all.remove(&sha256);
            none_left.push(sha256);
        }
    }
    none_left
}

fn png_url(png: &[u8]) -> String {
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))
}

/// The costumes and pictures of one archive (zip, RAR, 7z) or costume file.
pub fn files_of(name: &str, data: Vec<u8>) -> Result<Vec<ArchiveFile>, String> {
    let read = ppo_mod_pack::archive::read(&data, name, &crate::pack::wanted, ppo_mod_pack::archive::Limits::default())?;
    Ok(read.entries.into_iter().map(|e| ArchiveFile { path: e.path, data: e.data }).collect())
}

/// The file of an entry to install: a readable one, the Project+ one first, then vBrawl's; last the ones
/// with no costume in them by their name (a BrawlCrate CSS project, Dolphin textures).
pub fn best_file(files: &[ListingFile]) -> Option<&ListingFile> {
    let rank = |f: &ListingFile| {
        let low = f.name.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
        if has(&["csproject", "cssproject", "css_project", "css-project", "dolphin", "texture"]) {
            return 2;
        }
        i8::from(has(&["vbrawl", "brawl_", "vanilla"])) - i8::from(has(&["p+", "pplus", "project"]))
    };
    files.iter().filter(|f| f.readable).min_by_key(|f| rank(f))
}

/// What a link stands for, fetched: the file's bytes and name, where it came from, the mod's name
/// and author when the source has them.
struct Fetched {
    bytes: Vec<u8>,
    file_name: String,
    source: SkinSource,
    name: String,
    author: Option<String>,
}

async fn fetch_source(src: &SourceRef) -> Result<Fetched, String> {
    match src {
        SourceRef::Gamebanana { mod_id, file_id } if *mod_id > 0 => {
            let (name, author, files) = gamebanana_mod(*mod_id).await?;
            let file = match file_id {
                Some(id) => files.iter().find(|f| f.id == *id),
                None => best_file(&files),
            }
            .ok_or("No file of this mod can be read")?;
            let bytes = Gamebanana.download(file, MAX_DOWNLOAD, None).await?.bytes;
            let source = Gamebanana.source_of(&mod_id.to_string(), file);
            Ok(Fetched { bytes, file_name: file.name.clone(), source, name, author: Some(author) })
        }
        SourceRef::Gamebanana { file_id: Some(file), .. } => {
            let got = fetch_link(&format!("https://gamebanana.com/dl/{file}")).await?;
            let url = format!("https://gamebanana.com/dl/{file}");
            Ok(Fetched { bytes: got.bytes, file_name: got.name, source: SkinSource::Url { url }, name: String::new(), author: None })
        }
        SourceRef::Url { url } if post_of(url).is_some() => {
            let shared::SharedFile { file, bytes, source, name, author } = fetch_nucleus(post_of(url).unwrap_or(0), None).await?;
            Ok(Fetched { bytes, file_name: file, source, name, author })
        }
        SourceRef::Url { url } => {
            let got = fetch_link(url).await?;
            let stem = Path::new(&got.name).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            Ok(Fetched { bytes: got.bytes, file_name: got.name, source: SkinSource::Url { url: url.clone() }, name: stem, author: None })
        }
        _ => Err("This link can't be fetched".into()),
    }
}

/// The entry `id` of a list, downloaded and checked, or as it was found before (looked.rs): its key
/// there, its library and what an install of all of it answers. The page is told how it goes.
async fn look_at(events: &Events, own: &OwnMods, u: &Path, card: String, p: &InstallPayload) -> Result<(String, Library, ImportResult), IpcError> {
    let turn = turn_of(&p.id);
    let _turn = turn.lock().await;
    let looking = Looking(Telling::new(events, &p.id));
    let from: &dyn SkinListing = match source_of_id(&p.id) {
        BRAWL_ONLINE => own,
        NUCLEUS => &Nucleus,
        _ => &Gamebanana,
    };
    let looked = look_at_now(&looking.0, from, u, card, p).await?;
    looking.done();
    Ok(looked)
}

async fn look_at_now(tell: &Arc<Telling>, from: &dyn SkinListing, u: &Path, card: String, p: &InstallPayload) -> Result<(String, Library, ImportResult), IpcError> {
    let files = from.files(&p.id).await.map_err(IpcError::new)?;
    let file = best_file(&files).ok_or_else(|| IpcError::new("This link only opens in a browser."))?.clone();
    // (A new version of a mod is another file.)
    let key = format!("{}-{}-{}", source_of_id(&p.id), p.id, file.id);
    let (u, card) = (u.to_owned(), PathBuf::from(card));
    // (The turn goes with the work: that goes on when an install is cancelled, and the next must not meet it in the
    // same folder.)
    let before = {
        let turn = LOOKS.lock().await;
        let (u, key, card) = (u.clone(), key.clone(), card.clone());
        tokio::task::spawn_blocking(move || {
            let _turn = turn;
            looked::kept(&u, &key, &card, disc_of_settings())
        })
        .await
        .map_err(|e| IpcError::new(e.to_string()))?
    };
    if let Some((lib, result)) = before {
        return Ok((key, lib, result));
    }
    tell.send(Some(0.0));
    let (t, size) = (tell.clone(), file.size);
    // (The host may not say the size; the list has it.)
    let on_bytes: OnBytes = Arc::new(move |here, of| t.downloaded(here, if of > 0 { of } else { size }));
    let bytes = from.download(&file, MAX_DOWNLOAD, Some(on_bytes)).await.map_err(IpcError::new)?.bytes;
    if !readable_name(&file.name) && ppo_mod_pack::archive::format_of(&bytes) == ppo_mod_pack::archive::Format::File {
        return Err(IpcError::new("No costume of a fighter found."));
    }
    let (source, name, author, k) = (from.source_of(&p.id, &file), p.name.clone(), p.author.clone(), key.clone());
    let t = tell.clone();
    let on_costume: OnCostume = Arc::new(move |done, of| t.checked(done, of));
    let turn = LOOKS.lock().await;
    let (lib, result) = tokio::task::spawn_blocking(move || {
        let _turn = turn;
        let found = find_skins(files_of(&file.name, bytes)?);
        looked::look(&u, &k, found, &card, disc_of_settings(), source, &name, author.as_deref(), Some(on_costume))
    })
    .await
    .map_err(|e| IpcError::new(e.to_string()))?
    .map_err(IpcError::new)?;
    Ok((key, lib, result))
}

/// The mod file `path` of this machine as a launcher would install it (SKINS_CHECK_FILE).
fn check_file(u: &Path, card: &Path, path: &Path) -> Result<Value, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read the file: {e}"))?;
    if bytes.len() as u64 > MAX_DOWNLOAD {
        return Err("The file is too large.".into());
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if !readable_name(&name) {
        return Err("No costume of a fighter found.".into());
    }
    let (size, key) = (bytes.len(), format!("{BRAWL_ONLINE}-file-{}", &crate::library::sha256_hex(&bytes)[..16]));
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let found = find_skins(files_of(&name, bytes)?);
    let (lib, result) = looked::look(u, &key, found, card, disc_of_settings(), SkinSource::File, &stem, None, None)?;
    let mut counts = crate::checked::CheckedMod::default();
    counts.count(&result);
    LOG.info(format!("Checked {name}: {} of {} play online, {} offline only", counts.online, counts.costumes, counts.offline));
    Ok(json!({
        "key": key, "folder": lib.files().to_string_lossy(), "fighter": result.added.first().map(|s| s.kind), "result": result,
        "name": name, "bytes": size, "costumes": counts.costumes, "online": counts.online, "offline": counts.offline,
    }))
}

/// The pictures of `skins`, of the library `lib`: each its own, else Project+'s of the costume it stands for. With
/// one of the player's comes the one under it (`before`), which the page shows as soon as it is reset.
fn pictures_json(lib: &Library, skins: &[LibrarySkin], stock: &StockPictures, card: &Path) -> Value {
    let costumes: Vec<(u32, u32)> = skins.iter().filter(|s| !(s.has_csp && s.has_stc && s.has_bp && s.custom.is_empty())).map(|s| (s.kind, s.base_slot)).collect();
    let stock = stock.of(card, &costumes);
    let mut out = serde_json::Map::new();
    for s in skins {
        let base = stock.get(&(s.kind, s.base_slot));
        let mut one = serde_json::Map::new();
        for (i, (kind, has)) in [("csp", s.has_csp), ("stc", s.has_stc), ("bp", s.has_bp)].into_iter().enumerate() {
            let kept = |kind: &str| lib.picture_path(&s.sha256, kind).and_then(|p| std::fs::read(p).ok());
            let or_stock = |own: Option<Vec<u8>>| match (own, base.and_then(|b| b[i].as_ref())) {
                (Some(png), _) => json!({ "url": png_url(&png), "own": true }),
                (None, Some(png)) => json!({ "url": png_url(png), "own": false }),
                (None, None) => Value::Null,
            };
            let mut picture = or_stock(has.then(|| kept(kind)).flatten());
            if s.custom.iter().any(|k| k == kind) && picture.is_object() {
                picture["custom"] = json!(true);
                picture["before"] = or_stock(kept(&format!("{kind}.mod")));
            }
            one.insert(kind.into(), picture);
        }
        out.insert(s.sha256.clone(), Value::Object(one));
    }
    Value::Object(out)
}

/// Adds what was fetched to the library (and credits its author).
async fn add_fetched(l: &Lock, u: &Path, card: String, got: Fetched) -> Result<ImportResult, IpcError> {
    let Fetched { bytes, file_name, source, name, author } = got;
    if !readable_name(&file_name) && ppo_mod_pack::archive::format_of(&bytes) == ppo_mod_pack::archive::Format::File {
        return Err(IpcError::new("No costume of a fighter found."));
    }
    with_library(l, u, move |lib| {
        let found = find_skins(files_of(&file_name, bytes)?);
        let card = Path::new(&card);
        let result = lib.adding(card, |lib| lib.add(found, Some(card), source, &name))?;
        if let Some(a) = author {
            let shas: Vec<String> = result.added.iter().map(|s| s.sha256.clone()).collect();
            lib.set_author(&shas, &a)?;
        }
        Ok(result)
    })
    .await
}

/// Serializes the library's changes (each a read, a change and a save of the manifest).
type Lock = Arc<tokio::sync::Mutex<()>>;

/// A link, fetched.
pub struct Link {
    /// The mod's, else the file's.
    pub name: String,
    pub file: String,
    pub bytes: Vec<u8>,
    pub source: SkinSource,
    pub author: Option<String>,
    /// The skins of it that were added.
    pub result: Result<ImportResult, IpcError>,
}

/// The library, for what is imported (bring_in.rs).
#[derive(Clone)]
pub struct Shelf {
    lock: Lock,
    user_data: PathBuf,
    card: Arc<dyn Fn() -> String + Send + Sync>,
    thumbs: Arc<ThumbnailService>,
    builds: BuildsSource,
}

impl Shelf {
    /// Whether the game is installed. (Project+ always is.)
    pub fn has_game(&self, build: &str) -> bool {
        build == crate::library::PPLUS || (self.builds)().iter().any(|b| b.id == build)
    }

    /// Makes skins of the costumes the texture pack in `dir` repaints (texture_skins.rs).
    pub async fn take_textures(&self, dir: PathBuf, name: String, netplay_user: String) -> Result<texture_skins::Added, IpcError> {
        let card = PathBuf::from((self.card)());
        let added =
            with_library(&self.lock, &self.user_data, move |lib| texture_skins::add(lib, &dir, &name, &card, disc_of_settings().as_ref(), &netplay_user))
                .await?;
        self.thumbs.added(&added.result);
        Ok(added)
    }

    /// Whether the texture pack in `dir` repaints costumes of Project+.
    pub async fn repaints(&self, dir: PathBuf) -> Result<bool, IpcError> {
        let card = PathBuf::from((self.card)());
        tokio::task::spawn_blocking(move || !texture_skins::look(&dir, &card, disc_of_settings().as_ref()).skins.is_empty())
            .await
            .map_err(|e| IpcError::new(e.to_string()))
    }

    /// Adds the skins found in `from`, a file or a folder.
    pub async fn add_found(&self, found: Vec<Found>, from: &Path) -> Result<ImportResult, IpcError> {
        let card = (self.card)();
        let name = if ppo_common::fs_stat::is_dir(from) { from.file_name() } else { from.file_stem() };
        let name = name.unwrap_or_default().to_string_lossy().into_owned();
        let result = with_library(&self.lock, &self.user_data, move |lib| {
            let card = Path::new(&card);
            lib.adding(card, |lib| lib.add(found, Some(card), SkinSource::File, &name))
        })
        .await?;
        self.thumbs.added(&result);
        Ok(result)
    }

    /// Fetches a link and adds the skins in it.
    pub async fn add_link(&self, url: &str) -> Result<Link, IpcError> {
        let src = parse_source(url).ok_or_else(|| IpcError::new("This link only opens in a browser."))?;
        let got = fetch_source(&src).await.map_err(IpcError::new)?;
        let file = Path::new(&got.file_name).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let name = if got.name.is_empty() { file } else { got.name.clone() };
        let (file, bytes, source, author) = (got.file_name.clone(), got.bytes.clone(), got.source.clone(), got.author.clone());
        let result = add_fetched(&self.lock, &self.user_data, (self.card)(), got).await;
        if let Ok(result) = &result {
            self.thumbs.added(result);
        }
        Ok(Link { name, file, bytes, source, author, result })
    }

    /// A file of the launcher's to unpack from, for one import.
    pub fn scratch(&self, what: &str) -> PathBuf {
        let no = chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default();
        self.user_data.join("skins").join(format!("{what}-{no}.tmp"))
    }
}

/// Held while a mod is looked at (looked.rs): it has a library of its own, so the player's isn't kept waiting.
static LOOKS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn with_library<T: Send + 'static>(
    lock: &Lock,
    user_data: &Path,
    f: impl FnOnce(&mut Library) -> Result<T, String> + Send + 'static,
) -> Result<T, IpcError> {
    let _turn = lock.lock().await;
    let user_data = user_data.to_path_buf();
    tokio::task::spawn_blocking(move || f(&mut open_library(&user_data)))
        .await
        .map_err(|e| IpcError::new(e.to_string()))?
        .map_err(IpcError::new)
}

/// The skins, each with the `room` Project+ has for more like it, and the folder their files are in
/// (`<sha256>.pac`: the live preview tries one).
fn skins_json(library: &Library, card: &str) -> Value {
    let room = library.extra_room(Path::new(card));
    let skins: Vec<Value> = library
        .all()
        .iter()
        .map(|s| {
            let mut one = json!(s);
            if let Some(n) = room.get(&s.sha256) {
                one["room"] = json!(n);
            }
            one
        })
        .collect();
    json!({ "skins": skins, "folder": library.files().to_string_lossy() })
}

/// How long after the launcher's start Melee's skins are made again, and how long it waits for a game to end.
const REMAKE_AFTER: Duration = Duration::from_secs(8);
const REMAKE_WAIT: Duration = Duration::from_secs(30);

/// Makes the skins again that an older launcher made of Melee's, once after a start and while no game is open. The page is
/// told of each, as of new pictures.
async fn remake(lock: Lock, user_data: PathBuf, card: Arc<dyn Fn() -> String + Send + Sync>, playing: Arc<dyn Fn() -> bool + Send + Sync>, changed: impl Fn(&str, &str)) {
    tokio::time::sleep(REMAKE_AFTER).await;
    let no_game = || async {
        while playing() {
            tokio::time::sleep(REMAKE_WAIT).await;
        }
    };
    no_game().await;
    // (Without the library's turn: this takes a while, and the page isn't kept waiting.)
    let (u, at) = (user_data.clone(), card());
    let made = tokio::task::spawn_blocking(move || {
        let lib = open_library(&u);
        lib.sweep();
        lib.make_again(Path::new(&at))
    });
    let made = made.await.unwrap_or_default();
    if made.is_empty() {
        return;
    }
    no_game().await;
    match with_library(&lock, &user_data, move |lib| lib.take_remade(made)).await {
        Ok(skins) => {
            LOG.info(format!("Skins from Melee made again by this launcher: {} changed", skins.len()));
            skins.iter().for_each(|(was, now)| changed(was, now));
        }
        Err(e) => LOG.warn(format!("Skins from Melee not made again: {}", e.message)),
    }
}

/// Registers the endpoints; answers the library for the imports'.
pub fn setup(registry: &mut Registry, events: Events, deps: LibrarySetup) -> Shelf {
    let _ = DISC.set(deps.disc.clone());
    let lock: Lock = Arc::new(tokio::sync::Mutex::new(()));
    let user_data = deps.user_data.clone();
    let events_t = events.clone();
    let wanted = Wanted::default();
    let thumbs = ThumbnailService::new(ThumbDeps {
        user_data: user_data.clone(),
        card: deps.card.clone(),
        launch: deps.launch_thumbs.clone(),
        busy: deps.render_busy.clone(),
        on_ready: Arc::new(move |sha, png| {
            events_t.emit(SKINS_THUMB_READY, json!({ "sha256": sha, "url": png.as_deref().map(png_url) }));
        }),
    });
    let u = user_data.clone();
    let art = ArtService::new(ArtDeps {
        draw: Arc::new(move |sha| art_service::draw(&u, sha)),
        playing: deps.playing.clone(),
        on_drawn: art_drawn(&wanted, &lock, &user_data, &events),
    });

    // (A tool has no runtime, or ends before it is time.)
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        let (t, e) = (thumbs.clone(), events.clone());
        runtime.spawn(remake(lock.clone(), user_data.clone(), deps.card.clone(), deps.playing.clone(), move |was, now| {
            t.forget(was);
            e.emit(SKINS_PICTURES_MADE, json!({ "sha256": now, "made": true }));
        }));
    }

    let (l, u, card) = (lock.clone(), user_data.clone(), deps.card.clone());
    registry.handle(SKINS_LIBRARY, move |_: ppo_ipc::Empty| {
        let (l, u, card) = (l.clone(), u.clone(), card());
        async move {
            with_library(&l, &u, move |lib| {
                // Once the card (or the disc) is there, skins added before it are checked again.
                if let Err(e) = lib.recheck(Some(Path::new(&card))) {
                    LOG.warn(format!("Skins not checked again: {e}"));
                }
                if let Err(e) = lib.drop_unplaced(Path::new(&card)) {
                    LOG.warn(format!("Room for the skins not checked: {e}"));
                }
                Ok(skins_json(lib, &card))
            })
            .await
        }
    });

    let (l, u, card) = (lock.clone(), user_data.clone(), deps.card.clone());
    registry.handle(SKINS_LIBRARY_ENABLE, move |EnablePayload { sha256, on }| {
        let (l, u, card) = (l.clone(), u.clone(), card());
        async move {
            with_library(&l, &u, move |lib| {
                let extra = lib.get(&sha256).is_some_and(|s| s.enabled && !s.replaces.contains_key(PPLUS));
                if on && !extra && lib.extra_room(Path::new(&card)).get(&sha256) == Some(&0) {
                    return Err("There is no room for more skins of this fighter.".into());
                }
                lib.set_enabled(&sha256, on)?;
                Ok(skins_json(lib, &card))
            })
            .await
        }
    });

    let builds = deps.builds.clone();
    registry.handle(SKINS_BUILDS, move |_: ppo_ipc::Empty| {
        let builds = builds();
        async move { Ok(json!({ "builds": builds.iter().map(|b| json!({ "id": b.id, "name": b.name, "without": missing_from(&b.id) })).collect::<Vec<_>>() })) }
    });

    let build_of = {
        let builds = deps.builds.clone();
        move |id: &str| builds().into_iter().find(|b| b.id == id && b.id != PPLUS).ok_or_else(|| IpcError::new("This game is not installed."))
    };
    let (u, of) = (user_data.clone(), build_of.clone());
    registry.handle(SKINS_BUILD_ONLINE, move |BuildPayload { build }| {
        let (u, build) = (u.clone(), of(&build));
        async move {
            let build = build?;
            // (Without the library's turn: it only reads, and a switch isn't kept waiting.)
            tokio::task::spawn_blocking(move || {
                let lib = Library::open(&u);
                let slots = slots_in(&lib, &build, disc_of_settings().as_ref())?;
                let places: BTreeMap<&String, usize> = slots.iter().map(|(sha, of)| (sha, of.len())).collect();
                Ok(json!({ "online": online_in(&lib, &build.id, &slots), "places": places }))
            })
            .await
            .map_err(|e| IpcError::new(e.to_string()))?
            .map_err(|e: String| IpcError::new(e))
        }
    });

    let stock = Arc::new(StockPictures::default());
    let (l, u, of, card, st) = (lock.clone(), user_data.clone(), build_of.clone(), deps.card.clone(), stock.clone());
    registry.handle(SKINS_REPLACE_SLOTS, move |ReplaceSlotsPayload { sha256, build }| {
        let pplus = build == PPLUS;
        let (l, u, build, card, st) = (l.clone(), u.clone(), of(&build), card(), st.clone());
        async move {
            if pplus {
                let slots = with_library(&l, &u, move |lib| pplus_slots(lib, Path::new(&card), &st, &sha256)).await?;
                return Ok(json!({ "slots": slots }));
            }
            let build = build?;
            let slots = with_library(&l, &u, move |lib| build_slots(lib, &build, &sha256)).await?;
            Ok(json!({ "slots": slots }))
        }
    });

    let (l, u, card) = (lock.clone(), user_data.clone(), deps.card.clone());
    registry.handle(SKINS_FALLBACK, move |FallbackPayload { sha256, slot }| {
        let (l, u, card) = (l.clone(), u.clone(), card());
        async move {
            with_library(&l, &u, move |lib| {
                if let Some(slot) = slot {
                    let skin = lib.get(&sha256).ok_or("No such skin")?;
                    let pac = std::fs::read(lib.pac_path(&sha256)).map_err(|e| e.to_string())?;
                    if !PplusCostumes::read(&open_card(Path::new(&card))?, skin.kind)?.may_stand_for(skin, &pac, slot) {
                        return Err("Can't be used with this fighter.".into());
                    }
                }
                lib.set_fallback(&sha256, slot)?;
                Ok(skins_json(lib, &card))
            })
            .await
        }
    });

    let (l, u, of, card) = (lock.clone(), user_data.clone(), build_of.clone(), deps.card.clone());
    registry.handle(SKINS_TURN, move |TurnPayload { shas, build, on }| {
        let pplus = build == PPLUS;
        let (l, u, build, card) = (l.clone(), u.clone(), of(&build), card());
        async move {
            if pplus {
                return with_library(&l, &u, move |lib| {
                    for sha in &shas {
                        if !on || lib.extra_room(Path::new(&card)).get(sha) != Some(&0) {
                            lib.set_enabled(sha, on)?;
                        }
                    }
                    Ok(skins_json(lib, &card))
                })
                .await;
            }
            let build = build?;
            with_library(&l, &u, move |lib| {
                if on {
                    let slots = slots_in(lib, &build, disc_of_settings().as_ref())?;
                    turn_on(lib, &build.id, &slots, &shas)?;
                } else {
                    shas.iter().try_for_each(|sha| lib.set_replace(sha, &build.id, None))?;
                }
                Ok(skins_json(lib, &card))
            })
            .await
        }
    });

    let (l, u, of, card) = (lock.clone(), user_data.clone(), build_of, deps.card.clone());
    registry.handle(SKINS_REPLACE, move |ReplacePayload { sha256, build, on, no }| {
        let pplus = build == PPLUS;
        let (l, u, build, card) = (l.clone(), u.clone(), of(&build), card());
        async move {
            if let (true, true, Some(no)) = (pplus, on, no) {
                return with_library(&l, &u, move |lib| {
                    if !may_replace(lib, Path::new(&card), &sha256, no)? {
                        return Err("Can't be used with this fighter.".into());
                    }
                    lib.set_replace(&sha256, PPLUS, Some(no))?;
                    Ok(skins_json(lib, &card))
                })
                .await;
            }
            let build = build?;
            with_library(&l, &u, move |lib| {
                let no = if on {
                    let (slots, named) = replace_slots(lib, &build, &sha256)?;
                    let fighter = lib.get(&sha256).map_or(0, |s| s.fighter);
                    let pick = match no {
                        Some(no) => slots.iter().find(|s| s.no == no).map(|s| s.no),
                        None => default_slot(&slots, named, &lib.replaced(&build.id, fighter, &sha256)),
                    };
                    Some(pick.ok_or("Can't be used with this fighter.")?)
                } else {
                    None
                };
                lib.set_replace(&sha256, &build.id, no)?;
                Ok(skins_json(lib, &card))
            })
            .await
        }
    });

    let (l, u, t, user, card) = (lock.clone(), user_data.clone(), thumbs.clone(), deps.netplay_user.clone(), deps.card.clone());
    registry.handle(SKINS_LIBRARY_REMOVE, move |ShaPayload { sha256 }| {
        let (l, u, t, user, card) = (l.clone(), u.clone(), t.clone(), user(), card());
        async move {
            t.forget(&sha256);
            with_library(&l, &u, move |lib| {
                lib.remove(&sha256)?;
                texture_skins::prune(&user, lib);
                Ok(skins_json(lib, &card))
            })
            .await
        }
    });

    let checked = Arc::new(Checked::new(&deps.website, &user_data));
    let (known, own) = (checked.clone(), deps.own.clone());
    registry.handle(SKINS_LISTING_ITEM, move |AboutPayload { id }| {
        let (checked, own) = (known.clone(), own.clone());
        async move {
            if own_id(&id).is_some() {
                return Ok(json!({ "item": own.listing_item(&id).await.map_err(IpcError::new)? }));
            }
            if nucleus_id(&id).is_some() {
                return Ok(json!({ "item": nucleus_item(&id).await.map_err(IpcError::new)? }));
            }
            let id = id.parse().map_err(|_| IpcError::new("Not a GameBanana mod"))?;
            let mut item = gamebanana_item(id).await.map_err(IpcError::new)?;
            checked.mark(std::slice::from_mut(&mut item), &Gamebanana).await;
            Ok(json!({ "item": item }))
        }
    });

    let (own, sites) = (deps.own.clone(), Arc::new(Sites::default()));
    registry.handle(SKINS_LISTING, move |ListingPayload { kind, search, page, sort, featured, since, sources }| {
        let (checked, own, sites) = (checked.clone(), own.clone(), sites.clone());
        async move {
            let fighter = match kind {
                Some(k) => Some(u32::from(by_kind(k).ok_or_else(|| IpcError::new("Unknown fighter"))?.cosmetic)),
                None => None,
            };
            let query = ListingQuery { fighter, search: search.unwrap_or_default(), sort, featured, since, section: None };
            let of_ours = sources.is_empty() || sources.iter().any(|s| s == BRAWL_ONLINE);
            if of_ours && sources.len() == 1 {
                return Ok(json!({ "page": own.list(&query, page).await.map_err(IpcError::new)? }));
            }
            // (Ours come first, whatever the order, so that the sites' hundreds don't bury them.)
            let first = async { if page == 1 && of_ours { own.matching(&query).await } else { Vec::new() } };
            let (page, first) = futures::join!(sites.list(&query, &sources, page, &checked), first);
            let mut page = page.map_err(IpcError::new)?;
            page.items.splice(0..0, first);
            Ok(json!({ "page": page }))
        }
    });

    registry.handle(SKINS_LISTING_DOWNLOADS, |DownloadsPayload { ids }| async move {
        let ids: Vec<u64> = ids.iter().filter_map(|id| id.parse().ok()).collect();
        Ok(json!({ "downloads": gamebanana_downloads(&ids).await.map_err(IpcError::new)? }))
    });

    let own = deps.own.clone();
    registry.handle(SKINS_ABOUT_MOD, move |AboutPayload { id }| {
        let own = own.clone();
        async move {
            if own_id(&id).is_some() {
                return Ok(json!({ "about": own.about(&id).await.map_err(IpcError::new)? }));
            }
            if nucleus_id(&id).is_some() {
                return Ok(json!({ "about": nucleus_about(&id).await.map_err(IpcError::new)? }));
            }
            let id = id.parse().map_err(|_| IpcError::new("Not a GameBanana mod"))?;
            Ok(json!({ "about": gamebanana_about(id).await.map_err(IpcError::new)? }))
        }
    });

    let (u, card) = (user_data.clone(), deps.card.clone());
    registry.handle(SKINS_CHECK_FILE, move |PathPayload { path }| {
        let (u, card) = (u.clone(), card());
        async move {
            let turn = LOOKS.lock().await;
            tokio::task::spawn_blocking(move || {
                let _turn = turn;
                check_file(&u, Path::new(&card), Path::new(&path))
            })
            .await
            .map_err(|e| IpcError::new(e.to_string()))?
            .map_err(IpcError::new)
        }
    });

    let (u, card, e, own) = (user_data.clone(), deps.card.clone(), events.clone(), deps.own.clone());
    registry.handle(SKINS_LISTING_LOOK, move |p: InstallPayload| {
        let (u, card, e, own) = (u.clone(), card(), e.clone(), own.clone());
        async move {
            let (key, lib, result) = look_at(&e, &own, &u, card, &p).await?;
            LOG.info(format!("Looked at {key}: {} skins ({} refused)", result.added.len(), result.refused.len()));
            for r in &result.refused {
                if let ImportRefusal::NotACostume { path, detail } = r {
                    LOG.info(format!("Refused {path}: {detail}"));
                }
            }
            Ok(json!({ "key": key, "folder": lib.files().to_string_lossy(), "result": result }))
        }
    });

    let (l, u, card, e, t) = (lock.clone(), user_data.clone(), deps.card.clone(), events.clone(), thumbs.clone());
    let own = deps.own.clone();
    let installs = Installs::default();
    let i = installs.clone();
    registry.handle(SKINS_LISTING_INSTALL, move |p: InstallPayload| {
        let own = own.clone();
        let (l, u, card, e, t) = (l.clone(), u.clone(), card(), e.clone(), t.clone());
        let (i, cancelled) = (i.clone(), i.begin(&p.id));
        async move {
            let Some(looked) = i.unless_cancelled(&p.id, cancelled, look_at(&e, &own, &u, card.clone(), &p)).await else {
                LOG.info(format!("The install of {}-{} was cancelled", source_of_id(&p.id), p.id));
                return Ok(json!({ "result": null }));
            };
            let (key, from, looked) = looked?;
            let result = with_library(&l, &u, move |lib| {
                lib.adding(Path::new(&card), |lib| Ok(ImportResult { added: lib.take(&from, p.shas.as_deref())?, ..looked }))
            })
            .await?;
            LOG.info(format!("Installed {key}: {} skins ({} refused)", result.added.len(), result.refused.len()));
            if !result.added.is_empty() {
                count_install(&p.id);
            }
            t.added(&result);
            Ok(json!({ "result": result }))
        }
    });

    registry.handle(SKINS_LISTING_CANCEL, move |AboutPayload { id }| {
        installs.cancel(&id);
        async move { Ok(ppo_ipc::Success::OK) }
    });

    let (l, u, card) = (lock.clone(), user_data.clone(), deps.card.clone());
    registry.handle(SKINS_PICTURE_SET, move |PicturePayload { sha256, kind, path }| {
        let (l, u, card) = (l.clone(), u.clone(), card());
        async move {
            with_library(&l, &u, move |lib| {
                let file = std::fs::read(path.unwrap_or_default()).map_err(|e| format!("Could not read the picture: {e}"))?;
                lib.set_picture(&sha256, &kind, &picture_of(&file, &kind)?)?;
                Ok(skins_json(lib, &card))
            })
            .await
        }
    });

    let (l, u, card) = (lock.clone(), user_data.clone(), deps.card.clone());
    registry.handle(SKINS_PICTURE_RESET, move |PicturePayload { sha256, kind, .. }| {
        let (l, u, card) = (l.clone(), u.clone(), card());
        async move {
            with_library(&l, &u, move |lib| {
                lib.reset_picture(&sha256, &kind)?;
                Ok(skins_json(lib, &card))
            })
            .await
        }
    });

    let (a, w) = (art.clone(), wanted.clone());
    registry.handle(SKINS_PICTURES_CANCEL, move |MakePayload { wanted: cancelled, .. }| {
        a.cancel(&unwant(&w, cancelled));
        async move { Ok(ppo_ipc::Success::OK) }
    });

    registry.handle(SKINS_PICTURES_MAKE, move |MakePayload { wanted: asked, auto }| {
        let shas: Vec<String> = asked.iter().map(|a| a.sha256.clone()).collect();
        let mut all = wanted.lock().unwrap_or_else(|e| e.into_inner());
        for Asked { sha256, kinds } in asked {
            all.entry(sha256).or_default().extend(kinds);
        }
        drop(all);
        art.make(&shas, auto);
        async move { Ok(ppo_ipc::Success::OK) }
    });

    let t = thumbs.clone();
    registry.handle(SKINS_THUMBS, move |ThumbsPayload { shas }| {
        let t = t.clone();
        async move {
            let made = t.request(&shas);
            let urls: serde_json::Map<String, Value> = made.into_iter().map(|(sha, png)| (sha, json!(png_url(&png)))).collect();
            Ok(json!({ "thumbs": urls }))
        }
    });

    let (u, card) = (user_data.clone(), deps.card.clone());
    registry.handle(SKINS_LIBRARY_PICTURES, move |PicturesPayload { shas, looked }| {
        let (u, card, stock) = (u.clone(), card(), stock.clone());
        async move {
            let pictures = tokio::task::spawn_blocking(move || {
                let lib = Library::open(&looked.map_or(u.clone(), |key| looked::dir_of(&u, &key)));
                let skins: Vec<LibrarySkin> = shas.iter().filter_map(|s| lib.get(s).cloned()).collect();
                pictures_json(&lib, &skins, &stock, Path::new(&card))
            })
            .await
            .map_err(|e| IpcError::new(e.to_string()))?;
            Ok(json!({ "pictures": pictures }))
        }
    });

    let (l, u, t, user, card) = (lock.clone(), user_data.clone(), thumbs.clone(), deps.netplay_user.clone(), deps.card.clone());
    registry.handle(SKINS_LIBRARY_CLEAR, move |ThumbsPayload { shas }| {
        let (l, u, t, user, card) = (l.clone(), u.clone(), t.clone(), user(), card());
        async move {
            for sha in &shas {
                t.forget(sha);
            }
            with_library(&l, &u, move |lib| {
                lib.remove_all(&shas)?;
                texture_skins::prune(&user, lib);
                Ok(skins_json(lib, &card))
            })
            .await
        }
    });

    let u = user_data.clone();
    registry.handle(SKINS_DISK, move |_: ppo_ipc::Empty| {
        let u = u.clone();
        async move {
            let (skins, cache) = tokio::task::spawn_blocking(move || {
                let size = |dir: PathBuf| crate::texture_packs::measure(&dir).1;
                let skins = u.join("skins");
                (size(skins.join("library")), size(skins.join("thumbs")) + size(looked::looked_dir(&u)))
            })
            .await
            .map_err(|e| IpcError::new(e.to_string()))?;
            Ok(json!({ "skins": skins, "cache": cache }))
        }
    });

    let (l, u, t) = (lock.clone(), user_data.clone(), thumbs.clone());
    registry.handle(SKINS_CLEAR_CACHE, move |_: ppo_ipc::Empty| {
        let (l, u, t) = (l.clone(), u.clone(), t.clone());
        async move {
            let (_turn, _looks) = (l.lock().await, LOOKS.lock().await);
            t.clear();
            let _ = tokio::fs::remove_dir_all(looked::looked_dir(&u)).await;
            Ok(ppo_ipc::Success::OK)
        }
    });

    Shelf { lock, user_data, card: deps.card, thumbs, builds: deps.builds }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wii_has_less_room_for_a_costume_loaded_in_a_match() {
        let packed = |n: usize| [&[0x11][..], &vec![0; n - 1]].concat();
        let (most, more) = (packed(WII_MATCH_STORED), packed(WII_MATCH_STORED + 1));
        let (zelda, sheik, mario) = (14, 15, 0);
        assert_eq!([by_kind(zelda), by_kind(sheik)].map(|f| f.unwrap().name), ["Zelda", "Sheik"]);
        for kind in [zelda, sheik] {
            assert!(loads_on_wii(kind, &most, true) && !loads_on_wii(kind, &more, true));
            // Offline there is no plugin in the way, and a plain file isn't unpacked.
            assert!(loads_on_wii(kind, &more, false));
            assert!(loads_on_wii(kind, &[&b"ARC\0"[..], &more].concat(), true));
        }
        assert!(loads_on_wii(mario, &more, true));
    }

    #[test]
    fn a_wii_is_told_which_costume_each_slot_stands_for() {
        let own = |slot, base_slot, online| play_files::OwnSlot { kind: 7, slot, base_slot, online, ids: String::new(), pictures: None };
        let replaced = |costumes: &[u32], base_slot| play_files::ReplacedSlot { kind: 0x32, slot: 0x80, costumes: costumes.to_vec(), base_slot, ids: String::new(), pictures: None };
        // (One in a costume's place that the others see as that costume needs no word.)
        let play = play_files::PlayFiles { own: vec![own(15, 1, true), own(16, 2, false)], replaced: vec![replaced(&[4, 5], Some(3)), replaced(&[6], None)], ..Default::default() };
        let entries = [[7, 15, 1, 1, 0, 0, 0, 0], [7, 16, 2, 0, 0, 0, 0, 0], [0x32, 4, 3, 1, 0x80, 0, 0, 0], [0x32, 5, 3, 1, 0x80, 0, 0, 0]];
        assert_eq!(slots_file(&play), [&b"BOSK\0\0\0\x04"[..], &entries.concat()].concat());
    }

    #[test]
    fn progress_goes_from_the_download_to_the_checks_and_never_back() {
        let sent = Arc::new(ppo_ipc::RecordedEvents::default());
        let p: InstallPayload = serde_json::from_value(json!({ "id": "5", "name": "Mario" })).unwrap();
        let tell = Telling::new(&Events::new(sent.clone()), &p.id);
        tell.downloaded(10, 0); // A host that doesn't say how much there is.
        tell.downloaded(500, 1000);
        tell.downloaded(501, 1000); // (The same percent.)
        tell.downloaded(1000, 1000);
        tell.checked(2, 2);
        tell.checked(1, 2);
        let told: Vec<Value> = sent.take().into_iter().map(|(channel, v)| {
            assert_eq!((channel.as_str(), &v["source"], &v["id"]), (SKINS_LISTING_PROGRESS, &json!("gamebanana"), &json!("5")));
            v["progress"].clone()
        }).collect();
        assert_eq!(told, [json!(0.35), json!(0.7), json!(1.0)]);
    }

    #[tokio::test]
    async fn a_cancelled_install_is_dropped_where_it_is_and_the_page_is_told_once() {
        let sent = Arc::new(ppo_ipc::RecordedEvents::default());
        let p: InstallPayload = serde_json::from_value(json!({ "id": "5", "name": "Mario" })).unwrap();
        let (installs, tell) = (Installs::default(), Telling::new(&Events::new(sent.clone()), &p.id));
        let progress = || sent.take().into_iter().map(|(_, v)| v["progress"].clone()).collect::<Vec<_>>();

        let cancelled = installs.begin("5");
        let work = async {
            let _looking = Looking(tell.clone());
            tell.downloaded(500, 1000);
            // (Another entry's, then its own.)
            installs.cancel("6");
            installs.cancel("5");
            std::future::pending::<()>().await;
        };
        assert!(installs.unless_cancelled("5", cancelled, work).await.is_none());
        // Its costumes may still be being checked.
        tell.checked(1, 2);
        assert_eq!(progress(), [json!(0.35), Value::Null]);

        // Installed again, it isn't cancelled by that, and one that is through is no longer listed.
        let (cancelled, tell) = (installs.begin("5"), Telling::new(&Events::new(sent.clone()), &p.id));
        let work = async { Looking(tell).done() };
        assert!(installs.unless_cancelled("5", cancelled, work).await.is_some());
        assert_eq!(progress(), [json!(1.0)]);
        assert!(installs.all().is_empty());
    }

    fn art() -> Art {
        [costume_render::CSP, costume_render::STC, costume_render::BP]
            .map(|(width, height)| crate::extra_slots::Image { width, height, rgba: vec![255; (width * height * 4) as usize] })
    }

    #[tokio::test]
    async fn a_drawn_skin_gets_the_pictures_asked_for_and_the_page_is_told() {
        let dir = crate::online::testing::temp_dir("art-drawn");
        let sha = "a".repeat(64);
        ppo_common::fs_stat::create_dir_all(dir.join("skins").join("library")).unwrap();
        let skin = json!({
            "sha256": sha, "size": 1, "build": "pplus", "fighter": 11, "kind": 11, "baseSlot": 0, "enabled": true, "name": "Sans",
            "source": { "kind": "file" }, "addedAt": 1, "checks": { "bones": "same", "unpacked": 1, "fits": true },
        });
        std::fs::write(dir.join("skins").join("library.json"), json!({ "v": 1, "skins": [skin] }).to_string()).unwrap();
        let sent = ppo_ipc::RecordedEvents::new();
        let (wanted, lock) = (Wanted::default(), Lock::default());
        let drawn = art_drawn(&wanted, &lock, &dir, &Events::new(sent.clone()));
        let told = |sent: Arc<ppo_ipc::RecordedEvents>| async move {
            for _ in 0..500 {
                let got = sent.take();
                if !got.is_empty() {
                    return got;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            panic!("the page was told nothing");
        };

        wanted.lock().unwrap().insert(sha.clone(), ["bp", "stc"].map(String::from).into());
        drawn(sha.clone(), Some(art()));
        assert_eq!(told(sent.clone()).await, [(SKINS_PICTURES_MADE.to_owned(), json!({ "sha256": sha, "made": true }))]);
        let skin = open_library(&dir).get(&sha).unwrap().clone();
        assert_eq!((skin.has_csp, skin.has_stc, skin.has_bp, skin.custom.len()), (false, true, true, 2));

        let ask = |kinds: [&str; 2]| wanted.lock().unwrap().insert(sha.clone(), kinds.map(String::from).into());
        ask(["bp", "stc"]);
        drawn(sha.clone(), None);
        assert_eq!(told(sent.clone()).await[0].1["made"], json!(false));

        // One of two cancelled: the other is still made. Both: nothing is, and the page is told nothing.
        let cancel = |kind: &str| unwant(&wanted, vec![Asked { sha256: sha.clone(), kinds: vec![kind.into()] }]);
        ask(["bp", "csp"]);
        assert!(cancel("bp").is_empty());
        assert_eq!(cancel("csp"), [sha.as_str()]);
        drawn(sha.clone(), Some(art()));
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(sent.take().is_empty());
        assert!(!open_library(&dir).get(&sha).unwrap().has_csp);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_entry_has_one_turn_at_a_time() {
        let (a, b) = (turn_of("gamebanana-5"), turn_of("gamebanana-5"));
        assert!(Arc::ptr_eq(&a, &b));
        assert!(!Arc::ptr_eq(&a, &turn_of("gamebanana-6")));
        let _held = a.try_lock().unwrap();
        assert!(b.try_lock().is_err());
    }

    /// A Project+ card with Mario's costumes 00 and 06 (another skeleton) and Game & Watch's 0, 1 and 20.
    fn card(dir: &Path) -> PathBuf {
        use crate::stock::tests::stock_file;
        use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
        let card = dir.join("sd.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        let masq = |list: &[u8]| {
            let mut m = [list, &[0x0c, 0]].concat();
            m.resize(102, 0);
            m
        };
        let image = |c: u8| crate::extra_slots::Image { width: 32, height: 32, rgba: [c, 0, 0, 255].repeat(32 * 32) };
        let textures = |names: &[&str]| {
            let of = |n: &&str| crate::brres_edit::NewTexture { name: n.to_string(), source: image(0).pixels(32, 32) };
            crate::brres_edit::new_brres(&names.iter().map(of).collect::<Vec<_>>()).unwrap()
        };
        for (path, data) in [
            ("pf/info/costumeslots/00.masq", masq(&[0, 0, 9, 6])),
            ("pf/fighter/mario/FitMario00.pac", stock_file(0)),
            ("pf/fighter/mario/FitMario06.pac", stock_file(1)),
            ("pf/info/costumeslots/18.masq", masq(&[0, 0, 1, 1, 2, 20])),
            ("pf/fighter/gamewatch/FitGameWatch00.pac", stock_file(0)),
            ("pf/fighter/gamewatch/FitGameWatch01.pac", stock_file(0)),
            ("pf/menu/common/char_bust_tex/MenSelchrFaceB000.brres", textures(&["MenSelchrFaceB.001", "MenSelchrFaceB.002"])),
            ("pf/menu/common/StockFaceTex.brres", textures(&["InfStc.0001", "InfStc.0002"])),
            ("pf/info/portrite/InfFace0002.brres", textures(&["InfFace.0002"])),
        ] {
            vol.write_file(&format!("/Project+/{path}"), &data).unwrap();
        }
        vol.close().unwrap();
        card
    }

    fn library(dir: &Path, card: &Path, file: &str, count: u8) -> (Library, Vec<String>) {
        let mut lib = Library::open(dir);
        let mut shas = Vec::new();
        for i in 1..=count {
            let found = find_skins(vec![ArchiveFile { path: format!("{file}.pac"), data: crate::stock::tests::skin_file(0, i) }]);
            shas.extend(lib.add(found, Some(card), SkinSource::File, "Skin").unwrap().added.into_iter().map(|s| s.sha256));
        }
        (lib, shas)
    }

    #[test]
    fn game_and_watch_has_room_for_two_and_a_third_takes_a_costumes_place() {
        let dir = crate::online::testing::temp_dir("room");
        let card = card(&dir);
        let (mut lib, shas) = library(&dir, &card, "FitGameWatch00", 3);
        assert_eq!(shas.len(), 3);
        let room = |lib: &Library| lib.extra_room(&card)[&shas[2]];
        assert_eq!(room(&lib), 2);
        lib.set_enabled(&shas[0], true).unwrap();
        lib.set_enabled(&shas[1], true).unwrap();
        assert_eq!(room(&lib), 0);
        assert_eq!(skins_json(&lib, &card.to_string_lossy())["skins"][2]["room"], json!(0));
        // His first two costumes share their file.
        let of = PplusCostumes::read(&open_card(&card).unwrap(), 0x14).unwrap();
        assert_eq!((of.css_slots(0), of.css_slots(1)), (vec![0, 1], vec![2]));
        // One turned on all the same is off again: it isn't in the game. In a costume's place it is.
        lib.set_enabled(&shas[2], true).unwrap();
        assert_eq!(lib.drop_unplaced(&card).unwrap(), 1);
        assert!(!lib.get(&shas[2]).unwrap().enabled);
        lib.set_replace(&shas[2], PPLUS, Some(1)).unwrap();
        assert_eq!(lib.drop_unplaced(&card).unwrap(), 0);
        assert!(lib.get(&shas[2]).unwrap().enabled && room(&lib) == 0);
        assert_eq!(lib.assign(&card).unwrap().1.len(), 2);
        // An extra one put in a costume's place makes room; another skin there is off then.
        lib.set_replace(&shas[0], PPLUS, Some(1)).unwrap();
        assert_eq!(room(&lib), 1);
        assert!(!lib.get(&shas[2]).unwrap().enabled);
        lib.set_enabled(&shas[0], false).unwrap();
        assert!(lib.replacing().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Nothing is picked in a replay: no extra slot, but the file for a player who played in the skin, whose game
    /// is told of it in the playback Dolphin's folder. The library stays as it is.
    #[test]
    fn a_replays_card_has_the_skins_that_are_on_and_no_extra_slots() {
        let dir = crate::online::testing::temp_dir("replay-overlay");
        let card = card(&dir);
        let (mut lib, shas) = library(&dir, &card, "FitMario00", 1);
        let (out, online) = (dir.join("a.overlay"), dir.join("Online"));
        let builds = [BuildCard { id: PPLUS.into(), name: "Project+".into(), card: card.clone(), folder: "Project+".into() }];
        let write = |use_| card_list(&dir, &online, &builds, use_, &|_| PlayerFiles::default()).unwrap();
        let told = || std::fs::read_to_string(online.join("skins.json")).unwrap();
        // None on: no overlay.
        assert!(!replay_overlay(&dir, &card, &online, &out, &PlayerFiles::default()).unwrap());
        lib.set_enabled(&shas[0], true).unwrap();
        let library = std::fs::read(dir.join("skins/library.json")).unwrap();
        for use_ in [ListUse::Replays { running: false }, ListUse::Renders] {
            write(use_);
            assert!(told().contains(&shas[0][..12]), "{}", told());
            std::fs::remove_file(online.join("skins.json")).unwrap();
        }
        assert!(std::fs::read(dir.join("skins/library.json")).unwrap() == library);
        let overlay = std::fs::read(dir.join("skins/cards/pplus.replays.overlay")).unwrap();
        let has = |overlay: &[u8], text: &str| overlay.windows(text.len()).any(|w| w == text.as_bytes());
        // (The library's file is read where it is; the new number's file and the CSS's lists are Play's alone.)
        assert!(has(&overlay, &format!("{}.pac", shas[0])));
        write(ListUse::Training);
        let training = std::fs::read(dir.join("skins/cards/pplus.overlay")).unwrap();
        let slots = |overlay: &[u8]| overlay.windows(6).filter(|w| *w == [0, 0, 9, 6, 0, 50]).count();
        assert_eq!((slots(&overlay), slots(&training)), (0, 1));
        // Training Mode has no online game to tell.
        assert!(!online.join("skins.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_log_names_the_skins_of_a_start_and_why_one_is_offline_only() {
        let dir = crate::online::testing::temp_dir("skins-text");
        let card = card(&dir);
        let (mut lib, shas) = library(&dir, &card, "FitMario00", 2);
        for sha in &shas {
            lib.set_enabled(sha, true).unwrap();
        }
        let mut play = make_overlay(&dir, &card, &dir.join("a.overlay"), &PlayerFiles::default()).unwrap().unwrap();
        let lib = open_library(&dir);
        assert_eq!(play.own.len(), 2);
        let name = &lib.get(&shas[0]).unwrap().name;
        let line = |o: &play_files::OwnSlot, shows: &str| format!("Mario slot {} ({}) \"{name}\", a file, {shows}", o.slot, &o.ids[..12]);
        assert_eq!(skins_text(&lib, &play)[0], line(&play.own[0], "online"));
        play.own[0].online = false;
        assert_eq!(skins_text(&lib, &play)[0], line(&play.own[0], "offline only: no room on the card"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_skin_takes_the_place_of_a_project_plus_costume_with_its_pictures() {
        use ppo_brawl_assets::formats::brres::parse_brres;
        let dir = crate::online::testing::temp_dir("replace-pplus");
        let card = card(&dir);
        let (mut lib, shas) = library(&dir, &card, "FitMario00", 1);
        let vol = open_card(&card).unwrap();
        // Everyone in that costume has it here, so only one with the same skeleton can be replaced.
        let slots = pplus_slots(&lib, &card, &StockPictures::default(), &shas[0]).unwrap();
        let one = |i: usize| (slots[i]["no"].clone(), slots[i]["online"].clone(), slots[i]["css"].clone(), slots[i]["portraits"].as_array().unwrap().len());
        assert_eq!([one(0), one(1)], [(json!(0), json!(true), json!([0]), 1), (json!(6), json!(false), json!([1]), 1)]);
        assert!(may_replace(&lib, &card, &shas[0], 0).unwrap() && !may_replace(&lib, &card, &shas[0], 6).unwrap());
        // Nor may the others see it as that one (CSS slot 1), unless it is for offline play: then nobody has it online.
        let others = |i: usize| slots[i]["others"].clone();
        assert_eq!([others(0), others(1)], [json!(true), json!(false)]);
        let skin = lib.get(&shas[0]).unwrap().clone();
        let pac = std::fs::read(lib.pac_path(&shas[0])).unwrap();
        let of = PplusCostumes::read(&vol, 0).unwrap();
        let may = |skin: &LibrarySkin, slot| of.may_stand_for(skin, &pac, slot);
        assert_eq!([0, 1, 99].map(|slot| may(&skin, slot)), [true, false, false]);
        let mut offline = skin.clone();
        offline.checks.verdict = Some(crate::library::Verdict::OfflineOnly);
        assert!(may(&offline, 1) && !may(&offline, 99));
        let kept = |slot| {
            let skin = LibrarySkin { fallback: Some(slot), ..skin.clone() };
            let seen = Costumes::default().online_skin(&lib, &vol, skin, None).unwrap();
            assert!(seen.fitted.is_none());
            seen.skin.fallback
        };
        assert_eq!([kept(0), kept(1)], [Some(0), None]);
        let replaced = |lib: &Library, vol: &Fat32Volume| {
            let mut files = Vec::new();
            replace_costumes(lib, vol, &mut files, true, |_, _| true).unwrap();
            files
        };
        lib.set_replace(&shas[0], PPLUS, Some(6)).unwrap();
        assert!(replaced(&lib, &vol).is_empty());
        lib.set_replace(&shas[0], PPLUS, Some(0)).unwrap();
        let files = replaced(&lib, &vol);
        assert!(files.len() == 1 && files[0].path == "/Project+/pf/fighter/mario/FitMario00.pac");
        assert!(files[0].data == std::fs::read(lib.pac_path(&shas[0])).unwrap());
        // Nor one another tool changed: the other players have Project+'s.
        let mut w = Fat32Volume::open_with(&card, true).unwrap();
        w.write_file(crate::stock::CODESET, b"x").unwrap();
        w.close().unwrap();
        let vol = open_card(&card).unwrap();
        assert!(replaced(&lib, &vol).is_empty());

        // Costume 06 is CSS slot 1: its portrait, stock icon and battle portrait, and nobody else's.
        let red = crate::extra_slots::Image { width: 32, height: 32, rgba: [255, 0, 0, 255].repeat(32 * 32) };
        let of = PplusCostumes::read(&vol, 0).unwrap();
        let mut files = Vec::new();
        let look = ReplacedLook { kind: 0, slots: of.css_slots(6), csp: Some(red.clone()), stc: Some(red.clone()), bp: Some(red) };
        replace_pictures(&vol, PPLUS_ROOT, &mut files, &[look]).unwrap();
        let tex = |data: &[u8], name: &str| parse_brres(data).unwrap().files.into_iter().find(|f| f.tag == "TEX0" && f.name == name).unwrap().data;
        assert_eq!(files.len(), 3);
        for f in &files {
            let old = vol.read_file(&f.path).unwrap();
            match f.path.rsplit('/').next().unwrap() {
                "InfFace0002.brres" => assert_eq!(f.data.len(), old.len()),
                "StockFaceTex.brres" => assert!(tex(&f.data, "InfStc.0001") == tex(&old, "InfStc.0001") && f.data.len() > old.len()),
                _ => assert!(tex(&f.data, "MenSelchrFaceB.001") == tex(&old, "MenSelchrFaceB.001") && tex(&f.data, "MenSelchrFaceB.002") != tex(&old, "MenSelchrFaceB.002")),
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Costume 03's bones are a hair away from 00's (Ganondorf's in Melee's clothes; Discord, 2026-12-26): a skin of
    /// 00's could take its place, but not be seen as it. The match plays with the file fitted to the costume the others
    /// see, and the ids are that file's: a player with the library's own has another skeleton.
    #[test]
    fn a_skin_is_fitted_to_the_costume_the_others_see() {
        use skin_check::fixtures::{bones, costume, lz11_literals, Bone};
        let dir = crate::online::testing::temp_dir("seen-as");
        let card = card(&dir);
        let mut near = bones(3);
        near[2] = Bone { x: near[2].x + 0.005, ..near[2].clone() };
        let near = lz11_literals(&costume(&near, 0));
        let mut w = Fat32Volume::open_with(&card, true).unwrap();
        let mut masq = vec![0u8; 102];
        masq[..8].copy_from_slice(&[0, 0, 9, 6, 3, 3, 0x0c, 0]);
        w.write_file("/Project+/pf/info/costumeslots/00.masq", &masq).unwrap();
        w.write_file("/Project+/pf/fighter/mario/FitMario03.pac", &near).unwrap();
        w.close().unwrap();
        let (mut lib, shas) = library(&dir, &card, "FitMario00", 1);
        let sha = &shas[0];
        let slots = pplus_slots(&lib, &card, &StockPictures::default(), sha).unwrap();
        let may = |k: &str| slots.as_array().unwrap().iter().map(|s| (s["css"][0].as_u64().unwrap(), s[k].as_bool().unwrap())).collect::<Vec<_>>();
        assert_eq!(may("others"), [(0, true), (1, false), (2, true)]);
        assert_eq!(may("others"), may("online"));

        let stock = |file: &[u8]| skin_check::check_costume(file).unwrap();
        let start = |lib: &mut Library, replaces: Option<u32>, fallback: Option<u32>| {
            match replaces {
                Some(no) => lib.set_replace(sha, PPLUS, Some(no)).unwrap(),
                None => lib.set_enabled(sha, true).unwrap(),
            }
            lib.set_fallback(sha, fallback).unwrap();
            let play = make_overlay(&dir, &card, &dir.join("a.overlay"), &PlayerFiles::default()).unwrap().unwrap();
            assert_eq!(skins_text(lib, &play).len(), 1);
            play
        };
        let fitted_to_03 = |play: &play_files::PlayFiles, ids: &str| {
            let file = &play.files[0].data;
            assert!(play.files.len() == 1 && play.virtual_files.is_empty());
            assert_eq!(skin_check::same_skeletons(&stock(file), &stock(&near)), Ok(()));
            assert!(ids.starts_with(&crate::library::sha256_hex(file)[..12]));
            assert_eq!(ids.len(), 24);
        };
        // An extra costume: the library's file, until the others are to see costume 03.
        let play = start(&mut lib, None, None);
        assert!(play.files.is_empty() && play.virtual_files.len() == 1 && play.own[0].ids.starts_with(&sha[..12]));
        let play = start(&mut lib, None, Some(2));
        assert_eq!(play.own[0].base_slot, 2);
        fitted_to_03(&play, &play.own[0].ids);
        // In the place of 03: fitted to it, and to 00 (the library's file) when the others see that.
        let play = start(&mut lib, Some(3), None);
        assert_eq!(play.replaced[0].base_slot, None);
        fitted_to_03(&play, &play.replaced[0].ids);
        let play = start(&mut lib, Some(3), Some(0));
        assert_eq!(play.replaced[0].base_slot, Some(0));
        assert!(play.files.is_empty() && play.replaced[0].ids.starts_with(&sha[..12]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_file_with_the_costume_is_installed() {
        let best = |names: &[&str]| {
            let files: Vec<ListingFile> = names
                .iter()
                .map(|n| ListingFile { id: 0, name: n.to_string(), size: 1, url: String::new(), readable: !n.ends_with(".txt"), md5: String::new() })
                .collect();
            best_file(&files).map(|f| f.name.clone())
        };
        assert_eq!(best(&["mario_vbrawl.zip", "mario.zip", "mario_projectm.zip"]).as_deref(), Some("mario_projectm.zip"));
        assert_eq!(best(&["shellmet_mario_csproject.zip", "shellmet_mario.zip"]).as_deref(), Some("shellmet_mario.zip"));
        assert_eq!(best(&["icemario_blue_dolphin.zip", "iceflowermariowii.zip"]).as_deref(), Some("iceflowermariowii.zip"));
        assert_eq!(best(&["notes.txt"]), None);
    }
}
