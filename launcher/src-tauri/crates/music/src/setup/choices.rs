//! The music of a profile (ppo-profiles, docs/design/skin-profiles.md): what each game's lists play and which songs are
//! off. The songs, their volume and loop, and the playlists are the library's, once, whichever profiles play them.

use super::*;
use crate::changes::custom_key;
use crate::library::Playlist;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MusicChoices {
    /// By the game's id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub games: BTreeMap<String, GameMusic>,
    /// The ids of the player's songs that are off.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub songs_off: BTreeSet<String>,
}

/// A song's sound and what the player set of it, for a shared profile.
pub struct SongFiles {
    pub source: Vec<u8>,
    pub last_stock: Option<Vec<u8>>,
}

/// Whether `game` can be a game's id: it names a file.
pub fn is_game(game: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    !game.is_empty() && game.len() <= 64 && game.bytes().all(plain) && !game.eq_ignore_ascii_case("library")
}

impl Music {
    fn games(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.deps.user_data.join("music")).into_iter().flatten().flatten();
        files.filter_map(|f| f.file_name().to_string_lossy().strip_suffix(".json").filter(|g| is_game(g)).map(str::to_owned)).collect()
    }

    pub fn choices(&self) -> MusicChoices {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let games = self.games().into_iter().map(|g| (g.clone(), GameMusic::open(&self.deps.user_data, &g))).filter(|(_, m)| *m != GameMusic::default());
        MusicChoices { games: games.collect(), songs_off: self.library().all().iter().filter(|s| !s.on).map(|s| s.id.clone()).collect() }
    }

    /// The music as every game ships it.
    pub fn as_shipped(&self) -> MusicChoices {
        let games = (self.deps.builds)().into_iter().map(|b| (b.id, GameMusic { as_shipped: true, ..GameMusic::default() }));
        MusicChoices { games: games.collect(), ..MusicChoices::default() }
    }

    /// Exactly `choices`. What could be taken back before can't be any more: it was another profile's.
    pub fn choose(&self, choices: &MusicChoices) -> Result<(), String> {
        let mut turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        turn.clear();
        let all: BTreeSet<String> = self.games().into_iter().chain(choices.games.keys().filter(|g| is_game(g)).cloned()).collect();
        for game in all {
            choices.games.get(&game).cloned().unwrap_or_default().save(&self.deps.user_data, &game)?;
        }
        self.library().turn_off(&choices.songs_off)
    }

    /// `choices` on top of what plays: a list both changed is as theirs. Answers why some of it was left out.
    pub fn choose_too(&self, choices: &MusicChoices) -> Result<Vec<String>, String> {
        let mut turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        turn.clear();
        let songs = self.library();
        let mut left_out = Vec::new();
        for (game, theirs) in choices.games.iter().filter(|(g, _)| is_game(g)) {
            let was = GameMusic::open(&self.deps.user_data, game);
            let mut now = was.clone();
            now.everywhere.extend(theirs.everywhere.clone());
            now.lists.extend(theirs.lists.clone());
            now.custom_off &= theirs.songs(&songs).is_empty();
            // (A game that isn't here has no room to run out of.)
            if let Ok(build) = self.build(game) {
                let card = self.card(&build)?;
                if let Err(why) = has_room(&build, taken(&was, &card, &songs), taken(&now, &card, &songs)) {
                    left_out.push(why);
                    continue;
                }
            }
            now.save(&self.deps.user_data, game)?;
        }
        let used: BTreeSet<String> = choices.games.values().flat_map(|g| g.songs(&songs)).collect();
        self.library().turn_on(&used)?;
        Ok(left_out)
    }

    /// `choices` with what My Music, the game's own switcher, changed on the cards: another player's card hasn't got that.
    pub fn whole(&self, choices: &MusicChoices) -> MusicChoices {
        let mut out = choices.clone();
        for b in (self.deps.builds)() {
            let music = out.games.entry(b.id.clone()).or_default();
            if !music.as_shipped {
                if let Ok(card) = self.card(&b) {
                    music.take_card(&card);
                }
            }
            if *music == GameMusic::default() {
                out.games.remove(&b.id);
            }
        }
        out
    }

    /// The library to read.
    pub fn read(&self) -> Library {
        self.library()
    }

    /// A song's file as it was added, and its last-stock song.
    pub fn files_of(&self, id: &str) -> Result<SongFiles, String> {
        let lib = self.library();
        let song = lib.get(id).ok_or("This song is gone.")?;
        let read = |p: PathBuf| std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()));
        Ok(SongFiles { source: read(lib.original(id))?, last_stock: song.last_stock.as_ref().and_then(|l| read(lib.path(&l.file)).ok()) })
    }

    /// Adds the song `like` of a shared profile, found in the file `bytes`: the very same one, else the one of its name, or
    /// the only one. A new one is named, looped and as loud as `like`. Answers its id, and whether it is new.
    pub fn add_shared(&self, bytes: Vec<u8>, file: &str, like: &Song, last_stock: Option<Vec<u8>>) -> Result<(String, bool), String> {
        let _one = self.importing.lock().unwrap_or_else(|e| e.into_inner());
        let mut songs = library::songs_in(bytes, file)?;
        let stem = |n: &str| Path::new(n).file_stem().map(|s| s.to_string_lossy().to_lowercase());
        let at = songs.iter().position(|(_, b)| library::id_of(b) == like.id);
        let at = at.or_else(|| songs.iter().position(|(n, _)| stem(n) == Some(like.name.to_lowercase()))).or((songs.len() == 1).then_some(0));
        let (name, bytes) = songs.swap_remove(at.ok_or("No song found.")?);
        let id = library::id_of(&bytes);
        if self.library().get(&id).is_some() {
            return Ok((id, false));
        }
        let from = Source { name: like.name.clone(), author: like.author.clone(), page: like.page.clone() };
        let song = self.add_one(&name, SongFile::Read(bytes), &from, &Mutex::default())?;
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let mut lib = self.library();
        // (The loop is in seconds of the very same sound.)
        let looped = (song.id == like.id && song.looped != like.looped).then_some(like.looped);
        lib.edit(&song.id, Edit { volume: Some(like.volume), looped, ..Edit::default() })?;
        if let Some(last) = last_stock {
            if let Err(why) = lib.set_last_stock(&song.id, Some((last, "last stock.brstm".into()))) {
                LOG.warn(format!("A shared song's last-stock song was not added: {why}"));
            }
        }
        Ok((song.id, true))
    }

    /// Adds the playlists of a shared profile, whose songs are in the library by now. Answers the ids they have here: one
    /// with the same songs and name is the one that is here already.
    pub fn add_playlists(&self, lists: &[Playlist]) -> Result<BTreeMap<String, String>, String> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let mut lib = self.library();
        let mut out = BTreeMap::new();
        for list in lists {
            let same = lib.playlists().iter().find(|p| p.name == list.name && p.songs == list.songs).map(|p| p.id.clone());
            let id = match same {
                Some(id) => id,
                None => lib.change_playlist(PlaylistOp::Create { name: list.name.clone(), songs: list.songs.clone() })?.id,
            };
            out.insert(list.id.clone(), id);
        }
        lib.save()?;
        Ok(out)
    }

    pub fn remove_all(&self, ids: &[String]) -> Result<(), String> {
        ids.iter().try_for_each(|id| self.remove(id))
    }

    /// [`Music::card_files`] with other choices than those now.
    pub fn card_files_of(&self, build: &Build, choices: &MusicChoices) -> Result<(Vec<CardFile>, Vec<VirtualFile>), String> {
        let music = choices.games.get(&build.id).cloned().unwrap_or_default();
        if music == GameMusic::default() {
            return Ok(Default::default());
        }
        let songs = self.library().with_off(&choices.songs_off);
        Ok(music.card_files(&*self.card(build)?, &songs, false))
    }
}

