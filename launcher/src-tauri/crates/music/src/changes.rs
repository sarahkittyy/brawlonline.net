//! What the player changed of a game's music (docs/design/music.md §2, §4), kept as differences from the
//! lists the build ships, so a new release brings its new songs. In `<userData>/music/<game>.json`.
//!
//! A song's place in a list has a key: "d:26fc" (the disc's song of that id), "f:DK/Fear Factory" (the card's file),
//! "c:<id>" (one of the player's own, library.rs). A replaced song keeps its key, so its odds stay.

use crate::card::{CardMusic, HIDDEN_FROM, KEEP_ALL, ROOM, ROOM_STAGE};
use crate::library::{self, Library};
use crate::tlst::{self, Entry, FIRST_CARD_ID};
use ppo_skins::card_overlay::{CardFile, VirtualFile};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The odds of nearly every song of every build, and of a new one.
pub const ODDS: u8 = 40;
/// The most the page's slider gives, as My Music's.
pub const MOST_ODDS: u8 = 100;
/// The player's songs on the card: `strm/bo/<card_name>.brstm`. No build has a folder of that name.
const FOLDER: &str = "bo";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ListChange {
    pub odds: BTreeMap<String, u8>,
    pub on: BTreeMap<String, bool>,
    /// Only this song plays; the rest is kept for when it is taken back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub one: Option<String>,
    pub added: Vec<String>,
    /// The player's playlists here (library.rs). Their songs play instead of all the others, whose `on` is kept for
    /// when the playlists are taken off.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub playlists: Vec<String>,
    /// The other songs that were switched on, or added, beside the playlists.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub beside: BTreeSet<String>,
    /// The playlists' songs that were switched off here. (`on` is for the list without them.)
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub muted: BTreeSet<String>,
    /// By the key of the song replaced: the player's song, or none where the one replaced everywhere stays here.
    pub replaced: BTreeMap<String, Option<String>>,
}

