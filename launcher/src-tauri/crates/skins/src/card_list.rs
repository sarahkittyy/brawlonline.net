//! The list of cards a Dolphin starts with (`[Core] WiiSDCardList`, Dolphin's OpenListedSDCard): for
//! each Brawl build its card, the overlay with the player's skins, the file the game's own writes are
//! kept in, and the build's folder of custom textures. Every build in one list, because a search of
//! several games switches between them in the same Dolphin. In `<userData>/skins/cards/`:
//! `<build>.overlay`, `<build>.writes`, `play.json` (or another use's). EmissaryRecomp reads the same
//! overlays from a list of its own beside it ([`recomp_list`]).

use crate::build_pictures::{paint_all, picture_files, BuildLook};
use crate::card_overlay::{write_play_overlay, CardFile, VirtualFile};
use crate::card_writes::{put_on_card, JOURNAL_MAGIC};
use crate::extra_slots::Image;
use crate::fighters::{by_cosmetic, missing_from};
use crate::library::{Library, PPLUS};
use crate::pack::DiscRead;
use crate::replace::BuildCostumes;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_core::Scope;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const LOG: Scope = Scope::new("skins/cards");

/// The folder on the card of the build whose costumes are Brawl's own.
pub(crate) const VANILLA: &str = "vBrawl";

/// A Brawl build on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildCard {
    /// "pplus", or its id in the games catalog ("cobalt-x").
    pub id: String,
    pub name: String,
    pub card: PathBuf,
    /// Its folder on the card ("Cobalt").
    pub folder: String,
}

/// Files of the player's that go on a build's card with its skins: their music (ppo-music).
#[derive(Debug, Clone, Default)]
pub struct PlayerFiles {
    pub files: Vec<CardFile>,
    /// Read from this machine as the game reads them.
    pub hosted: Vec<VirtualFile>,
    /// Textures of the stage select, by name: the pictures of the player's stages (ppo-stages).
    pub stage_select: Vec<(String, Image)>,
}

impl PlayerFiles {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.hosted.is_empty() && self.stage_select.is_empty()
    }

    /// The bytes they take on the card.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.data.len() as u64).chain(self.hosted.iter().map(|h| u64::from(h.size))).sum()
    }
}

/// What a list is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListUse {
    /// Online: only skins that are safe there. `running`: that Dolphin is open already, and what it
    /// has read stays as it is.
    Play { running: bool },
    /// A game alone, offline: every skin that can be used.
    Offline,
    /// Training Mode: a Project+ card of its own (`builds` has that one alone), offline.
    Training,
    /// Replays and watched games: the skins that are safe online, nothing the game writes is kept. `running`: a
    /// Dolphin that reads this list is open, and what it has read stays as it is.
    Replays { running: bool },
    /// The hidden Dolphin that makes videos of replays, likewise (one runs at a time).
    Renders,
    /// A hidden Dolphin that makes a snapshot of a build for Play: the same overlays, nothing kept.
    Snapshot,
    /// Skin previews, an older Project+ release's replays, and rooms where everyone plays the host's card: the texture folders alone.
    Textures,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Entry {
    card: String,
    size: u64,
    /// The card's time, in seconds since 1970 (Dolphin's) and in milliseconds.
    time: u64,
    #[serde(rename = "timeMs")]
    time_ms: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    overlay: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    writes: String,
    textures: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct List {
    version: u32,
    cards: Vec<Entry>,
}

/// The build's folder in `Load/Textures`. What is in it shows in that build alone, on top of
/// `RSBE01`, the folder every Brawl build shares.
pub fn texture_folder(build: &str) -> String {
    format!("RSBE01-{build}")
}

pub fn cards_dir(user_data: &Path) -> PathBuf {
    user_data.join("skins").join("cards")
}

/// EmissaryRecomp's list (its `BRAWL_SD_CARD_LIST`) of the same cards as the list `file`: a line
/// `<card>\t<size>\t<time, in seconds>\t<overlay>\t<writes>` for each card with an overlay.
pub fn recomp_list(file: &Path) -> PathBuf {
    file.with_extension("cards.txt")
}

fn recomp_lines(list: &List) -> String {
    let with_skins = list.cards.iter().filter(|c| !c.overlay.is_empty());
    with_skins.map(|c| format!("{}\t{}\t{}\t{}\t{}\n", c.card, c.size, c.time, c.overlay, c.writes)).collect()
}

fn card_stamp(card: &Path) -> Option<(u64, u64)> {
    let meta = ppo_common::fs_stat::metadata(card).ok()?;
    let time = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((meta.len(), time.as_millis() as u64))
}

fn read_list(file: &Path) -> List {
    std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_whole(file: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, file)).map_err(|e| format!("{}: {e}", file.display()))
}