impl GameMusic {
    /// The player's songs that play somewhere, by their ids.
    pub fn songs(&self, lib: &Library) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        if self.custom_off {
            return out;
        }
        out.extend(self.everywhere.values().cloned());
        for c in self.lists.values() {
            let off = |key: &str| c.muted.contains(key) || (c.playlists.is_empty() && c.on.get(key) == Some(&false));
            let added = c.added.iter().filter(|k| !off(k)).filter_map(|k| k.strip_prefix("c:")).map(str::to_owned);
            let replaced = c.replaced.iter().filter(|(k, _)| !off(k)).filter_map(|(_, s)| s.clone());
            let listed = c.playlists.iter().filter_map(|id| lib.playlist(id)).flat_map(|p| &p.songs);
            let listed = listed.filter(|s| !library::is_built_in(s) && !off(&custom_key(s))).cloned();
            out.extend(added.chain(replaced).chain(listed));
        }
        out.retain(|id| lib.get(id).is_some());
        out
    }

    /// The same with the songs and playlists of another library: `songs` and `playlists` say what each is called here. One
    /// that isn't there is forgotten.
    pub fn renamed(&self, songs: &BTreeMap<String, String>, playlists: &BTreeMap<String, String>) -> GameMusic {
        let key = |k: &String| match k.strip_prefix("c:") {
            Some(id) => songs.get(id).map(|id| custom_key(id)),
            None => Some(k.clone()),
        };
        let keys = |s: &BTreeSet<String>| s.iter().filter_map(key).collect();
        let mut out = GameMusic { custom_off: self.custom_off, as_shipped: self.as_shipped, ..GameMusic::default() };
        out.everywhere = self.everywhere.iter().filter_map(|(k, s)| Some((k.clone(), songs.get(s)?.clone()))).collect();
        for (list, c) in &self.lists {
            let now = crate::changes::ListChange {
                odds: c.odds.iter().filter_map(|(k, o)| Some((key(k)?, (*o).clamp(1, crate::changes::MOST_ODDS)))).collect(),
                on: c.on.iter().filter_map(|(k, o)| Some((key(k)?, *o))).collect(),
                one: c.one.as_ref().and_then(key),
                added: c.added.iter().filter_map(key).collect(),
                playlists: c.playlists.iter().filter_map(|p| playlists.get(p).cloned()).collect(),
                beside: keys(&c.beside),
                muted: keys(&c.muted),
                replaced: c.replaced.iter().filter_map(|(k, s)| Some((k.clone(), match s { Some(s) => Some(songs.get(s)?.clone()), None => None }))).collect(),
            };
            out.lists.insert(list.clone(), now);
        }
        out
    }
}
