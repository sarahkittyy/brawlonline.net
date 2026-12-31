//! A profile as a file, for another player or another PC (docs/design/skin-profiles.md): what is on and where, and where
//! each of it is from. A `.json` when links are all of it; with files of the player's own a `.zip`, whose `profile.json`
//! is the same.
//!
//! It is a stranger's, so nothing in it is taken as it is: [`read`] drops every name, id and address that isn't one.

use crate::store::clean_name;
use crate::zip::Reader;
use ppo_mod_pack::sources::is_mod_host;
use ppo_music::changes::GameMusic;
use ppo_music::library::{Playlist, Song};
use ppo_music::setup::choices::is_game;
use ppo_skins::card_list::texture_folder;
use ppo_skins::hd_textures::{hd_pack, HdPack};
use ppo_skins::library::choices::SkinChoice;
use ppo_skins::library::{SkinSource, PPLUS};
use ppo_skins::texture_packs::{PackId, SHARED};
use ppo_stages::art::ArtFrom;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub const FORMAT: &str = "brawl-online-profile";
pub const VERSION: u32 = 1;
/// Its name in the zip.
pub const FILE: &str = "profile.json";
const MAX_FILE: u64 = 32 << 20;
/// Of each part.
const MAX_ITEMS: usize = 5000;
const NOT_ONE: &str = "This profile can't be read.";
const NEWER: &str = "This profile is from a newer version of the launcher. Update to import it.";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Shared {
    pub format: String,
    pub v: u32,
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skins: Vec<SharedSkin>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub textures: Vec<SharedPack>,
    #[serde(skip_serializing_if = "SharedStages::is_empty")]
    pub stages: SharedStages,
    #[serde(skip_serializing_if = "SharedMusic::is_empty")]
    pub music: SharedMusic,
}

/// Where a file is from; `None` in a profile without files: only its owner has it, and it isn't written.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Origin {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<SkinSource>,
    /// Its file in the zip (a texture pack's folder there), for one without a link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SharedSkin {
    #[serde(flatten)]
    pub from: Origin,
    #[serde(flatten)]
    pub choice: SkinChoice,
    /// Its file's path in what is behind the link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The pictures the player gave it, by their kind: files in the zip.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pictures: BTreeMap<String, String>,
    /// The folder in the zip of its sharper textures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sharp: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SharedPack {
    /// Its name is the pack's folder.
    #[serde(flatten)]
    pub from: Origin,
    /// The game it shows in.
    pub build: String,
    /// The game's HD textures, which the launcher can install.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hd: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SharedStage {
    #[serde(flatten)]
    pub from: Origin,
    pub sha256: String,
    /// Its file's path in what is behind the link.
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

/// What the stage select shows of a stage or a layout. `files`: the player's own picture (icon, wide), in the zip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SharedArt {
    pub from: ArtFrom,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<[String; 2]>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SharedStages {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub list: Vec<SharedStage>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub on: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub art: BTreeMap<String, SharedArt>,
}