impl ListChange {
    /// Switches a song of the list's `rows`. `listed`: the songs of the playlists that play here ([`GameMusic::listed`]).
    fn switch(&mut self, listed: Option<&BTreeSet<String>>, rows: &[Row], key: &str, on: bool) {
        let of_playlist = match listed {
            Some(l) => l.contains(key),
            None => rows.iter().any(|r| r.key == key && r.playlist.is_some()),
        };
        let (set, put) = match listed {
            _ if of_playlist => (&mut self.muted, !on),
            Some(_) => (&mut self.beside, on),
            None => {
                self.on.insert(key.to_owned(), on);
                return;
            }
        };
        if put {
            set.insert(key.to_owned());
        } else {
            set.remove(key);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GameMusic {
    /// The switch of all the player's songs at once.
    pub custom_off: bool,
    /// What My Music wrote on the card doesn't count: a new profile's music is the build's.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub as_shipped: bool,
    /// Songs replaced in every list.
    pub everywhere: BTreeMap<String, String>,
    pub lists: BTreeMap<String, ListChange>,
}

/// A song in a list, as the page shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub key: String,
    pub title: String,
    pub odds: u8,
    pub on: bool,
    /// The player's song that plays here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub song: Option<String>,
    /// The title of the song it replaces.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    /// Replaced by the choice for every list.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub everywhere: bool,
    /// Put here by the player.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub added: bool,
    /// Here for this playlist only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist: Option<String>,
    /// One of the player's that is off or gone: it does not play, whatever `on` says.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub silent: bool,
}

impl Row {
    pub fn plays(&self) -> bool {
        self.on && !self.silent
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Op {
    /// The odds of some songs, in each of the lists that has them. They are then on.
    Odds { lists: Vec<String>, odds: BTreeMap<String, u8> },
    On { lists: Vec<String>, key: String, on: bool },
    One { lists: Vec<String>, key: Option<String> },
    Balance { lists: Vec<String> },
    Reset { lists: Vec<String> },
    ResetAll,
    /// One song of a list as the build has it.
    ResetSong { lists: Vec<String>, key: String },
    Add { lists: Vec<String>, key: String },
    Remove { lists: Vec<String>, key: String },
    Replace { lists: Vec<String>, key: String, song: String },
    ReplaceEverywhere { key: String, song: Option<String> },
    CustomOff { off: bool },
    /// Puts a playlist on the lists, or takes it off them.
    Playlist { lists: Vec<String>, id: String, on: bool },
}

pub fn custom_key(id: &str) -> String {
    format!("c:{id}")
}

/// The key of a playlist's song: the player's are in it by their id, the build's by their key.
pub fn key_in_playlist(song: &str) -> String {
    if library::is_built_in(song) { song.to_owned() } else { custom_key(song) }
}

/// The keys of a list's songs. (A song that is in it twice gets a "#2".)
pub fn keys(list: &[Entry]) -> Vec<String> {
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    list.iter()
        .map(|e| {
            let key = match &e.file {
                Some(f) if e.id >= FIRST_CARD_ID => format!("f:{f}"),
                _ => format!("d:{:x}", e.id),
            };
            let n = seen.entry(key.clone()).or_insert(0);
            *n += 1;
            if *n == 1 { key } else { format!("{key}#{n}") }
        })
        .collect()
}

pub fn title_of(e: &Entry) -> String {
    let named = e.title.clone().filter(|t| !t.trim().is_empty());
    let file = || e.file.as_deref().and_then(|f| f.rsplit('/').next()).map(str::to_owned);
    named.or_else(file).unwrap_or_else(|| crate::disc_songs::disc_song_file(e.id as u16).unwrap_or("?").to_owned())
}

/// A shipped song's odds when it is on, and whether it is.
fn shipped_state(card: &CardMusic, e: &Entry) -> (u8, bool) {
    (if e.odds == 0 { ODDS } else { e.odds }, e.odds != 0 && !card.hides(e.id))
}

impl GameMusic {
    pub fn open(user_data: &Path, game: &str) -> GameMusic {
        std::fs::read(file_of(user_data, game)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, user_data: &Path, game: &str) -> Result<(), String> {
        ppo_common::fs_stat::create_dir_all(user_data.join("music")).map_err(|e| e.to_string())?;
        crate::library::write_whole(&file_of(user_data, game), &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?)
    }

    /// The list's changes: the player's here, else what My Music wrote on the card.
    fn change(&self, card: &CardMusic, list: &str) -> ListChange {
        if let Some(c) = self.lists.get(list) {
            return c.clone();
        }
        let mut out = ListChange::default();
        let Some(l) = card.lists.get(list).filter(|_| !self.as_shipped) else { return out };
        for ((key, a), b) in keys(&l.shipped).into_iter().zip(&l.shipped).zip(&l.card) {
            if a.odds != b.odds {
                out.on.insert(key.clone(), b.odds != 0);
                if b.odds != 0 {
                    out.odds.insert(key, b.odds);
                }
            }
        }
        out
    }

    /// The card's file of the list is My Music's, which doesn't count: the build's is written over it.
    fn hides_card(&self, card: &CardMusic, list: &str) -> bool {
        self.as_shipped && card.lists.get(list).is_some_and(|l| l.card != l.shipped)
    }

    /// Takes in what My Music wrote on the card, for lists without changes here.
    pub fn take_card(&mut self, card: &CardMusic) {
        for list in card.lists.keys() {
            let change = self.change(card, list);
            if change != ListChange::default() {
                self.lists.insert(list.clone(), change);
            }
        }
    }

    /// The list differs from what the build ships.
    pub fn changed(&self, card: &CardMusic, list: &str) -> bool {
        self.change(card, list) != ListChange::default() || self.replaced_in(card, list)
    }

    fn replaced_in(&self, card: &CardMusic, list: &str) -> bool {
        !self.everywhere.is_empty() && card.lists.get(list).is_some_and(|l| keys(&l.shipped).iter().any(|k| self.everywhere.contains_key(k)))
    }

    /// The list's songs in the build's order, then those added. With a playlist on it, only that one's are on, and
    /// those switched on beside it.
    pub fn rows(&self, card: &CardMusic, songs: &Library, list: &str) -> Vec<Row> {
        let mut rows = self.all_rows(card, songs, list);
        if let Some(listed) = self.listed(card, songs, list) {
            let change = &self.lists[list];
            rows.iter_mut().for_each(|r| r.on = if listed.contains(&r.key) { !change.muted.contains(&r.key) } else { change.beside.contains(&r.key) });
        }
        rows
    }

    /// The songs of the list's playlists that this build can play; None when nothing would play with them (none on it,
    /// an empty one, or its songs off): the list is then as it is without.
    fn listed(&self, card: &CardMusic, songs: &Library, list: &str) -> Option<BTreeSet<String>> {
        let change = self.lists.get(list).filter(|c| card.custom && !c.playlists.is_empty())?;
        let of = change.playlists.iter().filter_map(|id| songs.playlist(id)).flat_map(|p| &p.songs);
        let can = |s: &&String| if library::is_built_in(s) { card.song(s).is_some() } else { !self.custom_off && songs.playable(s).is_some() };
        let can: BTreeSet<String> = of.filter(can).map(|s| key_in_playlist(s)).collect();
        let plays = can.iter().any(|k| !change.muted.contains(k)) || (!can.is_empty() && self.all_rows(card, songs, list).iter().any(|r| !r.silent && change.beside.contains(&r.key)));
        plays.then_some(can)
    }

    /// The list's songs, without what its playlists switch off.
    fn all_rows(&self, card: &CardMusic, songs: &Library, list: &str) -> Vec<Row> {
        let change = self.change(card, list);
        let state = |key: &str, odds: u8, on: bool| (change.odds.get(key).copied().unwrap_or(odds), change.on.get(key).copied().unwrap_or(on));
        let playable = |id: &str| !self.custom_off && songs.playable(id).is_some();
        let shipped = card.lists.get(list).map(|l| &l.shipped[..]).unwrap_or_default();
        let mut out: Vec<Row> = Vec::new();
        for (key, e) in keys(shipped).into_iter().zip(shipped) {
            let (odds, on) = shipped_state(card, e);
            let (odds, on) = state(&key, odds, on);
            let here = change.replaced.get(&key);
            let by = here.cloned().unwrap_or_else(|| self.everywhere.get(&key).cloned());
            // (Off or gone, it leaves the build's own in its place.)
            let by = by.filter(|id| card.custom && playable(id));
            let title = title_of(e);
            out.push(Row {
                title: by.as_deref().and_then(|id| songs.get(id)).map_or_else(|| title.clone(), |s| s.name.clone()),
                was: by.is_some().then_some(title),
                everywhere: by.is_some() && here.is_none(),
                song: by,
                key,
                odds,
                on,
                added: false,
                playlist: None,
                silent: false,
            });
        }
        let listed = change.playlists.iter().filter_map(|id| songs.playlist(id));
        let listed = listed.flat_map(|p| p.songs.iter().map(move |s| (key_in_playlist(s), Some(p.id.clone()))));
        for (key, playlist) in change.added.iter().map(|k| (k.clone(), None)).chain(listed) {
            if out.iter().any(|r| r.key == key) {
                continue;
            }
            let key = &key;
            let (odds, on) = state(key, ODDS, true);
            let on = if playlist.is_some() { !change.muted.contains(key) } else { on };
            let row = Row { key: key.clone(), title: String::new(), odds, on, song: None, was: None, everywhere: false, added: true, playlist, silent: false };
            match key.strip_prefix("c:") {
                Some(id) => {
                    let Some(song) = songs.get(id) else { continue };
                    out.push(Row { title: song.name.clone(), song: Some(id.to_owned()), silent: !card.custom || !playable(id), ..row });
                }
                None => out.extend(card.song(key).map(|e| Row { title: title_of(e), ..row })),
            }
        }
        out
    }

    /// The playlists of a list that are still there.
    pub fn playlists(&self, songs: &Library, list: &str) -> Vec<String> {
        let here = self.lists.get(list).map(|c| &c.playlists[..]).unwrap_or_default();
        here.iter().filter(|id| songs.playlist(id).is_some()).cloned().collect()
    }

    /// Whether any list has the playlist.
    pub fn has_playlist(&self, id: &str) -> bool {
        self.lists.values().any(|c| c.playlists.iter().any(|p| p == id))
    }

    /// A list with the playlist that is too long for the game with `songs`.
    pub fn full_with(&self, card: &CardMusic, songs: &Library, id: &str) -> Option<String> {
        let mut with = self.lists.iter().filter(|(_, c)| c.playlists.iter().any(|p| p == id)).map(|(l, _)| l);
        with.find(|l| self.size(card, songs, l) > most(card, l)).map(|l| full(l))
    }

    /// The least bytes of the list with every song that is to play.
    fn size(&self, card: &CardMusic, songs: &Library, list: &str) -> usize {
        if in_room_file(list) {
            return self.stage_and_room(card, songs).map_or(0, |(stage, room)| room_size(card, &stage, &room));
        }
        self.entries(card, songs, list).map_or(0, |e| size_of(&e))
    }

    /// Marks the rows of the player's that a list too long for the game leaves out ([`fitting`]).
    pub fn mark_left_out(&self, card: &CardMusic, songs: &Library, list: &str, rows: &mut [Row]) {
        let Some(entries) = self.entries(card, songs, list) else { return };
        let fit = match self.stage_and_room(card, songs).filter(|_| in_room_file(list)) {
            Some((mut stage, mut room)) => {
                fit_room_file(card, &mut stage, &mut room);
                let kept: BTreeSet<String> = if list == ROOM { room } else { stage }.into_iter().map(|(k, _)| k).collect();
                entries.iter().take_while(|(k, e)| e.odds == 0 || kept.contains(k)).count()
            }
            None => fitting(card, list, &entries),
        };
        let left_out: BTreeSet<&String> = entries[fit..].iter().map(|(k, _)| k).collect();
        rows.iter_mut().filter(|r| left_out.contains(&r.key)).for_each(|r| r.silent = true);
    }

    /// The song that plays alone, when it can.
    pub fn one(&self, card: &CardMusic, rows: &[Row], list: &str) -> Option<String> {
        self.change(card, list).one.filter(|k| rows.iter().any(|r| r.key == *k && !r.silent))
    }

    /// The list's songs with their keys as the game is to read it; None: as the card has it.
    fn entries(&self, card: &CardMusic, songs: &Library, list: &str) -> Option<Vec<(String, Entry)>> {
        self.entries_for(card, songs, list, false)
    }

    /// [`GameMusic::entries`]; `replays`: with the songs that are off after them, at odds 0. A replay asks for the song its
    /// game had (bug report #1127), which may be off since.
    fn entries_for(&self, card: &CardMusic, songs: &Library, list: &str, replays: bool) -> Option<Vec<(String, Entry)>> {
        if !self.lists.contains_key(list) && !self.replaced_in(card, list) && !self.hides_card(card, list) {
            return None;
        }
        let shipped = &card.lists.get(list)?.shipped;
        let of_key: BTreeMap<String, &Entry> = keys(shipped).into_iter().zip(shipped).collect();
        let rows = self.rows(card, songs, list);
        let one = self.one(card, &rows, list);
        let keep = KEEP_ALL.contains(&list);
        let mut used: BTreeSet<u32> = shipped.iter().map(|e| e.id).collect();
        let mut free = move || {
            let id = (FIRST_CARD_ID + 1..HIDDEN_FROM).find(|id| !used.contains(id)).unwrap_or(HIDDEN_FROM - 1);
            used.insert(id);
            id
        };
        let (mut out, mut off) = (Vec::new(), Vec::new());
        for r in rows {
            let odds = match &one {
                Some(k) => if *k == r.key { ODDS } else { 0 },
                None => if r.plays() { r.odds.max(1) } else { 0 },
            };
            let left_out = odds == 0 && (!keep || r.added);
            if left_out && !replays {
                continue;
            }
            let own = of_key.get(&r.key).copied();
            let mut e = match r.song.as_deref().and_then(|id| songs.playable(id)) {
                Some(s) => Entry {
                    id: free(),
                    delay: 0,
                    volume: s.volume,
                    odds,
                    file: Some(format!("{FOLDER}/{}", songs.card_name(&s.id))),
                    title: Some(s.name.clone()),
                    // (As the build's own songs with a last-stock one have it.)
                    switch: if s.last_stock.is_some() { 1800 } else { 0 },
                    no_pinch: u8::from(s.last_stock.is_none()),
                    hidden: 0,
                },
                None => match own.or_else(|| card.song(&r.key)) {
                    Some(e) => e.clone(),
                    None => continue,
                },
            };
            if r.song.is_none() && ((card.hides(e.id) && !keep) || (own.is_none() && e.id >= FIRST_CARD_ID)) {
                e.id = free();
                e.hidden = 0;
            }
            e.odds = odds;
            if left_out { &mut off } else { &mut out }.push((r.key, e));
        }
        // Nothing left (every song of it the player's, and off): the build's own list.
        if !out.iter().any(|(_, e)| e.odds != 0) {
            return Some(with_keys(shipped));
        }
        out.append(&mut off);
        Some(out)
    }

    /// The songs of the stage Training Room and those that play in the online waiting room, which the game reads from
    /// one file; None: as the card has them.
    fn stage_and_room(&self, card: &CardMusic, songs: &Library) -> Option<(Keyed, Keyed)> {
        let (stage, room) = (self.entries(card, songs, ROOM_STAGE), self.entries(card, songs, ROOM));
        if stage.is_none() && room.is_none() {
            return None;
        }
        let or_shipped = |e: Option<Keyed>, list: &str| Some(e.unwrap_or(with_keys(&card.lists.get(list)?.shipped)));
        let (stage, mut room) = (or_shipped(stage, ROOM_STAGE)?, or_shipped(room, ROOM)?);
        room.retain(|(_, e)| e.odds != 0);
        Some((stage, room))
    }

    /// The files that put these changes on the build's card; `replays`: with the songs that are off ([`GameMusic::entries_for`]).
    pub fn card_files(&self, card: &CardMusic, songs: &Library, replays: bool) -> (Vec<CardFile>, Vec<VirtualFile>) {
        let (mut files, mut wanted) = (Vec::new(), BTreeSet::new());
        for list in card.lists.keys().filter(|l| *l != ROOM) {
            // (One is refused when it is made too long; an older launcher let them be longer.)
            let (entries, data) = if list == ROOM_STAGE {
                let Some((mut stage, mut room)) = self.stage_and_room(card, songs) else { continue };
                fit_room_file(card, &mut stage, &mut room);
                let (mut entries, odds) = with_room(card, &stage, &room);
                tlst::fit_titles(&mut entries, most(card, list) - tlst::room_bytes(odds.len()));
                let data = tlst::write_with_room(&entries, &odds);
                (entries, data)
            } else {
                let Some(entries) = self.entries_for(card, songs, list, replays) else { continue };
                let fit = &entries[..fitting(card, list, &entries)];
                let mut entries: Vec<Entry> = match fit.iter().any(|(_, e)| e.odds != 0) {
                    true => fit.iter().map(|(_, e)| e.clone()).collect(),
                    false => card.lists[list].shipped.clone(),
                };
                tlst::fit_titles(&mut entries, most(card, list));
                let data = tlst::write(&entries);
                (entries, data)
            };
            wanted.extend(entries.iter().filter_map(|e| Some(e.file.as_deref()?.strip_prefix(FOLDER)?.strip_prefix('/')?.to_owned())));
            files.extend(card.folders.iter().map(|f| CardFile { path: format!("{}/{f}/{list}.tlst", card.sound), data: data.clone() }));
        }
        let mut hosted = Vec::new();
        for s in songs.all().iter().filter(|s| wanted.contains(songs.card_name(&s.id))).filter_map(|s| songs.playable(&s.id)) {
            let path = |b: &str| format!("{}/strm/{FOLDER}/{}{b}.brstm", card.sound, songs.card_name(&s.id));
            hosted.push(VirtualFile { path: path(""), host: songs.path(&s.file), size: s.size });
            if let Some(l) = s.last_stock.as_ref().filter(|l| ppo_common::fs_stat::is_file(songs.path(&l.file))) {
                hosted.push(VirtualFile { path: path("_b"), host: songs.path(&l.file), size: l.size });
            }
        }
        (files, hosted)
    }

    /// Does `op`; the changes stay as they were when it can't be done.
    pub fn apply(&mut self, card: &CardMusic, songs: &Library, op: Op) -> Result<(), String> {
        let mut next = self.clone();
        next.do_op(card, songs, op)?;
        for list in next.lists.keys().filter(|l| self.lists.get(*l) != next.lists.get(*l)) {
            // (One that is too long already can still get shorter, a song at a time.)
            let size = next.size(card, songs, list);
            if size > most(card, list) && size > self.size(card, songs, list) {
                return Err(full(list));
            }
        }
        *self = next;
        Ok(())
    }

    fn with(&mut self, card: &CardMusic, list: &str, f: impl FnOnce(&mut ListChange)) -> Result<(), String> {
        if !card.lists.contains_key(list) {
            return Err("This game has no such list.".into());
        }
        let mut change = self.change(card, list);
        f(&mut change);
        self.lists.insert(list.to_owned(), change);
        Ok(())
    }

    fn do_op(&mut self, card: &CardMusic, songs: &Library, op: Op) -> Result<(), String> {
        let has = |g: &GameMusic, list: &str, key: &str| g.rows(card, songs, list).iter().any(|r| r.key == key);
        match op {
            Op::Odds { lists, odds } => {
                for list in lists {
                    let rows = self.rows(card, songs, &list);
                    let listed = self.listed(card, songs, &list);
                    // (For every layout of a stage: what a playlist switched off on one of them stays off there.)
                    let here = |k: &str| rows.iter().any(|r| r.key == k && (r.on || listed.as_ref().is_none_or(|l| l.contains(k))));
                    self.with(card, &list, |c| {
                        for (key, odds) in odds.iter().filter(|(k, _)| here(k)) {
                            c.odds.insert(key.clone(), (*odds).clamp(1, MOST_ODDS));
                            c.switch(listed.as_ref(), &rows, key, true);
                        }
                    })?;
                }
                Ok(())
            }
            Op::On { lists, key, on } => {
                for list in lists {
                    let rows = self.rows(card, songs, &list);
                    if !rows.iter().any(|r| r.key == key) {
                        continue;
                    }
                    if !on && !rows.iter().any(|r| r.plays() && r.key != key) {
                        return Err("At least one song has to play.".into());
                    }
                    let listed = self.listed(card, songs, &list);
                    self.with(card, &list, |c| c.switch(listed.as_ref(), &rows, &key, on))?;
                }
                Ok(())
            }
            Op::One { lists, key } => {
                for list in lists {
                    // For every layout of a stage: a song one of them has not joins it.
                    if let Some(key) = key.as_ref().filter(|k| !has(self, &list, k)) {
                        self.do_op(card, songs, Op::Add { lists: vec![list.clone()], key: key.clone() })?;
                    }
                    self.with(card, &list, |c| c.one = key.clone())?;
                }
                Ok(())
            }
            Op::Balance { lists } => {
                for list in lists {
                    let on: Vec<String> = self.rows(card, songs, &list).into_iter().filter(|r| r.on).map(|r| r.key).collect();
                    self.with(card, &list, |c| {
                        c.one = None;
                        c.odds.extend(on.into_iter().map(|k| (k, ODDS)));
                    })?;
                }
                Ok(())
            }
            Op::Reset { lists } => {
                for list in lists {
                    let l = card.lists.get(&list).ok_or("This game has no such list.")?;
                    // (My Music's odds on the card go too: the list is then written as shipped.)
                    if l.card == l.shipped {
                        self.lists.remove(&list);
                    } else {
                        self.lists.insert(list.clone(), ListChange::default());
                    }
                    // What is replaced everywhere is not here any more.
                    let here: BTreeMap<_, _> = keys(&l.shipped).into_iter().filter(|k| self.everywhere.contains_key(k)).map(|k| (k, None)).collect();
                    if !here.is_empty() {
                        self.lists.entry(list).or_default().replaced = here;
                    }
                }
                Ok(())
            }
            Op::ResetAll => {
                self.everywhere.clear();
                self.lists.clear();
                self.do_op(card, songs, Op::Reset { lists: card.lists.keys().cloned().collect() })
            }
            Op::ResetSong { lists, key } => {
                let global = self.everywhere.contains_key(&key);
                for list in lists.iter().filter(|l| has(self, l, &key)).cloned().collect::<Vec<_>>() {
                    self.with(card, &list, |c| {
                        c.odds.remove(&key);
                        c.on.remove(&key);
                        c.beside.remove(&key);
                        c.muted.remove(&key);
                        c.replaced.remove(&key);
                        if global {
                            c.replaced.insert(key.clone(), None);
                        }
                    })?;
                }
                Ok(())
            }
            Op::Add { lists, key } => {
                match key.strip_prefix("c:") {
                    Some(_) if !card.custom => return Err("This game can't play added songs.".into()),
                    Some(id) => drop(songs.get(id).ok_or("This song is gone.")?),
                    None => drop(card.song(&key).ok_or("This game has no such song.")?),
                }
                for list in lists {
                    let rows = self.rows(card, songs, &list);
                    let there = rows.iter().find(|r| r.key == key);
                    let listed = self.listed(card, songs, &list);
                    self.with(card, &list, |c| {
                        if there.is_some() {
                            c.switch(listed.as_ref(), &rows, &key, true);
                        }
                        if listed.is_some() {
                            c.beside.insert(key.clone());
                        }
                        // (One that a playlist has here also stays without it.)
                        if there.is_none_or(|r| r.playlist.is_some()) {
                            c.added.push(key.clone());
                        }
                    })?;
                }
                Ok(())
            }
            Op::Remove { lists, key } => {
                for list in lists {
                    let rows = self.rows(card, songs, &list);
                    // (One that a playlist has here stays for it.)
                    let stays = self.listed(card, songs, &list).is_some_and(|l| l.contains(&key));
                    if !stays && rows.iter().any(|r| r.key == key && r.added) && !rows.iter().any(|r| r.plays() && r.key != key) {
                        return Err("At least one song has to play.".into());
                    }
                    self.with(card, &list, |c| {
                        c.added.retain(|k| *k != key);
                        c.odds.remove(&key);
                        c.on.remove(&key);
                        c.beside.remove(&key);
                        c.one = c.one.take().filter(|k| *k != key);
                    })?;
                }
                Ok(())
            }
            Op::Replace { lists, key, song } => {
                self.may_replace(card, songs, &key, &song)?;
                for list in lists.iter().filter(|l| has(self, l, &key)).cloned().collect::<Vec<_>>() {
                    let (rows, listed) = (self.rows(card, songs, &list), self.listed(card, songs, &list));
                    self.with(card, &list, |c| {
                        c.replaced.insert(key.clone(), Some(song.clone()));
                        c.switch(listed.as_ref(), &rows, &key, true);
                    })?;
                }
                Ok(())
            }
            Op::ReplaceEverywhere { key, song } => {
                match song {
                    Some(song) => {
                        self.may_replace(card, songs, &key, &song)?;
                        self.everywhere.insert(key.clone(), song);
                    }
                    None => drop(self.everywhere.remove(&key)),
                }
                // The choice for every list is for those with their own too.
                self.lists.values_mut().for_each(|c| drop(c.replaced.remove(&key)));
                Ok(())
            }
            Op::CustomOff { off } => {
                self.custom_off = off;
                Ok(())
            }
            Op::Playlist { lists, id, on } => {
                if on && !card.custom {
                    return Err("This game can't play added songs.".into());
                }
                let keys: Vec<String> = match songs.playlist(&id) {
                    Some(p) => p.songs.iter().map(|s| key_in_playlist(s)).collect(),
                    None if on => return Err("This playlist is gone.".into()),
                    None => Vec::new(),
                };
                for list in lists {
                    let played = self.rows(card, songs, &list).iter().any(Row::plays);
                    self.with(card, &list, |c| {
                        c.playlists.retain(|p| *p != id);
                        if on {
                            c.playlists.push(id.clone());
                            // (All of it plays, a song that was off here too.)
                            c.muted.retain(|k| !keys.contains(k));
                            c.one = None;
                        } else if c.playlists.is_empty() {
                            c.beside.clear();
                            c.muted.clear();
                        }
                    })?;
                    if on {
                        continue;
                    }
                    let left = self.rows(card, songs, &list);
                    if played && !left.iter().any(Row::plays) {
                        return Err("At least one song has to play.".into());
                    }
                    let gone = |k: &String| keys.contains(k) && !left.iter().any(|r| r.key == *k);
                    self.with(card, &list, |c| {
                        c.odds.retain(|k, _| !gone(k));
                        c.on.retain(|k, _| !gone(k));
                        c.one = c.one.take().filter(|k| !gone(k));
                    })?;
                }
                Ok(())
            }
        }
    }

    fn may_replace(&self, card: &CardMusic, songs: &Library, key: &str, song: &str) -> Result<(), String> {
        if !card.custom {
            return Err("This game can't play added songs.".into());
        }
        if key.starts_with("c:") || card.song(key).is_none() {
            return Err("This game has no such song.".into());
        }
        songs.get(song).map(|_| ()).ok_or_else(|| "This song is gone.".into())
    }

    /// Forgets a song that left the library.
    pub fn forget(&mut self, id: &str) {
        let key = custom_key(id);
        self.everywhere.retain(|_, s| s != id);
        for c in self.lists.values_mut() {
            c.added.retain(|k| *k != key);
            c.odds.remove(&key);
            c.on.remove(&key);
            c.beside.remove(&key);
            c.muted.remove(&key);
            c.replaced.retain(|_, s| s.as_deref() != Some(id));
            c.one = c.one.take().filter(|k| *k != key);
        }
    }

    /// Forgets a playlist that was removed.
    pub fn forget_playlist(&mut self, id: &str) {
        for c in self.lists.values_mut().filter(|c| c.playlists.iter().any(|p| p == id)) {
            c.playlists.retain(|p| p != id);
            if c.playlists.is_empty() {
                c.beside.clear();
                c.muted.clear();
            }
        }
    }
}

/// Songs with their keys.
type Keyed = Vec<(String, Entry)>;

/// The game reads this list from the one file of the waiting room and its stage.
fn in_room_file(list: &str) -> bool {
    list == ROOM || list == ROOM_STAGE
}

/// The stage's songs, then those of the waiting room that it has not (at odds 0, so no match draws them), and each one's
/// odds in the room.
fn with_room(card: &CardMusic, stage: &Keyed, room: &Keyed) -> (Vec<Entry>, Vec<u8>) {
    let mut out: Vec<Entry> = stage.iter().map(|(_, e)| e.clone()).collect();
    let mut odds = vec![0; out.len()];
    for (_, e) in room {
        let same = |o: &Entry| o.file == e.file && (e.file.is_some() || o.id == e.id) && !card.hides(o.id);
        if let Some(at) = out.iter().position(same) {
            odds[at] = e.odds;
            continue;
        }
        let used: BTreeSet<u32> = out.iter().chain(room.iter().map(|(_, r)| r)).map(|o| o.id).collect();
        let taken = e.id >= FIRST_CARD_ID && out.iter().any(|o| o.id == e.id);
        let id = if taken { (FIRST_CARD_ID + 1..HIDDEN_FROM).find(|id| !used.contains(id)).unwrap_or(e.id) } else { e.id };
        out.push(Entry { id, odds: 0, ..e.clone() });
        odds.push(e.odds);
    }
    (out, odds)
}

fn room_size(card: &CardMusic, stage: &Keyed, room: &Keyed) -> usize {
    let (entries, odds) = with_room(card, stage, room);
    least_bytes(entries) + tlst::room_bytes(odds.len())
}

/// Leaves out the last songs of the longer of the two until the game has room for both.
fn fit_room_file(card: &CardMusic, stage: &mut Keyed, room: &mut Keyed) {
    while stage.len().max(room.len()) > 1 && room_size(card, stage, room) > most(card, ROOM_STAGE) {
        if stage.len() > room.len() { stage.pop() } else { room.pop() };
    }
}

fn with_keys(list: &[Entry]) -> Keyed {
    keys(list).into_iter().zip(list.iter().cloned()).collect()
}

fn size_of(entries: &[(String, Entry)]) -> usize {
    least_bytes(entries.iter().map(|(_, e)| e.clone()).collect())
}

/// The bytes of a list with its titles as short as they get. One of more songs than our plugin reads is too long at any size.
fn least_bytes(mut entries: Vec<Entry>) -> usize {
    tlst::cut_titles(&mut entries, 1);
    let too_many = entries.len().saturating_sub(tlst::MAX_SONGS);
    tlst::write(&entries).len() + too_many * 0x1_0000
}

/// The most bytes a list may have: [`tlst::MAX_BYTES`], or what the build itself gives it (Cobalt's longest are longer).
fn most(card: &CardMusic, list: &str) -> usize {
    card.lists.get(list).map_or(0, |l| tlst::write(&l.shipped).len()).max(tlst::MAX_BYTES)
}

/// How many of the list's songs, from its start, the game has room for. The last are the player's latest.
fn fitting(card: &CardMusic, list: &str, entries: &[(String, Entry)]) -> usize {
    let most = most(card, list);
    let mut n = entries.len();
    while size_of(&entries[..n]) > most {
        n -= 1;
    }
    n
}

fn full(list: &str) -> String {
    format!("This list is full: {}.", list.replace('_', " "))
}

fn file_of(user_data: &Path, game: &str) -> std::path::PathBuf {
    user_data.join("music").join(format!("{game}.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::tests::{small_card, temp_dir};
    use crate::library::tests::add_song;
    use ppo_brawl_assets::fat32_writer::Fat32Volume;

    struct Rig {
        dir: std::path::PathBuf,
        card: CardMusic,
        songs: Library,
        music: GameMusic,
    }

    impl Rig {
        fn new(name: &str) -> Rig {
            let dir = temp_dir(name);
            let card = crate::card::read(&Fat32Volume::open(small_card(&dir)).unwrap(), "pplus", "Project+").unwrap();
            Rig { songs: Library::open(&dir), card, music: GameMusic::default(), dir }
        }
        fn op(&mut self, op: Op) {
            self.music.apply(&self.card, &self.songs, op).unwrap();
        }
        fn refused(&mut self, op: Op) -> String {
            let was = self.music.clone();
            let e = self.music.apply(&self.card, &self.songs, op).unwrap_err();
            assert_eq!(self.music, was);
            e
        }
        /// (title, odds) of what the game reads of `list`; none: the card's own.
        fn written(&self, list: &str) -> Option<Vec<(String, u8)>> {
            self.written_for(list, false)
        }

        fn written_for(&self, list: &str, replays: bool) -> Option<Vec<(String, u8)>> {
            let (files, _) = self.music.card_files(&self.card, &self.songs, replays);
            let of = |f: &str| files.iter().find(|x| x.path == format!("/Project+/pf/sound/{f}/{list}.tlst")).map(|x| x.data.clone());
            assert_eq!(of("tracklist"), of("netplaylist"));
            let entries = tlst::parse(&of("tracklist")?).unwrap();
            let ids: BTreeSet<u32> = entries.iter().map(|e| e.id).collect();
            assert!(ids.len() == entries.len() && ids.range(HIDDEN_FROM..).next().is_none());
            Some(entries.iter().map(|e| (title_of(e), e.odds)).collect())
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn s(v: &[(&str, u8)]) -> Option<Vec<(String, u8)>> {
        Some(v.iter().map(|(t, o)| (t.to_string(), *o)).collect())
    }
    fn odds(list: String, key: &str, odds: u8) -> Op {
        Op::Odds { lists: vec![list], odds: [(key.to_owned(), odds)].into() }
    }
    fn l(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn odds_off_balance_and_reset() {
        let mut r = Rig::new("odds");
        let bf = || "Battlefield".to_string();
        assert_eq!(r.written("Battlefield"), None);
        r.op(odds(bf(), "d:26fa", 90));
        r.op(Op::On { lists: vec![bf()], key: "d:26fc".into(), on: false });
        assert_eq!(r.written("Battlefield"), s(&[("Menu 1", 90), ("DK/Fear Factory", 40)]));
        // One track keeps the rest for later.
        r.op(Op::One { lists: vec![bf()], key: Some("f:DK/Fear Factory".into()) });
        assert_eq!(r.written("Battlefield"), s(&[("DK/Fear Factory", 40)]));
        // A replay's card has them too: its game may have had one of them.
        let all = r.written_for("Battlefield", true).unwrap();
        assert!(all.len() == 3 && all[0] == ("DK/Fear Factory".into(), 40) && all[1..].iter().all(|e| e.1 == 0), "{all:?}");
        r.op(Op::One { lists: vec![bf()], key: None });
        r.op(Op::Balance { lists: vec![bf()] });
        assert_eq!(r.written("Battlefield"), s(&[("Menu 1", 40), ("DK/Fear Factory", 40)]));
        r.op(Op::On { lists: vec![bf()], key: "d:26fa".into(), on: false });
        r.refused(Op::On { lists: vec![bf()], key: "f:DK/Fear Factory".into(), on: false });
        r.op(Op::Reset { lists: vec![bf()] });
        assert_eq!((r.written("Battlefield"), r.music.clone()), (None, GameMusic::default()));
        r.refused(Op::Balance { lists: l(&["Nowhere"]) });
    }

    /// What the game and our plugin read of Training Room's file: (title, odds in a match, odds in the waiting room).
    fn room(r: &Rig) -> Vec<(String, u8, u8)> {
        let (files, _) = r.music.card_files(&r.card, &r.songs, false);
        assert!(files.iter().all(|f| !f.path.contains(ROOM)));
        let data = &files.iter().find(|f| f.path.ends_with("/tracklist/Training_Room.tlst")).unwrap().data;
        assert!(data.len() <= tlst::MAX_BYTES && usize::from(u16::from_be_bytes([data[8], data[9]])) == data.len());
        let entries = tlst::parse(data).unwrap();
        let odds = data.strip_suffix(b"ROOM").unwrap();
        let ids: BTreeSet<u32> = entries.iter().map(|e| e.id).collect();
        assert_eq!(ids.len(), entries.len());
        entries.iter().zip(&odds[odds.len() - entries.len()..]).map(|(e, o)| (title_of(e), e.odds, *o)).collect()
    }

    #[test]
    fn the_waiting_room_has_songs_of_its_own_in_its_stages_file() {
        let mut r = Rig::new("room");
        let t = |v: &[(&str, u8, u8)]| v.iter().map(|(t, a, b)| (t.to_string(), *a, *b)).collect::<Vec<_>>();
        let own = "d:26ff";
        let a = add_song(&mut r.songs, "Mine", 0.4).id;
        let b = add_song(&mut r.songs, "Other", 0.5).id;
        assert_eq!(r.music.rows(&r.card, &r.songs, ROOM).iter().map(|x| x.on).collect::<Vec<_>>(), [false, true, false]);
        assert_eq!((r.written(ROOM_STAGE), r.music.changed(&r.card, ROOM)), (None, false));
        // More songs in the room; a match on the stage keeps its own.
        r.op(Op::On { lists: l(&[ROOM]), key: "d:270d".into(), on: true });
        r.op(Op::Add { lists: l(&[ROOM]), key: custom_key(&a) });
        r.op(odds(ROOM.into(), &custom_key(&a), 90));
        assert_eq!(room(&r), t(&[("Launcher", 40, 0), ("Online Training Room", 40, 40), ("Coin Launcher", 40, 40), ("Mine", 0, 90)]));
        assert_eq!(r.music.card_files(&r.card, &r.songs, false).1.len(), 1);
        // The stage's own changes leave the room as it is; a song of both is there once.
        r.op(Op::Add { lists: l(&[ROOM_STAGE]), key: custom_key(&b) });
        r.op(Op::Add { lists: l(&[ROOM_STAGE]), key: custom_key(&a) });
        r.op(Op::On { lists: l(&[ROOM_STAGE]), key: own.into(), on: false });
        assert_eq!(room(&r), t(&[("Launcher", 40, 0), ("Coin Launcher", 40, 40), ("Other", 40, 0), ("Mine", 40, 90), ("Online Training Room", 0, 40)]));
        // Back to Brawl's own song.
        r.op(Op::Reset { lists: l(&[ROOM]) });
        assert_eq!(room(&r).iter().filter(|s| s.2 != 0).cloned().collect::<Vec<_>>(), t(&[("Online Training Room", 0, 40)]));
        // Both are in one file, so what one takes the other has not.
        for i in 0..140 {
            let song = add_song(&mut r.songs, &format!("Song number {i}"), 0.6 + f64::from(i) / 200.0).id;
            if r.music.apply(&r.card, &r.songs, Op::Add { lists: l(&[ROOM]), key: custom_key(&song) }).is_err() {
                assert_eq!(r.refused(Op::Add { lists: l(&[ROOM_STAGE]), key: custom_key(&song) }), "This list is full: Training Room.");
                assert!(i > 40 && room(&r).len() > 40, "{i}");
                return;
            }
        }
        panic!("the list never was full");
    }

    #[test]
    fn a_hidden_song_is_off_and_plays_with_an_id_of_its_own_once_on() {
        let mut r = Rig::new("hidden");
        let rows = r.music.rows(&r.card, &r.songs, "Battlefield_Melee");
        assert_eq!(rows.iter().map(|x| x.on).collect::<Vec<_>>(), [true, false]);
        r.op(Op::Balance { lists: l(&["Battlefield_Melee"]) });
        assert_eq!(r.written("Battlefield_Melee"), s(&[("Menu 2", 40)]));
        // (`written` checks that no entry has the hidden id.)
        r.op(Op::On { lists: vec!["Battlefield_Melee".into()], key: "f:Hidden".into(), on: true });
        assert_eq!(r.written("Battlefield_Melee"), s(&[("Menu 2", 40), ("Hidden", 40)]));
    }

    #[test]
    fn own_songs_are_added_replace_here_and_everywhere() {
        let mut r = Rig::new("own");
        let a = add_song(&mut r.songs, "Mine", 0.4).id;
        let b = add_song(&mut r.songs, "Other", 0.5).id;
        let fear = "f:DK/Fear Factory".to_string();
        // One track on every layout of a stage at once.
        r.op(Op::One { lists: l(&["Battlefield", "Battlefield_Melee"]), key: Some(custom_key(&a)) });
        assert_eq!(r.written("Battlefield"), s(&[("Mine", 40)]));
        assert_eq!(r.written("Battlefield_Melee"), s(&[("Mine", 40)]));
        let (_, hosted) = r.music.card_files(&r.card, &r.songs, false);
        assert_eq!(hosted.iter().map(|h| h.path.clone()).collect::<Vec<_>>(), [format!("/Project+/pf/sound/strm/bo/{}.brstm", &a[..6])]);
        assert_eq!(u64::from(hosted[0].size), std::fs::metadata(&hosted[0].host).unwrap().len());
        r.op(Op::Reset { lists: l(&["Battlefield", "Battlefield_Melee"]) });

        r.op(Op::ReplaceEverywhere { key: fear.clone(), song: Some(a.clone()) });
        assert_eq!(r.written("Battlefield"), s(&[("Battlefield", 40), ("Menu 1", 40), ("Mine", 40)]));
        assert_eq!(r.written("Story"), s(&[("Mine", 40), ("Story", 20)]));
        assert_eq!(r.written("Menu"), None);
        // Another one on this list alone, and the build's own on that one.
        r.op(Op::Replace { lists: l(&["Battlefield"]), key: fear.clone(), song: b.clone() });
        r.op(Op::Reset { lists: l(&["Story"]) });
        assert_eq!(r.written("Battlefield").unwrap()[2].0, "Other");
        assert_eq!(r.written("Story").unwrap()[0].0, "DK/Fear Factory");
        let row = r.music.rows(&r.card, &r.songs, "Battlefield").remove(2);
        assert_eq!((row.was.as_deref(), row.everywhere), (Some("DK/Fear Factory"), false));

        // All of the player's songs off: the build's own play again, and come back after.
        r.op(Op::CustomOff { off: true });
        assert_eq!(r.written("Battlefield").unwrap()[2].0, "DK/Fear Factory");
        r.op(Op::CustomOff { off: false });
        // A song off, or gone.
        r.songs.edit(&b, crate::library::Edit { on: Some(false), ..Default::default() }).unwrap();
        assert_eq!(r.written("Battlefield").unwrap()[2].0, "DK/Fear Factory");
        r.music.forget(&a);
        r.songs.remove(&a).unwrap();
        assert!(r.music.everywhere.is_empty());
    }

    #[test]
    fn a_list_whose_songs_are_all_gone_is_the_builds_own() {
        let mut r = Rig::new("gone");
        let a = add_song(&mut r.songs, "Mine", 0.4).id;
        r.op(Op::Add { lists: l(&["Menu"]), key: custom_key(&a) });
        r.op(Op::On { lists: vec!["Menu".into()], key: "d:26fa".into(), on: false });
        assert_eq!(r.written("Menu"), s(&[("Mine", 40)]));
        r.op(Op::CustomOff { off: true });
        assert_eq!(r.written("Menu"), s(&[("Menu 1", 40)]));
        r.op(Op::CustomOff { off: false });
        r.refused(Op::Remove { lists: l(&["Menu"]), key: custom_key(&a) });
    }

    #[test]
    fn songs_of_other_stages_join_and_a_full_list_refuses_more() {
        let mut r = Rig::new("join");
        r.op(Op::Add { lists: l(&["Menu"]), key: "f:Story".into() });
        assert_eq!(r.written("Menu"), s(&[("Menu 1", 40), ("Story", 40)]));
        r.op(Op::Remove { lists: l(&["Menu"]), key: "f:Story".into() });
        r.refused(Op::Add { lists: l(&["Menu"]), key: "f:Nothing".into() });
        let mut full = false;
        for i in 0..140 {
            let song = add_song(&mut r.songs, &format!("{i} {}", "x".repeat(110)), 0.11 + f64::from(i) * 0.001).id;
            if let Err(e) = r.music.apply(&r.card, &r.songs, Op::Add { lists: l(&["Menu"]), key: custom_key(&song) }) {
                assert_eq!(e, "This list is full: Menu.");
                full = true;
                break;
            }
        }
        assert!(full && r.written("Menu").unwrap().len() > 15);
        // No added songs where the build can't play them.
        r.card.custom = false;
        let id = r.songs.all()[0].id.clone();
        r.refused(Op::Add { lists: l(&["Story"]), key: custom_key(&id) });
        r.refused(Op::ReplaceEverywhere { key: "f:Story".into(), song: Some(id) });
    }

    #[test]
    fn a_playlist_on_a_list_follows_its_songs() {
        use crate::library::PlaylistOp;
        let mut r = Rig::new("playlist");
        let a = add_song(&mut r.songs, "A", 0.4).id;
        let b = add_song(&mut r.songs, "B", 0.5).id;
        let id = r.songs.change_playlist(PlaylistOp::Create { name: "Best".into(), songs: vec![a.clone()] }).unwrap().id;
        let set = |lists: &[&str], on: bool| Op::Playlist { lists: l(lists), id: id.clone(), on };
        r.op(set(&["Menu", "Story"], true));
        assert_eq!(r.written("Menu"), s(&[("A", 40)]));
        assert_eq!((r.music.playlists(&r.songs, "Menu"), r.music.has_playlist(&id)), (vec![id.clone()], true));
        // A song that joins it plays on every list that has it, with odds of its own on each.
        r.songs.change_playlist(PlaylistOp::Add { id: id.clone(), songs: vec![b.clone()] }).unwrap();
        r.op(odds("Menu".into(), &custom_key(&b), 90));
        assert_eq!(r.written("Menu"), s(&[("A", 40), ("B", 90)]));
        assert_eq!(r.written("Story"), s(&[("A", 40), ("B", 40)]));
        // One put on the list by itself too stays without the playlist; what the other had here is forgotten.
        r.op(Op::Add { lists: l(&["Menu"]), key: custom_key(&a) });
        let rows = r.music.rows(&r.card, &r.songs, "Menu");
        assert_eq!(rows.iter().map(|x| x.playlist.is_some()).collect::<Vec<_>>(), [false, false, true]);
        r.op(set(&["Menu"], false));
        assert_eq!(r.written("Menu"), s(&[("Menu 1", 40), ("A", 40)]));
        assert!(r.music.lists["Menu"].odds.is_empty());
        // The last of it leaves the playlist: the build's own list plays then.
        r.op(Op::Reset { lists: l(&["Menu"]) });
        r.op(set(&["Menu"], true));
        r.songs.change_playlist(PlaylistOp::Take { id: id.clone(), songs: vec![a, b] }).unwrap();
        assert_eq!(r.written("Menu"), s(&[("Menu 1", 40)]));
        // A playlist that is gone is on none.
        r.songs.change_playlist(PlaylistOp::Remove { id: id.clone() }).unwrap();
        assert!(r.music.playlists(&r.songs, "Menu").is_empty());
        r.refused(set(&["Menu"], true));
        r.music.forget_playlist(&id);
        assert!(!r.music.has_playlist(&id));
    }

    #[test]
    fn a_playlist_plays_instead_of_the_lists_own_songs_until_it_is_taken_off() {
        use crate::library::PlaylistOp;
        let mut r = Rig::new("playlist-instead");
        let [a, b, c] = [("A", 0.4), ("B", 0.5), ("C", 0.6)].map(|(n, secs)| add_song(&mut r.songs, n, secs).id);
        let [one, two] = [("One", &a), ("Two", &b)].map(|(n, x)| r.songs.change_playlist(PlaylistOp::Create { name: n.into(), songs: vec![x.clone()] }).unwrap().id);
        let bf = || l(&["Battlefield"]);
        let set = |id: &String, on: bool| Op::Playlist { lists: bf(), id: id.clone(), on };
        // The player's own choices for the list, songs added to it too, are kept under the playlist.
        r.op(Op::On { lists: bf(), key: "d:26fc".into(), on: false });
        r.op(Op::Add { lists: bf(), key: custom_key(&c) });
        let before = r.written("Battlefield");
        assert_eq!(before, s(&[("Menu 1", 40), ("DK/Fear Factory", 40), ("C", 40)]));
        r.op(set(&one, true));
        assert_eq!(r.written("Battlefield"), s(&[("A", 40)]));
        r.refused(Op::On { lists: bf(), key: custom_key(&a), on: false });
        // One of the others is switched on beside it; odds set for every layout switch none on.
        r.op(odds("Battlefield".into(), "d:26fa", 70));
        assert_eq!(r.written("Battlefield"), s(&[("A", 40)]));
        r.op(Op::On { lists: bf(), key: "d:26fc".into(), on: true });
        r.op(Op::Add { lists: bf(), key: "f:Story".into() });
        assert_eq!(r.written("Battlefield"), s(&[("Battlefield", 40), ("Story", 40), ("A", 40)]));
        // The playlist's own can then be off.
        r.op(Op::On { lists: bf(), key: custom_key(&a), on: false });
        assert_eq!(r.written("Battlefield"), s(&[("Battlefield", 40), ("Story", 40)]));
        r.op(Op::On { lists: bf(), key: custom_key(&a), on: true });
        r.op(Op::Remove { lists: bf(), key: "f:Story".into() });
        r.op(Op::On { lists: bf(), key: "d:26fc".into(), on: false });
        // Two playlists play together, and take the place of One track.
        r.op(Op::One { lists: bf(), key: Some("d:26fa".into()) });
        r.op(set(&two, true));
        assert_eq!(r.written("Battlefield"), s(&[("A", 40), ("B", 40)]));
        // With the player's songs off, and without the playlists, the list is as it was.
        r.op(Op::CustomOff { off: true });
        assert_eq!(r.written("Battlefield"), s(&[("Menu 1", 40), ("DK/Fear Factory", 40)]));
        r.op(Op::CustomOff { off: false });
        r.op(set(&one, false));
        assert_eq!(r.written("Battlefield"), s(&[("B", 40)]));
        r.op(set(&two, false));
        assert_eq!(r.written("Battlefield"), before);
    }

    #[test]
    fn a_playlist_has_the_builds_songs_too() {
        use crate::library::PlaylistOp;
        let mut r = Rig::new("playlist-built-in");
        let a = add_song(&mut r.songs, "A", 0.4).id;
        let songs = ["d:26fc", "f:Hidden", "f:Story", "f:Of another game", &a].map(str::to_owned).to_vec();
        let id = r.songs.change_playlist(PlaylistOp::Create { name: "Both".into(), songs }).unwrap().id;
        let bf = || l(&["Battlefield"]);
        let set = |on: bool| Op::Playlist { lists: bf(), id: id.clone(), on };
        // One of the list's own that was off plays for the playlist, with one of another list and one the build hides.
        r.op(Op::On { lists: bf(), key: "d:26fc".into(), on: false });
        let before = r.written("Battlefield");
        r.op(set(true));
        let all = [("Battlefield", 40), ("Hidden", 40), ("Story", 40), ("A", 40)];
        assert_eq!(r.written("Battlefield"), s(&all));
        // They have switches as the player's songs do.
        r.op(Op::On { lists: bf(), key: "d:26fc".into(), on: false });
        r.op(Op::On { lists: bf(), key: "f:Hidden".into(), on: false });
        assert_eq!(r.written("Battlefield"), s(&all[2..]));
        r.op(Op::On { lists: bf(), key: "d:26fc".into(), on: true });
        // Without the player's songs the build's play on; the last can't be switched off.
        r.op(Op::CustomOff { off: true });
        assert_eq!(r.written("Battlefield"), s(&[("Battlefield", 40), ("Story", 40)]));
        r.op(Op::On { lists: bf(), key: "f:Story".into(), on: false });
        r.refused(Op::On { lists: bf(), key: "d:26fc".into(), on: false });
        r.op(Op::CustomOff { off: false });
        // Taken off, the list is as it was, that song off again too.
        r.op(set(false));
        assert_eq!(r.written("Battlefield"), before);
        assert!(r.music.lists["Battlefield"].muted.is_empty());
        // One with none of this build's songs changes nothing.
        r.songs.change_playlist(PlaylistOp::Take { id: id.clone(), songs: l(&["d:26fc", "f:Hidden", "f:Story", &a]) }).unwrap();
        r.op(set(true));
        assert_eq!(r.written("Battlefield"), before);
    }

    #[test]
    fn a_list_an_older_launcher_let_grow_too_long_is_cut_to_what_fits() {
        let mut r = Rig::new("cut");
        let songs: Vec<String> = (0..140).map(|i| add_song(&mut r.songs, &format!("{i} {}", "x".repeat(30)), 0.11 + f64::from(i) * 0.001).id).collect();
        let added = songs.iter().map(|id| custom_key(id)).collect();
        r.music.lists.insert("Menu".into(), ListChange { added, ..Default::default() });
        let (files, hosted) = r.music.card_files(&r.card, &r.songs, false);
        let menu = files.iter().find(|f| f.path.ends_with("tracklist/Menu.tlst")).unwrap();
        assert!(menu.data.len() <= tlst::MAX_BYTES && menu.data.len() > tlst::MAX_BYTES - 100);
        // The page shows the last ones as not playing, and only the songs that play are on the card.
        let mut rows = r.music.rows(&r.card, &r.songs, "Menu");
        assert!(rows.iter().all(Row::plays));
        r.music.mark_left_out(&r.card, &r.songs, "Menu", &mut rows);
        let playing = tlst::parse(&menu.data).unwrap().len();
        assert!(playing < rows.len() && rows.iter().enumerate().all(|(i, row)| row.plays() == (i < playing)));
        assert_eq!(hosted.len(), playing - 1);
        // It takes no more, but can be made shorter.
        assert_eq!(r.refused(Op::Add { lists: l(&["Menu"]), key: "f:Story".into() }), "This list is full: Menu.");
        r.op(Op::On { lists: l(&["Menu"]), key: custom_key(&songs[0]), on: false });
        r.op(Op::Remove { lists: l(&["Menu"]), key: custom_key(&songs[1]) });
        // The one track of it plays, wherever it is on the list.
        r.op(Op::One { lists: l(&["Menu"]), key: Some(custom_key(&songs[139])) });
        assert_eq!(r.written("Menu").unwrap().len(), 1);
    }

    #[test]
    fn a_list_the_build_itself_makes_longer_can_still_be_changed() {
        let mut r = Rig::new("long-shipped");
        let long: Vec<Entry> = (0..90).map(|i| crate::card::tests::card_song(FIRST_CARD_ID + i, &format!("Long/{i} {}", "x".repeat(20)), 40)).collect();
        assert!(tlst::write(&long).len() > tlst::MAX_BYTES);
        r.card.lists.insert("Menu".into(), crate::card::List { shipped: long.clone(), card: long });
        r.op(odds("Menu".into(), &format!("f:Long/3 {}", "x".repeat(20)), 90));
        let written = r.written("Menu").unwrap();
        assert!(written.len() == 90 && written[3].1 == 90);
        let song = add_song(&mut r.songs, "Mine", 0.4).id;
        assert_eq!(r.refused(Op::Add { lists: l(&["Menu"]), key: custom_key(&song) }), "This list is full: Menu.");
    }

    #[test]
    fn a_playlist_that_makes_a_list_too_long_is_told() {
        use crate::library::PlaylistOp;
        let mut r = Rig::new("playlist-full");
        let songs: Vec<String> = (0..130).map(|i| add_song(&mut r.songs, &format!("{i} {}", "x".repeat(110)), 0.11 + f64::from(i) * 0.001).id).collect();
        let id = r.songs.change_playlist(PlaylistOp::Create { name: "Long".into(), songs: songs[..2].to_vec() }).unwrap().id;
        r.op(Op::Playlist { lists: l(&["Menu"]), id: id.clone(), on: true });
        assert_eq!(r.music.full_with(&r.card, &r.songs, &id), None);
        r.songs.change_playlist(PlaylistOp::Add { id: id.clone(), songs }).unwrap();
        assert_eq!(r.music.full_with(&r.card, &r.songs, &id).as_deref(), Some("This list is full: Menu."));
        assert_eq!(r.refused(Op::Playlist { lists: l(&["Story"]), id, on: true }), "This list is full: Story.");
    }

    #[test]
    fn a_playlist_of_seventy_songs_plays_whole_on_a_stage() {
        use crate::library::PlaylistOp;
        let mut r = Rig::new("seventy");
        let name = |i: usize| format!("{i:02} A song with quite a long name of its own");
        let songs: Vec<String> = (0..70).map(|i| add_song(&mut r.songs, &name(i), 0.11 + i as f64 * 0.001).id).collect();
        let id = r.songs.change_playlist(PlaylistOp::Create { name: "Mine".into(), songs }).unwrap().id;
        r.op(Op::Playlist { lists: l(&["Battlefield", ROOM_STAGE, ROOM]), id, on: true });
        // Their titles are cut to what the game has room for.
        let written = r.written("Battlefield").unwrap();
        assert_eq!(written.len(), 70);
        assert!(written.iter().enumerate().all(|(i, (title, odds))| *odds == ODDS && title.len() >= 18 && name(i).starts_with(title)), "{written:?}");
        assert_eq!(room(&r).iter().filter(|s| s.1 == ODDS && s.2 == ODDS).count(), 70);
        let (files, hosted) = r.music.card_files(&r.card, &r.songs, false);
        assert!(hosted.len() == 70 && files.iter().all(|f| f.data.len() <= tlst::MAX_BYTES));
        // The game finds each song's file.
        let list = files.iter().find(|f| f.path.ends_with("tracklist/Battlefield.tlst")).unwrap();
        for e in tlst::parse(&list.data).unwrap() {
            let path = format!("/Project+/pf/sound/strm/{}.brstm", e.file.unwrap());
            assert_eq!(hosted.iter().filter(|h| h.path == path).count(), 1, "{path}");
        }
    }

    #[test]
    fn my_musics_odds_on_the_card_are_the_start() {
        let mut r = Rig::new("mymusic");
        let list = r.card.lists.get_mut("Battlefield").unwrap();
        list.card[0].odds = 0;
        list.card[1].odds = 80;
        let rows = r.music.rows(&r.card, &r.songs, "Battlefield");
        assert_eq!(rows.iter().map(|x| (x.odds, x.on)).collect::<Vec<_>>(), [(40, false), (80, true), (40, true)]);
        assert!(r.music.changed(&r.card, "Battlefield") && r.written("Battlefield").is_none());
        r.op(Op::Reset { lists: l(&["Battlefield"]) });
        assert!(!r.music.changed(&r.card, "Battlefield"));
        assert_eq!(r.written("Battlefield"), s(&[("Battlefield", 40), ("Menu 1", 40), ("DK/Fear Factory", 40)]));
    }

    #[test]
    fn changes_are_kept() {
        let mut r = Rig::new("kept");
        r.op(odds("Story".into(), "f:Story", 200));
        r.music.save(&r.dir, "pplus").unwrap();
        assert_eq!(GameMusic::open(&r.dir, "pplus"), r.music);
        assert_eq!(r.music.lists["Story"].odds["f:Story"], MOST_ODDS);
        assert_eq!(GameMusic::open(&r.dir, "cobalt-x"), GameMusic::default());
    }
}
