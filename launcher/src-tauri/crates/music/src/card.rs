//! What a Brawl build's card says about its music (docs/design/music.md §1): the stages with their
//! layouts, the list each one plays, and the lists.

use crate::tlst::{self, Entry};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use serde::Serialize;
use std::collections::BTreeMap;

/// Builds without a song file on their card, whose codes play only the disc's: the player's own play there through our
/// plugin (own_songs.cpp).
const PLUGIN_PLAYS_CARD_SONGS: [&str; 1] = ["vbrawl"];

/// Builds whose code never draws a song with an id from [`HIDDEN_FROM`] up (`gmCheckBGMIDUseEnable` in MyMusic.asm). REX
/// and Raturdays leave that out, and such songs of theirs play.
const HIDE_SONGS: [&str; 2] = ["pplus", "cobalt-x"];
pub const HIDDEN_FROM: u32 = 0xFE00;

/// The menu's list. This one and [`ROOM`] are the only ones of no stage that the tab shows.
pub const MENU: &str = "Menu";
/// Lists whose songs the game also asks for by id: a song that is off stays in them, at odds 0.
pub const KEEP_ALL: [&str; 2] = ["Results", "Credits"];
/// The online waiting room's list. The room is the stage Training Room, so the game reads [`ROOM_STAGE`] for both: this
/// one is no file of its own but a second set of odds in that one ([`tlst::write_with_room`]), which our plugin draws by.
pub const ROOM: &str = "Waiting_Room";
pub const ROOM_STAGE: &str = "Training_Room";
/// "Online Training Room": what the plugin plays there while the player has changed nothing (training_room.cpp).
const ROOM_SONG: u32 = 0x26FF;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Layout {
    /// The buttons held on the stage select for it ("L", "R", "Z", "Y+L"; "" for none).
    pub keys: Vec<String>,
    pub list: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Stage {
    /// The stage id (`srStageKind`), as the page's stage tables have it.
    pub id: u32,
    /// One for each list.
    pub layouts: Vec<Layout>,
}

/// One list as the build ships it, and as the card has it now (My Music, the game's own switcher, writes there).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct List {
    pub shipped: Vec<Entry>,
    pub card: Vec<Entry>,
}

#[derive(Debug, Clone, Default)]
pub struct CardMusic {
    /// `<root>/sound` on the card.
    pub sound: String,
    /// The folders with the lists: the game's, and the one its own netplay codes read.
    pub folders: Vec<&'static str>,
    /// The player's own songs can be added.
    pub custom: bool,
    hides: bool,
    pub stages: Vec<Stage>,
    /// By the names the stages have for them.
    pub lists: BTreeMap<String, List>,
    /// Where a song of the build is, by its key (changes.rs): the first list that has it, and its place there.
    first: BTreeMap<String, (String, usize)>,
}

impl CardMusic {
    /// A song of the build by its key, from any of its lists.
    pub fn song(&self, key: &str) -> Option<&Entry> {
        let (list, at) = self.first.get(key)?;
        self.lists.get(list)?.shipped.get(*at)
    }

    /// The songs whose files are on the card, by their keys: a list can name some that are not.
    pub fn songs_there(&self, vol: &Fat32Volume) -> Result<Vec<(&str, &Entry)>, String> {
        let text = |e: ppo_brawl_assets::js::Error| e.to_string();
        let mut there = std::collections::HashSet::new();
        let top = vol.lookup(&format!("{}/strm", self.sound)).map_err(text)?;
        let mut folders: Vec<_> = top.into_iter().map(|d| (String::new(), d.first_cluster)).collect();
        while let Some((path, at)) = folders.pop() {
            for e in vol.list_dir(at).map_err(text)? {
                let name = format!("{path}{}", e.name.to_lowercase());
                match e.is_directory {
                    true if e.name.starts_with('.') => {}
                    true => folders.push((format!("{name}/"), e.first_cluster)),
                    false => drop(there.insert(name)),
                }
            }
        }
        let of = |key: &String| self.song(key).filter(|e| e.id >= tlst::FIRST_CARD_ID);
        let has = |e: &Entry| e.file.as_ref().is_some_and(|f| there.contains(&format!("{}.brstm", f.to_lowercase().replace('\\', "/"))));
        Ok(self.first.keys().filter_map(|k| Some((k.as_str(), of(k).filter(|e| has(e))?))).collect())
    }