impl SharedStages {
    pub fn is_empty(&self) -> bool {
        self.on.is_empty() && self.art.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SharedSong {
    #[serde(flatten)]
    pub from: Origin,
    pub id: String,
    /// Its page on GameBanana, for one from there.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub page: String,
    #[serde(rename = "loop")]
    pub looped: Option<[f64; 2]>,
    pub volume: u8,
    /// The file in the zip of the song that plays on the last stock.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_stock: Option<String>,
}

impl SharedSong {
    /// The number of its page.
    pub fn sound(&self) -> Option<u64> {
        self.page.strip_prefix("https://gamebanana.com/sounds/")?.parse().ok()
    }

    pub fn like(&self) -> Song {
        let author = self.from.author.clone().unwrap_or_default();
        Song { id: self.id.clone(), name: self.from.name.clone(), author, page: self.page.clone(), looped: self.looped, volume: self.volume, ..Song::default() }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SharedMusic {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub songs: Vec<SharedSong>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub playlists: Vec<Playlist>,
    /// By the game.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub games: BTreeMap<String, GameMusic>,
}

impl SharedMusic {
    pub fn is_empty(&self) -> bool {
        self.games.is_empty()
    }
}

/// Whether another player can fetch it themselves.
pub fn has_link(source: &SkinSource) -> bool {
    match source {
        SkinSource::Gamebanana { mod_id, .. } => *mod_id > 0,
        SkinSource::Url { url } => is_mod_host(url),
        SkinSource::File => false,
    }
}

fn hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A layout's id, which names files: "BATTLEFIELD_L_BF_MELEE".
fn is_layout(s: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b' ' | b'(' | b')' | b'&' | b'\'' | b'+');
    !s.is_empty() && s.len() <= 80 && s.bytes().all(plain) && s.trim() == s
}

impl Origin {
    fn check(&mut self) {
        self.name = clean_name(&self.name).unwrap_or_else(|| "?".into());
        self.author = self.author.as_deref().and_then(clean_name);
        self.source = match self.source.take() {
            // (The page is a link that is opened.)
            Some(SkinSource::Gamebanana { mod_id, file_id, .. }) if mod_id > 0 => Some(SkinSource::Gamebanana { mod_id, file_id, page: format!("https://gamebanana.com/mods/{mod_id}") }),
            Some(SkinSource::Url { url }) if is_mod_host(&url) && url.len() < 2000 => Some(SkinSource::Url { url }),
            _ => None,
        };
    }

    /// It can be had: from a link, or from the zip.
    fn there(&self) -> bool {
        self.source.is_some() || self.data.is_some()
    }
}

fn check_music(m: &mut GameMusic) {
    let game_key = |k: &String| k.len() <= 300;
    m.everywhere.retain(|k, s| game_key(k) && hex(s, 12));
    m.lists.retain(|k, _| k.len() <= 200);
    for c in m.lists.values_mut() {
        c.odds.retain(|k, _| game_key(k));
        c.on.retain(|k, _| game_key(k));
        c.replaced.retain(|k, s| game_key(k) && s.as_ref().is_none_or(|s| hex(s, 12)));
    }
}

impl Shared {
    /// It with only what can be used.
    fn checked(mut self) -> Result<Shared, String> {
        if self.format != FORMAT {
            return Err(NOT_ONE.into());
        }
        if self.v > VERSION {
            return Err(NEWER.into());
        }
        let many = [self.skins.len(), self.textures.len(), self.stages.list.len(), self.stages.art.len(), self.music.songs.len(), self.music.playlists.len()];
        if many.iter().any(|n| *n > MAX_ITEMS) {
            return Err(NOT_ONE.into());
        }
        self.name = clean_name(&self.name).unwrap_or_default();
        for s in &mut self.skins {
            s.from.check();
            s.choice.replaces.retain(|b, no| is_game(b) && *no < 100);
            s.choice.fallback = s.choice.fallback.filter(|f| *f < 0x10000);
            s.choice.file_sha256 = s.choice.file_sha256.take().filter(|f| hex(f, 64));
        }
        let mut seen = BTreeSet::new();
        self.skins.retain(|s| hex(&s.choice.sha256, 64) && s.from.there() && s.choice.on() && seen.insert(s.choice.sha256.clone()));
        for p in &mut self.textures {
            p.from.check();
        }
        self.textures.retain(|p| if p.hd { p.hd_pack().is_some() } else { is_game(&p.build) && p.from.there() });

        let st = &mut self.stages;
        for s in &mut st.list {
            s.from.check();
            s.picture = s.picture.take().filter(|p| p.starts_with("https://images.gamebanana.com/") && p.len() < 500);
        }
        st.list.retain(|s| hex(&s.sha256, 64) && s.from.there());
        let known: BTreeSet<String> = st.list.iter().map(|s| s.sha256.clone()).collect();
        st.on.retain(|b, _| is_game(b));
        st.on.values_mut().for_each(|on| on.retain(|l, sha| is_layout(l) && known.contains(sha)));
        st.on.retain(|_, on| !on.is_empty());
        let has_place = |of: &String| of.split_once('.').map_or(known.contains(of), |(b, l)| is_game(b) && is_layout(l));
        st.art.retain(|of, a| has_place(of) && (a.from != ArtFrom::Own || a.files.is_some()));

        let m = &mut self.music;
        for s in &mut m.songs {
            s.from.check();
            s.page = s.sound().map(|id| format!("https://gamebanana.com/sounds/{id}")).unwrap_or_default();
            s.volume = s.volume.min(127);
            s.looped = s.looped.filter(|[a, b]| a.is_finite() && b.is_finite() && *a >= 0.0 && a < b);
        }
        m.songs.retain(|s| hex(&s.id, 12) && (s.from.there() || s.sound().is_some()));
        for p in &mut m.playlists {
            p.name = clean_name(&p.name).unwrap_or_else(|| "?".into());
            p.songs.truncate(MAX_ITEMS);
            p.songs.retain(|s| s.len() <= 300);
        }
        m.games.retain(|g, _| is_game(g));
        m.games.values_mut().for_each(check_music);
        Ok(self)
    }

    pub fn parse(bytes: &[u8]) -> Result<Shared, String> {
        serde_json::from_slice::<Shared>(bytes).map_err(|_| NOT_ONE.to_owned())?.checked()
    }
}

impl SharedPack {
    /// The HD textures it is. (A file from before Cobalt X had some names no game: Project+'s.)
    pub fn hd_pack(&self) -> Option<&'static HdPack> {
        self.hd.then(|| hd_pack(if self.build.is_empty() { PPLUS } else { &self.build })).flatten()
    }

    pub fn id(&self) -> PackId {
        if let Some(pack) = self.hd_pack() {
            return pack.id();
        }
        PackId { folder: texture_folder(&self.build), name: self.from.name.clone() }
    }

    /// `folder`'s game. (Textures that every Brawl game shows are another player's Project+'s.)
    pub fn build_of(folder: &str) -> String {
        if folder == SHARED { PPLUS.into() } else { folder.strip_prefix("RSBE01-").unwrap_or(PPLUS).to_owned() }
    }
}

/// The profile in the file at `path`, and the zip it is in; none when it is no profile, but something else to import.
pub fn read(path: &Path) -> Result<Option<(Shared, Option<Reader>)>, String> {
    let ends = |e: &str| path.extension().is_some_and(|x| x.eq_ignore_ascii_case(e));
    if ends("json") {
        if ppo_common::fs_stat::metadata(path).map_err(|e| e.to_string())?.len() > MAX_FILE {
            return Err(NOT_ONE.into());
        }
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        return Shared::parse(&bytes).map(|s| Some((s, None)));
    }
    if !ends("zip") {
        return Ok(None);
    }
    // (One that can't be read may still be a mod: the import says what is wrong with it.)
    let Ok(mut zip) = Reader::open(path) else { return Ok(None) };
    if !zip.has(FILE) {
        return Ok(None);
    }
    let shared = Shared::parse(&zip.read(FILE, MAX_FILE)?)?;
    Ok(Some((shared, Some(zip))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(v: serde_json::Value) -> Shared {
        Shared::parse(v.to_string().as_bytes()).unwrap()
    }

    #[test]
    fn only_what_can_be_used_is_taken() {
        let (a, b, song) = ("a".repeat(64), "b".repeat(64), "c".repeat(12));
        let s = parse(json!({
            "format": FORMAT, "v": 1, "name": "  My\u{7} set ",
            "skins": [
                { "sha256": a, "enabled": true, "name": "Red", "source": { "kind": "gamebanana", "modId": 5, "fileId": 6, "page": "javascript:alert(1)" },
                  "replaces": { "pplus": 3, "../x": 1 } },
                // No link and no file; a name that isn't one; off.
                { "sha256": b, "enabled": true, "name": "Mine", "source": { "kind": "file" } },
                { "sha256": "../../x", "enabled": true, "source": { "kind": "gamebanana", "modId": 5, "fileId": 6, "page": "" } },
                { "sha256": b, "source": { "kind": "gamebanana", "modId": 5, "fileId": 6, "page": "" } },
            ],
            "textures": [{ "name": "a", "build": "..", "source": { "kind": "url", "url": "https://mediafire.com/x" } }, { "hd": true }, { "hd": true, "build": "cobalt-x" }, { "hd": true, "build": "rex" }],
            "stages": {
                "list": [{ "sha256": a, "name": "S", "file": "x/STG.pac", "source": { "kind": "url", "url": "https://evil.example/a.zip" }, "data": "stages/0.pac", "picture": "http://10.0.0.1/" }],
                "on": { "pplus": { "BATTLEFIELD_L_BF_MELEE": a, "../../x": a, "SMASHVILLE": b } },
                "art": { "pplus.../..": { "from": "game" }, "pplus.FINAL": { "from": "own" }, (a.as_str()): { "from": "auto" } },
            },
            "music": {
                "songs": [{ "id": song, "name": "A song", "page": "https://gamebanana.com/sounds/7", "volume": 200, "loop": [5.0, 1.0] }, { "id": "x", "page": "https://gamebanana.com/sounds/7" }],
                "games": { "pplus": { "everywhere": { "f:a": song, "f:b": "../x" } }, "a/b": {} },
            },
        }));
        assert_eq!((s.name.as_str(), s.skins.len(), s.textures.len()), ("My set", 1, 2));
        assert_eq!(s.textures.iter().map(|p| p.id().folder).collect::<Vec<_>>(), ["RSBE01-pplus", "RSBE01-cobalt-x"]);
        assert_eq!(s.skins[0].choice.replaces.keys().collect::<Vec<_>>(), ["pplus"]);
        assert_eq!(s.skins[0].from.source, Some(SkinSource::Gamebanana { mod_id: 5, file_id: 6, page: "https://gamebanana.com/mods/5".into() }));
        let stage = &s.stages.list[0];
        assert_eq!((stage.from.source.clone(), stage.picture.clone(), s.stages.on["pplus"].len(), s.stages.art.len()), (None, None, 1, 1));
        assert_eq!((s.music.songs.len(), s.music.songs[0].volume, s.music.songs[0].looped), (1, 127, None));
        assert_eq!((s.music.games.len(), s.music.games["pplus"].everywhere.len()), (1, 1));
        assert_eq!(Shared::parse(json!({ "format": FORMAT, "v": 2 }).to_string().as_bytes()), Err(NEWER.into()));
        assert_eq!(Shared::parse(b"{}"), Err(NOT_ONE.into()));
    }
}