/// The files that put `build`'s skins on its card, with their pictures.
fn replaced_files(library: &Library, build: &BuildCard, disc: Option<&DiscRead>, online: bool) -> Result<Vec<CardFile>, String> {
    let mut wanted: Vec<_> = library.all().iter().filter_map(|s| Some((s, *s.replaces.get(&build.id)?))).collect();
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    wanted.sort_by_key(|(s, no)| (s.fighter, *no));
    let vol = Fat32Volume::open(&build.card).map_err(|e| format!("Could not read the SD card: {e}"))?;
    let root = format!("/{}", build.folder);
    let mut out = Vec::new();
    let mut looks = Vec::new();
    let mut costumes: Option<(u32, BuildCostumes)> = None;
    for (skin, no) in wanted {
        let Some(fighter) = by_cosmetic(skin.fighter).filter(|f| !missing_from(&build.id).contains(&f.kind)) else { continue };
        if costumes.as_ref().is_none_or(|(f, _)| *f != skin.fighter) {
            costumes = Some((skin.fighter, BuildCostumes::read(&vol, &root, fighter, disc, None)?));
        }
        let of = &costumes.as_ref().unwrap().1;
        let pac = std::fs::read(library.pac_path(&skin.sha256)).map_err(|e| e.to_string())?;
        match of.file_for(&pac, no) {
            Some((file, safe)) if safe || !online => {
                out.push(file);
                looks.push(BuildLook { kind: skin.kind, no, pictures: library.pictures(&skin.sha256) });
            }
            Some(_) => LOG.info(format!("{}: {} plays offline only", build.name, skin.name)),
            None => LOG.warn(format!("{}: {} can't replace costume {no} of {}", build.name, skin.name, of.describe())),
        }
    }
    if !out.is_empty() {
        let pictures = picture_files(&vol, &root, build.folder == VANILLA, disc, &looks);
        LOG.info(format!("{}: {} costumes replaced, {} files with their pictures", build.name, out.len(), pictures.len()));
        out.extend(pictures);
    }
    Ok(out)
}

/// Paints `textures` into `build`'s stage select: the one in `files`, which have the skins' icons in it, or its card's.
fn paint_stage_select(build: &BuildCard, files: &mut Vec<CardFile>, textures: &[(String, Image)]) {
    if textures.is_empty() {
        return;
    }
    let start = std::time::Instant::now();
    let path = format!("/{}/pf/menu2/sc_selmap.pac", build.folder);
    let at = files.iter().position(|f| f.path.eq_ignore_ascii_case(&path));
    let own = at.map(|i| files[i].data.clone()).or_else(|| Fat32Volume::open(&build.card).ok()?.read_file(&path).ok());
    let wanted = textures.iter().map(|(name, img)| (name.clone(), img)).collect();
    let Some(data) = own.and_then(|own| paint_all(&own, &wanted)) else {
        return LOG.warn(format!("{}: the stage select's pictures stay the game's", build.name));
    };
    match at {
        Some(i) => files[i].data = data,
        None => files.push(CardFile { path, data }),
    }
    LOG.info(format!("{}: {} pictures on the stage select, in {:?}", build.name, textures.len(), start.elapsed()));
}