    /// The build has this song in a list, but never plays it from there.
    pub fn hides(&self, id: u32) -> bool {
        self.hides && id >= HIDDEN_FROM
    }
}

/// The buttons of an `.asl` entry: the GameCube controller's bits. None for the entries no button picks alone (0x4000
/// and up: random, events).
pub fn keys_of(flags: u16) -> Option<String> {
    const BUTTONS: [(u16, &str); 8] =
        [(0x800, "Y"), (0x400, "X"), (0x200, "B"), (0x100, "A"), (0x1000, "Start"), (0x40, "L"), (0x20, "R"), (0x10, "Z")];
    if flags >= 0x4000 {
        return None;
    }
    Some(BUTTONS.iter().filter(|(bit, _)| flags & bit != 0).map(|(_, name)| *name).collect::<Vec<_>>().join("+"))
}

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?)))
}

pub fn text_at(b: &[u8], at: usize) -> Option<String> {
    let text = b.get(at..)?;
    Some(String::from_utf8_lossy(&text[..text.iter().position(|&c| c == 0)?]).into_owned())
}

/// `pf/stage/stageslot/<id>.asl`: (buttons, the layout's `.param`).
pub fn parse_asl(b: &[u8]) -> Option<Vec<(u16, String)>> {
    let (count, names) = (u16_at(b, 4)?, u16_at(b, 6)?);
    (0..count).map(|i| Some((u16_at(b, 8 + i * 4)? as u16, text_at(b, names + u16_at(b, 10 + i * 4)?)?))).collect()
}

/// `pf/stage/stageinfo/<name>.param`: its list.
fn list_of_param(b: &[u8]) -> Option<String> {
    let u32_at = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize);
    text_at(b, u32_at(4)?.checked_add(u32_at(0x18)?)?).filter(|n| !n.is_empty())
}

/// A folder's files with this ending, by their names in lower case without it: the name, the bytes.
pub fn read_folder(vol: &Fat32Volume, dir: &str, ending: &str) -> Result<BTreeMap<String, (String, Vec<u8>)>, String> {
    let text = |e: ppo_brawl_assets::js::Error| e.to_string();
    let mut out = BTreeMap::new();
    let Some(d) = vol.lookup(dir).map_err(text)?.filter(|d| d.is_directory) else { return Ok(out) };
    for e in vol.list_dir(d.first_cluster).map_err(text)? {
        let stem = e.name.len().checked_sub(ending.len()).filter(|n| e.name.is_char_boundary(*n)).map(|n| e.name.split_at(n));
        if let Some((name, _)) = stem.filter(|(_, end)| !e.is_directory && end.eq_ignore_ascii_case(ending)) {
            out.insert(name.to_lowercase(), (name.to_owned(), vol.read_entry(&e).map_err(text)?));
        }
    }
    Ok(out)
}

/// The waiting room's songs by the odds of its stage: Brawl's own alone, where that one is on.
fn room_list(stage: &[Entry]) -> Vec<Entry> {
    let own = stage.iter().any(|e| e.id == ROOM_SONG && e.odds != 0);
    stage.iter().map(|e| Entry { odds: if own && e.id != ROOM_SONG { 0 } else { e.odds }, ..e.clone() }).collect()
}

/// Reads the music of the build in `/<folder>` on the card.
pub fn read(vol: &Fat32Volume, build: &str, folder: &str) -> Result<CardMusic, String> {
    let has = |p: &str| vol.lookup(p).ok().flatten().is_some_and(|e| e.is_directory);
    // (Combo Mode has Brawl's own folder layout under its own.)
    let Some(root) = [format!("/{folder}/pf"), format!("/{folder}/rsbe/pf")].into_iter().find(|r| has(&format!("{r}/sound/tracklist"))) else {
        return Ok(CardMusic::default());
    };
    let sound = format!("{root}/sound");
    let card = read_folder(vol, &format!("{sound}/tracklist"), ".tlst")?;
    let shipped = read_folder(vol, &format!("{sound}/netplaylist"), ".tlst")?;
    let folders = if shipped.is_empty() { vec!["tracklist"] } else { vec!["tracklist", "netplaylist"] };
    let params = read_folder(vol, &format!("{root}/stage/stageinfo"), ".param")?;

    let mut lists: BTreeMap<String, List> = BTreeMap::new();
    let mut add = |name: &str| -> Option<String> {
        let low = name.to_lowercase();
        if let Some(known) = lists.keys().find(|k| k.to_lowercase() == low) {
            return Some(known.clone());
        }
        let (spelled, bytes) = card.get(&low)?;
        let now = tlst::parse(bytes).filter(|l| !l.is_empty())?;
        // My Music never writes to the netplay folder, so that one is as the build shipped it. It is the
        // default only while it lists the same songs.
        let same = |l: &Vec<Entry>| l.len() == now.len() && l.iter().zip(&now).all(|(a, b)| a.id == b.id && a.file == b.file);
        let first = shipped.get(&low).and_then(|(_, b)| tlst::parse(b)).filter(same);
        lists.insert(spelled.clone(), List { shipped: first.unwrap_or_else(|| now.clone()), card: now });
        Some(spelled.clone())
    };
    let mut stages = Vec::new();
    for (stem, (_, asl)) in read_folder(vol, &format!("{root}/stage/stageslot"), ".asl")? {
        let (Ok(id), Some(entries)) = (u32::from_str_radix(&stem, 16), parse_asl(&asl)) else { continue };
        let mut layouts: Vec<Layout> = Vec::new();
        for (flags, param) in entries.iter().filter(|(f, _)| *f < 0xC000) {
            let Some(list) = params.get(&param.to_lowercase()).and_then(|(_, b)| list_of_param(b)).and_then(|n| add(&n)) else { continue };
            let keys = keys_of(*flags);
            match layouts.iter_mut().find(|l| l.list == list) {
                Some(l) => l.keys.extend(keys.filter(|k| !l.keys.contains(k))),
                None => layouts.push(Layout { keys: keys.into_iter().collect(), list }),
            }
        }
        if !layouts.is_empty() {
            stages.push(Stage { id, layouts });
        }
    }
    add(MENU);
    add(ROOM_STAGE);
    if let Some(l) = lists.get(ROOM_STAGE) {
        lists.insert(ROOM.to_owned(), List { shipped: room_list(&l.shipped), card: room_list(&l.card) });
    }
    let custom = PLUGIN_PLAYS_CARD_SONGS.contains(&build) || has(&format!("{sound}/strm"));
    let mut first = BTreeMap::new();
    for (name, list) in &lists {
        for (at, key) in crate::changes::keys(&list.shipped).into_iter().enumerate() {
            first.entry(key).or_insert_with(|| (name.clone(), at));
        }
    }
    Ok(CardMusic { sound, folders, custom, hides: HIDE_SONGS.contains(&build), stages, lists, first })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
    use std::path::{Path, PathBuf};

    pub fn song(id: u32, title: &str, odds: u8) -> Entry {
        Entry { id, title: Some(title.into()), odds, volume: 80, ..Default::default() }
    }
    pub fn card_song(id: u32, file: &str, odds: u8) -> Entry {
        Entry { file: Some(file.into()), volume: 70, ..song(id, file, odds) }
    }

    fn asl(entries: &[(u16, &str)]) -> Vec<u8> {
        let names = 8 + entries.len() * 4;
        let mut out = b"ASL\0".to_vec();
        out.extend((entries.len() as u16).to_be_bytes());
        out.extend((names as u16).to_be_bytes());
        let mut text = Vec::new();
        for (flags, name) in entries {
            out.extend(flags.to_be_bytes());
            out.extend((text.len() as u16).to_be_bytes());
            text.extend(name.as_bytes());
            text.push(0);
        }
        out.extend(text);
        out
    }

    fn param(list: &str) -> Vec<u8> {
        let mut out = vec![0; 0x2c];
        out[..4].copy_from_slice(b"STEX");
        out[4..8].copy_from_slice(&0x2cu32.to_be_bytes());
        out[0x18..0x1c].copy_from_slice(&2u32.to_be_bytes());
        out.extend(b"x\0");
        out.extend(list.as_bytes());
        out.push(0);
        out
    }

    /// A card with a stage of three layouts and two lists, one stage more, and the menu's list.
    pub fn small_card(dir: &Path) -> PathBuf {
        let card = dir.join("sd.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        let mut put = |p: &str, b: &[u8]| vol.write_file(&format!("/Project+/pf/{p}"), b).unwrap();
        put("stage/stageslot/01.asl", &asl(&[(0, "Battlefield"), (0x40, "Battlefield_L"), (0x20, "Battlefield_R"), (0x4000, "Battlefield"), (0xC000, "Event")]));
        put("stage/stageslot/2A.asl", &asl(&[(0, "Story"), (0x10, "Gone")]));
        for (p, list) in [("Battlefield", "Battlefield"), ("Battlefield_L", "BATTLEFIELD_Melee"), ("Battlefield_R", "Battlefield"), ("Event", "Event"), ("Story", "Story"), ("Gone", "Gone")] {
            put(&format!("stage/stageinfo/{p}.param"), &param(list));
        }
        let battlefield = [song(0x26fc, "Battlefield", 40), song(0x26fa, "Menu 1", 40), card_song(0xF001, "DK/Fear Factory", 40)];
        let melee = [song(0x26fb, "Menu 2", 40), Entry { id: 0xFE00, hidden: 1, ..card_song(0, "Hidden", 40) }];
        let story = [card_song(0xF001, "DK/Fear Factory", 40), card_song(0xF002, "Story", 20)];
        let menu = [song(0x26fa, "Menu 1", 40)];
        let room = [card_song(0xF000, "Launcher", 40), song(0x26ff, "Online Training Room", 40), song(0x270d, "Coin Launcher", 40)];
        for (name, list) in [("Battlefield", &battlefield[..]), ("Battlefield_Melee", &melee), ("Story", &story), ("Menu", &menu), ("Training_Room", &room)] {
            for f in ["tracklist", "netplaylist"] {
                put(&format!("sound/{f}/{name}.tlst"), &tlst::write(list));
            }
        }
        put("sound/strm/DK/Fear Factory.brstm", &[1; 5000]);
        put("sound/strm/Story.brstm", &[2; 9000]);
        vol.close().unwrap();
        card
    }

    pub fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ppo-music-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_card_has_its_stages_layouts_and_lists() {
        let dir = temp_dir("card");
        let card = small_card(&dir);
        let music = read(&Fat32Volume::open(&card).unwrap(), "pplus", "Project+").unwrap();
        let layout = |keys: &[&str], list: &str| Layout { keys: keys.iter().map(|k| k.to_string()).collect(), list: list.into() };
        assert_eq!(music.stages, [
            Stage { id: 1, layouts: vec![layout(&["", "R"], "Battlefield"), layout(&["L"], "Battlefield_Melee")] },
            Stage { id: 0x2a, layouts: vec![layout(&[""], "Story")] },
        ]);
        assert_eq!(music.lists.keys().collect::<Vec<_>>(), ["Battlefield", "Battlefield_Melee", "Menu", "Story", "Training_Room", "Waiting_Room"]);
        assert_eq!(music.lists[ROOM].shipped.iter().map(|e| e.odds).collect::<Vec<_>>(), [0, 40, 0]);
        // (A list without that song, as Cobalt's: all of it plays there.)
        assert_eq!(room_list(&[song(0x270d, "Coin Launcher", 40)])[0].odds, 40);
        assert!(music.custom && music.folders == ["tracklist", "netplaylist"]);
        let there = music.songs_there(&Fat32Volume::open(&card).unwrap()).unwrap();
        assert_eq!(there.iter().map(|(k, _)| *k).collect::<Vec<_>>(), ["f:DK/Fear Factory", "f:Story"]);
        assert!(music.hides(0xFE00) && !music.hides(0xF001));
        assert!(!read(&Fat32Volume::open(&card).unwrap(), "rex", "Project+").unwrap().hides(0xFE00));
        assert!(read(&Fat32Volume::open(&card).unwrap(), "x", "Other").unwrap().lists.is_empty());
        assert_eq!(keys_of(0x840).as_deref(), Some("Y+L"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