/// Writes the list for `use_`; `pplus` makes Project+'s overlay (the extra slots, library_setup.rs)
/// at the path it is given, false for none. `more`: the other files of the player's for a build, which
/// its overlay has too. Returns the list's file.
pub fn write_list(
    user_data: &Path,
    library: &Library,
    builds: &[BuildCard],
    disc: Option<&DiscRead>,
    use_: ListUse,
    pplus: &dyn Fn(&BuildCard, &Path, &PlayerFiles) -> Result<bool, String>,
    more: &dyn Fn(&BuildCard) -> PlayerFiles,
) -> Result<PathBuf, String> {
    let dir = cards_dir(user_data);
    ppo_common::fs_stat::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let play = dir.join("play.json");
    let file = match use_ {
        ListUse::Play { .. } | ListUse::Offline | ListUse::Training => play,
        ListUse::Replays { .. } => dir.join("replays.json"),
        ListUse::Renders => dir.join("renders.json"),
        ListUse::Snapshot => dir.join("snapshot.json"),
        ListUse::Textures => dir.join("textures.json"),
    };
    // What the game saves is kept only for a game that is played. The others have overlays of their own: Play
    // may write its meanwhile.
    let (kind, keeps) = match use_ {
        ListUse::Play { .. } | ListUse::Offline | ListUse::Training | ListUse::Textures => ("overlay", true),
        ListUse::Replays { .. } => ("replays.overlay", false),
        ListUse::Renders => ("renders.overlay", false),
        ListUse::Snapshot => ("snapshot.overlay", false),
    };
    let old = read_list(&file);
    let mut list = List { version: 1, cards: Vec::new() };
    for build in builds {
        let Some((size, time_ms)) = card_stamp(&build.card) else { continue };
        let card = build.card.to_string_lossy().into_owned();
        let writes = dir.join(format!("{}.writes", build.id));
        // The Dolphin that is open has read this card: its overlay stays, with what the game wrote.
        if use_ == (ListUse::Play { running: true }) && ppo_common::fs_stat::exists(&writes) {
            list.cards.extend(old.cards.iter().find(|c| c.card == card).cloned());
            continue;
        }
        if use_ == (ListUse::Replays { running: true }) {
            if let Some(have) = old.cards.iter().find(|c| c.card == card && (c.size, c.time_ms) == (size, time_ms)) {
                list.cards.push(have.clone());
                continue;
            }
        }
        let mut entry = Entry { card, size, time: time_ms / 1000, time_ms, textures: texture_folder(&build.id), ..Default::default() };
        if use_ != ListUse::Textures {
            let overlay = dir.join(format!("{}.{kind}", build.id));
            let make = |more: &PlayerFiles| {
                // (Project+'s skins leave the stage select as it is.)
                let painted;
                let more = if build.id == PPLUS && !more.stage_select.is_empty() {
                    let mut with = more.clone();
                    paint_stage_select(build, &mut with.files, &std::mem::take(&mut with.stage_select));
                    painted = with;
                    &painted
                } else {
                    more
                };
                let mut files = match (build.id == PPLUS, use_) {
                    // (Project+ offline, from Other Games, has no skins.)
                    (true, ListUse::Offline) => Vec::new(),
                    (true, _) => return pplus(build, &overlay, more),
                    _ => replaced_files(library, build, disc, use_ != ListUse::Offline)?,
                };
                files.extend(more.files.iter().cloned());
                paint_stage_select(build, &mut files, &more.stage_select);
                if files.is_empty() && more.hosted.is_empty() {
                    return Ok(false);
                }
                write_play_overlay(&build.card, &files, &more.hosted, &overlay).map(|()| true)
            };
            let more = more(build);
            let made = make(&more).or_else(|e| {
                if more.is_empty() {
                    return Err(e);
                }
                LOG.error(format!("{}: the music was left out: {e}", build.name));
                make(&PlayerFiles::default())
            });
            match made {
                Ok(true) => {
                    entry.overlay = overlay.to_string_lossy().into_owned();
                    if keeps {
                        entry.writes = writes.to_string_lossy().into_owned();
                    }
                }
                Ok(false) => {
                    let _ = std::fs::remove_file(&overlay);
                }
                // One build's skins that can't be made leave the others (and that build) as they are.
                Err(e) => LOG.error(format!("{}: the skins were left out: {e}", build.name)),
            }
        }
        list.cards.push(entry);
    }
    // A Dolphin that is open may read a card that isn't one of `builds` (Training Mode's, another game's replay).
    if matches!(use_, ListUse::Play { running: true } | ListUse::Replays { running: true }) {
        let others: Vec<_> = old.cards.iter().filter(|c| !c.overlay.is_empty() && !list.cards.iter().any(|l| l.card == c.card)).cloned().collect();
        list.cards.extend(others);
    }
    write_whole(&file, &serde_json::to_vec_pretty(&list).map_err(|e| e.to_string())?)?;
    write_whole(&recomp_list(&file), recomp_lines(&list).as_bytes())?;
    Ok(file)
}

/// Puts what the game wrote in the last Dolphin on the cards it played ([`put_on_card`]). Run when no
/// Dolphin of Play's is open, before anything else changes a card. Writes that can't be put on a card
/// (it changed meanwhile, it is full) are kept beside as `<build>-<time>.writes.kept`.
pub fn keep_written(user_data: &Path) {
    let dir = cards_dir(user_data);
    for c in read_list(&dir.join("play.json")).cards {
        let writes = PathBuf::from(&c.writes);
        if c.writes.is_empty() || !ppo_common::fs_stat::exists(&writes) {
            continue;
        }
        let some = ppo_common::fs_stat::metadata(&writes).is_ok_and(|m| m.len() > JOURNAL_MAGIC.len() as u64);
        let card = Path::new(&c.card);
        let done = if !some {
            Ok(Vec::new())
        } else if card_stamp(card) != Some((c.size, c.time_ms)) {
            Err("the card has changed since".to_owned())
        } else {
            put_on_card(card, Path::new(&c.overlay), &writes)
        };
        match done {
            Ok(files) => {
                if !files.is_empty() {
                    LOG.info(format!("Saved by the game on {}: {}", c.card, files.join(", ")));
                }
                let _ = std::fs::remove_file(&writes);
            }
            Err(e) => {
                let kept = writes.with_file_name(format!("{}-{}.writes.kept", writes.file_stem().unwrap_or_default().to_string_lossy(), c.time_ms));
                LOG.error(format!("What the game saved on {} could not be put on it ({e}): kept as {}", c.card, kept.display()));
                let _ = std::fs::rename(&writes, kept);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brres_edit::{new_brres, NewTexture};
    use crate::import::find_skins;
    use crate::import::ArchiveFile;
    use crate::library::SkinSource;
    use crate::online::testing::temp_dir;
    use crate::stock::tests::{skin_file, stock_file};
    use ppo_brawl_assets::formats::brres::{decode_tex0, list_brres_textures, parse_brres};
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};

    #[test]
    fn a_list_has_each_builds_skins_and_textures() {
        let dir = temp_dir("card-list");
        let card = dir.join("cobalt.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        vol.write_file("/Cobalt/pf/fighter/mario/FitMario00.pac", &stock_file(0)).unwrap();
        vol.write_file("/Cobalt/pf/fighter/mario/FitMario01.pac", &stock_file(1)).unwrap();
        vol.close().unwrap();
        let mut lib = Library::open(&dir);
        let found = find_skins(vec![ArchiveFile { path: "FitMario01.pac".into(), data: skin_file(0, 9) }]);
        let sha = lib.add(found, None, SkinSource::File, "Skin").unwrap().added[0].sha256.clone();
        let builds = [BuildCard { id: "cobalt-x".into(), name: "Cobalt X".into(), card: card.clone(), folder: "Cobalt".into() }];
        let none = |_: &BuildCard, _: &Path, _: &PlayerFiles| Ok(false);
        let no_more = |_: &BuildCard| PlayerFiles::default();
        let entry = |u: ListUse, lib: &Library| read_list(&write_list(&dir, lib, &builds, None, u, &none, &no_more).unwrap()).cards.remove(0);

        // No skin on: the texture folder alone.
        let e = entry(ListUse::Play { running: false }, &lib);
        assert_eq!((e.overlay.as_str(), e.textures.as_str()), ("", "RSBE01-cobalt-x"));
        // In the place of costume 1, whose skeleton is another: offline only.
        lib.set_replace(&sha, "cobalt-x", Some(1)).unwrap();
        assert_eq!(entry(ListUse::Play { running: false }, &lib).overlay, "");
        assert!(entry(ListUse::Offline, &lib).overlay.ends_with("cobalt-x.overlay"));
        // Costume 0: online too. The same skins make the same overlay.
        lib.set_replace(&sha, "cobalt-x", Some(0)).unwrap();
        let e = entry(ListUse::Play { running: false }, &lib);
        let overlay = std::fs::read(&e.overlay).unwrap();
        assert!(e.writes.ends_with("cobalt-x.writes"));
        // EmissaryRecomp's list: the same card and overlay, and nothing without skins.
        let recomp = |name: &str| std::fs::read_to_string(recomp_list(&dir.join("skins/cards").join(name))).unwrap();
        assert_eq!(recomp("play.json"), format!("{}\t{}\t{}\t{}\t{}\n", e.card, e.size, e.time, e.overlay, e.writes));
        let s = entry(ListUse::Snapshot, &lib);
        assert!(s.writes.is_empty() && std::fs::read(&s.overlay).unwrap() == overlay);
        assert_eq!(entry(ListUse::Textures, &lib).overlay, "");
        assert_eq!(recomp("textures.json"), "");

        // A game without the fighter: nothing, though the card has such files.
        let brawl = [BuildCard { id: "vbrawl".into(), ..builds[0].clone() }];
        let ivysaur = find_skins(vec![ArchiveFile { path: "FitPokeFushigisou00.pac".into(), data: skin_file(0, 8) }]);
        let ivysaur = lib.add(ivysaur, None, SkinSource::File, "Ivysaur").unwrap().added[0].clone();
        assert_eq!(ivysaur.kind, 0x22);
        lib.set_replace(&ivysaur.sha256, "vbrawl", Some(0)).unwrap();
        assert!(replaced_files(&lib, &brawl[0], None, false).unwrap().is_empty());
        lib.set_replace(&sha, "vbrawl", Some(0)).unwrap();
        assert_eq!(replaced_files(&lib, &brawl[0], None, false).unwrap().len(), 1);

        // While the Dolphin that reads it is open, a card keeps its overlay.
        std::fs::write(&e.writes, JOURNAL_MAGIC).unwrap();
        lib.set_replace(&sha, "cobalt-x", None).unwrap();
        assert_eq!(entry(ListUse::Play { running: true }, &lib), e);
        assert!(std::fs::read(&e.overlay).unwrap() == overlay);
        keep_written(&dir);
        assert!(!ppo_common::fs_stat::exists(&e.writes));
        assert_eq!(entry(ListUse::Play { running: true }, &lib).overlay, "");

        // The player's music goes on it as well, offline too, but not where only the textures are theirs.
        let song = dir.join("song.brstm");
        std::fs::write(&song, [7; 3000]).unwrap();
        let more = |_: &BuildCard| PlayerFiles {
            files: vec![CardFile { path: "/Cobalt/pf/sound/tracklist/Menu.tlst".into(), data: vec![1; 40] }],
            hosted: vec![VirtualFile { path: "/Cobalt/pf/sound/strm/bo/a.brstm".into(), host: song.clone(), size: 3000 }],
            ..Default::default()
        };
        for (use_, has) in [(ListUse::Play { running: false }, true), (ListUse::Offline, true), (ListUse::Textures, false)] {
            let e = read_list(&write_list(&dir, &lib, &builds, None, use_, &none, &more).unwrap()).cards.remove(0);
            assert_eq!(!e.overlay.is_empty(), has);
        }
        // Without its music when that can't be put there.
        let gone = |b: &BuildCard| PlayerFiles { hosted: vec![VirtualFile { size: u32::MAX, ..more(b).hosted.remove(0) }], ..more(b) };
        let e2 = read_list(&write_list(&dir, &lib, &builds, None, ListUse::Offline, &none, &gone).unwrap()).cards.remove(0);
        assert_eq!(e2.overlay, "");

        // Replays and their videos: overlays of their own, and nothing the game writes is kept. While a Dolphin reads
        // one, it stays (with those of other cards), and Play's list is not touched.
        let play = std::fs::read(dir.join("skins/cards/play.json")).unwrap();
        let file = |u: ListUse, lib: &Library| write_list(&dir, lib, &builds, None, u, &none, &no_more).unwrap();
        lib.set_replace(&sha, "cobalt-x", Some(1)).unwrap();
        assert_eq!(entry(ListUse::Replays { running: false }, &lib).overlay, "");
        lib.set_replace(&sha, "cobalt-x", Some(0)).unwrap();
        for (use_, name) in [(ListUse::Replays { running: false }, "replays"), (ListUse::Renders, "renders")] {
            let list = file(use_, &lib);
            assert_eq!(list.file_name().unwrap().to_str().unwrap(), format!("{name}.json"));
            let e = read_list(&list).cards.remove(0);
            assert!(e.overlay.ends_with(&format!("cobalt-x.{name}.overlay")) && e.writes.is_empty(), "{e:?}");
        }
        let shown = entry(ListUse::Replays { running: false }, &lib);
        lib.set_replace(&sha, "cobalt-x", None).unwrap();
        assert_eq!(entry(ListUse::Replays { running: true }, &lib), shown);
        let list = write_list(&dir, &lib, &[], None, ListUse::Replays { running: true }, &none, &no_more).unwrap();
        assert_eq!(read_list(&list).cards, [shown]);
        assert_eq!(entry(ListUse::Replays { running: false }, &lib).overlay, "");
        assert!(std::fs::read(dir.join("skins/cards/play.json")).unwrap() == play);
        lib.set_replace(&sha, "cobalt-x", Some(0)).unwrap();

        // Training Mode's card: what the game writes is kept for it, also when a search's games are listed meanwhile.
        let own = [BuildCard { id: "pplus".into(), ..builds[0].clone() }];
        let make = |_: &BuildCard, out: &Path, _: &PlayerFiles| std::fs::write(out, b"x").map(|()| true).map_err(|e| e.to_string());
        let list = write_list(&dir, &lib, &own, None, ListUse::Training, &make, &no_more).unwrap();
        let training = read_list(&list).cards.remove(0);
        assert!(training.writes.ends_with("pplus.writes") && training.overlay.ends_with("pplus.overlay"));
        let list = write_list(&dir, &lib, &[], None, ListUse::Play { running: true }, &none, &no_more).unwrap();
        assert_eq!(read_list(&list).cards, [training]);

        // Writes for a card that changed since are kept aside.
        std::fs::write(dir.join("skins/cards/play.json"), serde_json::to_vec(&List { version: 1, cards: vec![Entry { time_ms: 5, ..e.clone() }] }).unwrap()).unwrap();
        std::fs::write(&e.writes, [&JOURNAL_MAGIC[..], &[0; 20]].concat()).unwrap();
        keep_written(&dir);
        assert!(ppo_common::fs_stat::exists(dir.join("skins/cards/cobalt-x-5.writes.kept")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The pictures of the player's stages go on the stage select that already has their skins' icons, else on the
    /// card's own; the rest of it stays.
    #[test]
    fn stages_pictures_go_on_the_stage_select_the_skins_made() {
        let dir = temp_dir("card-list-stage-select");
        let plain = |c: [u8; 4]| Image { width: 8, height: 8, rgba: c.repeat(64) };
        let select = |c: [u8; 4]| {
            let one = |n: &str| NewTexture { name: n.into(), source: plain(c).pixels(8, 8) };
            new_brres(&[one("MenSelmapIcon.01"), one("MenSelmapIcon.02")]).unwrap()
        };
        let pixel = |brres: &[u8], name: &str| -> [u8; 4] {
            let textures = list_brres_textures(&parse_brres(brres).unwrap()).unwrap();
            let t = textures.iter().find(|t| t.tex.name == name).unwrap();
            decode_tex0(&t.tex, t.palette.as_ref()).unwrap().rgba[..4].try_into().unwrap()
        };
        let (red, green, blue) = ([255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]);
        let (path, card) = ("/Cobalt/pf/menu2/sc_selmap.pac", dir.join("cobalt.raw"));
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        vol.write_file(path, &select(red)).unwrap();
        vol.close().unwrap();
        let build = BuildCard { id: "cobalt-x".into(), name: "Cobalt X".into(), card, folder: "Cobalt".into() };
        let textures = [("MenSelmapIcon.02".to_owned(), plain(blue))];

        let mut files = Vec::new();
        paint_stage_select(&build, &mut files, &[]);
        assert!(files.is_empty());
        paint_stage_select(&build, &mut files, &textures);
        assert_eq!((files.len(), files[0].path.as_str()), (1, path));
        assert_eq!((pixel(&files[0].data, "MenSelmapIcon.01"), pixel(&files[0].data, "MenSelmapIcon.02")), (red, blue));

        let mut files = vec![CardFile { path: path.into(), data: select(green) }];
        paint_stage_select(&build, &mut files, &textures);
        assert_eq!(files.len(), 1);
        assert_eq!((pixel(&files[0].data, "MenSelmapIcon.01"), pixel(&files[0].data, "MenSelmapIcon.02")), (green, blue));
        // A name the stage select doesn't have changes nothing.
        let mut files = Vec::new();
        paint_stage_select(&build, &mut files, &[("MenSelmapIcon.77".to_owned(), plain(blue))]);
        assert!(files.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
