//! The Music tab's endpoints, and the files a game's start puts on its card ([`Music::card_files`]).

use crate::audio;
use crate::brstm::{Brstm, Pcm};
use crate::card::{self, CardMusic};
use crate::changes::{GameMusic, Op};
use crate::library::{self, Edit, Library, PlaylistOp, Song, Source};
use crate::listing;
use crate::tlst::{FIRST_CARD_ID, MAX_BYTES};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_core::Scope;
use ppo_ipc::{Empty, Events, IpcError, Registry, Success};
use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_skins::bring_in::{BroughtSongs, Songs};
use ppo_skins::card_overlay::{CardFile, VirtualFile};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

pub mod choices;

const LOG: Scope = Scope::new("music");
/// Decoded songs kept for playing again.
const KEPT: usize = 12;
/// How many changes can be taken back.
const UNDOS: usize = 50;
/// The largest file imported.
const MAX_IMPORT: u64 = 256 * 1024 * 1024;
/// The files looked at in a folder that is imported.
const MAX_FOLDER: usize = 20_000;
/// The most songs converted at the same time.
const AT_ONCE: usize = 4;
/// A file larger than this can be an hour of sound, 2 GB while it is converted: one of those at a time.
const LARGE: u64 = 24 * 1024 * 1024;
/// A song came into the library: the page reads it again.
const MUSIC_ADDED: &str = "music_added";

/// The room music leaves on a game's card for the player's skins: all that can be on in a game at once
/// (ppo-skins library.rs, MAX_SKINS_ON) take some 200 MB.
const SKINS_ROOM: u64 = 256 * 1024 * 1024;

/// The bytes of songs of the player's that fit on `card` as Play makes it, larger than it is: some
/// 13 hours on Project+'s.
fn music_room(card: &Path) -> Result<u64, String> {
    let room = ppo_skins::card_overlay::play_room(card)?;
    // (Half of it on a card that can't be made that much larger.)
    Ok(room - SKINS_ROOM.min(room / 2))
}

/// A Brawl build on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Build {
    /// "pplus", or its id in the games catalog.
    pub id: String,
    pub name: String,
    pub card: PathBuf,
    /// Its folder on the card.
    pub folder: String,
}

pub struct MusicSetup {
    pub user_data: PathBuf,
    /// The launcher's asset cache (game-asset://cache/): the stage pictures and what is played are put in it.
    pub assets: PathBuf,
    /// The builds installed, Project+ first.
    pub builds: Arc<dyn Fn() -> Vec<Build> + Send + Sync>,
    /// Reads a file of the Brawl disc in Settings; none without one.
    pub disc: Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>,
}

type Stamp = (PathBuf, u64, Option<SystemTime>);
type Read = Arc<Mutex<Option<(Stamp, Arc<CardMusic>)>>>;

pub struct Music {
    deps: MusicSetup,
    /// Each build's card as it was read, until the card changes. A lock each: the first read of a card can take
    /// half a minute, which the other builds don't wait for.
    cards: Mutex<HashMap<String, Read>>,
    /// The changes and the library are read, changed and saved one at a time.
    turn: Mutex<HashMap<String, Vec<GameMusic>>>,
    /// One import of files after another. What the page asks for meanwhile doesn't wait for this.
    importing: Mutex<()>,
    events: OnceLock<Events>,
}

/// A song's file: in memory, or still on disk.
enum SongFile {
    Read(Vec<u8>),
    At(PathBuf),
}

#[derive(Deserialize)]
struct BuildPayload {
    build: String,
}
#[derive(Deserialize)]
struct ChangePayload {
    build: String,
    change: Op,
}
#[derive(Deserialize)]
struct ImportPayload {
    paths: Vec<String>,
}
#[derive(Deserialize)]
struct SongPayload {
    id: String,
    #[serde(default)]
    edit: Edit,
}
#[derive(Deserialize)]
struct PlaylistPayload {
    change: PlaylistOp,
}
#[derive(Deserialize)]
struct LastStockPayload {
    id: String,
    path: Option<String>,
}
#[derive(Deserialize)]
struct PlayPayload {
    #[serde(default)]
    build: String,
    /// A song's key in a list (changes.rs).
    #[serde(default)]
    key: Option<String>,
    /// One of the player's songs, past its loop's end too.
    #[serde(default)]
    whole: Option<String>,
    /// A preview of the Install list.
    #[serde(default)]
    preview: Option<String>,
}
#[derive(Deserialize)]
struct TakePayload {
    /// The game that has the song.
    build: String,
    key: String,
}
#[derive(Deserialize)]
struct InstallPayload {
    id: u64,
}
/// A song to hear: its sound, its loop in seconds, how loud the game plays it (0-1).
struct Heard {
    pcm: Pcm,
    looped: Option<[f64; 2]>,
    gain: f64,
}

fn heard(brstm: &[u8], gain: f64) -> Result<Heard, String> {
    let b = Brstm::parse(brstm).ok_or("This song can't be played.")?;
    let looped = b.looped.map(|s| [s as f64 / f64::from(b.rate), b.seconds()]);
    Ok(Heard { pcm: b.decode(brstm), looped, gain })
}

/// What a song of a game's card is called: its title, else its file's name.
fn title_of(e: &crate::tlst::Entry) -> String {
    let file = e.file.as_deref().unwrap_or_default();
    e.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| file.rsplit(['/', '\\']).next().unwrap_or(file).to_owned())
}

fn added_json((added, refused): (Vec<Song>, Vec<String>)) -> Value {
    json!({ "added": added, "refused": refused })
}

impl Music {
    pub fn new(deps: MusicSetup) -> Arc<Music> {
        Arc::new(Music { deps, cards: Mutex::default(), turn: Mutex::default(), importing: Mutex::default(), events: OnceLock::new() })
    }

    fn build(&self, id: &str) -> Result<Build, String> {
        (self.deps.builds)().into_iter().find(|b| b.id == id).ok_or_else(|| "This game is not installed.".into())
    }

    fn volume(build: &Build) -> Result<Fat32Volume, String> {
        Fat32Volume::open(&build.card).map_err(|e| format!("Could not read the SD card: {e}"))
    }

    fn card(&self, build: &Build) -> Result<Arc<CardMusic>, String> {
        let meta = ppo_common::fs_stat::metadata(&build.card).map_err(|e| format!("Could not read the SD card: {e}"))?;
        let stamp = (build.card.clone(), meta.len(), meta.modified().ok());
        let of_build = self.cards.lock().unwrap_or_else(|e| e.into_inner()).entry(build.id.clone()).or_default().clone();
        let mut last = of_build.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, known)) = last.as_ref().filter(|(s, _)| *s == stamp) {
            return Ok(known.clone());
        }
        let start = std::time::Instant::now();
        let read = Arc::new(card::read(&Music::volume(build)?, &build.id, &build.folder)?);
        LOG.info(format!("{}: {} stages, {} lists read in {:?}", build.name, read.stages.len(), read.lists.len(), start.elapsed()));
        *last = Some((stamp, read.clone()));
        Ok(read)
    }

    fn library(&self) -> Library {
        Library::open(&self.deps.user_data)
    }

    fn state(&self, build: &Build, undos: usize) -> Result<Value, String> {
        let card = self.card(build)?;
        let songs = self.library();
        let music = GameMusic::open(&self.deps.user_data, &build.id);
        let lists: serde_json::Map<String, Value> = card
            .lists
            .keys()
            .map(|l| {
                let mut rows = music.rows(&card, &songs, l);
                let one = music.one(&card, &rows, l);
                music.mark_left_out(&card, &songs, l, &mut rows);
                (l.clone(), json!({ "rows": rows, "one": one, "changed": music.changed(&card, l), "playlists": music.playlists(&songs, l) }))
            })
            .collect();
        Ok(json!({
            "builds": (self.deps.builds)().iter().map(|b| json!({ "id": b.id, "name": b.name })).collect::<Vec<_>>(),
            "build": build.id,
            "custom": card.custom,
            "customOff": music.custom_off,
            "stages": card.stages,
            "lists": lists,
            "everywhere": music.everywhere,
            "songs": songs.all(),
            "playlists": songs.playlists(),
            "undos": undos,
        }))
    }

    pub fn change(&self, id: &str, op: Option<Op>) -> Result<Value, String> {
        let build = self.build(id)?;
        let card = self.card(&build)?;
        let mut turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let undos = turn.entry(build.id.clone()).or_default();
        let mut music = GameMusic::open(&self.deps.user_data, &build.id);
        match op {
            Some(op) => {
                let was = music.clone();
                let songs = self.library();
                music.apply(&card, &songs, op)?;
                has_room(&build, taken(&was, &card, &songs), taken(&music, &card, &songs))?;
                if music != was {
                    undos.push(was);
                    let over = undos.len().saturating_sub(UNDOS);
                    undos.drain(..over);
                }
            }
            None => music = undos.pop().unwrap_or(music),
        }
        music.save(&self.deps.user_data, &build.id)?;
        let left = undos.len();
        self.state(&build, left)
    }

    /// What the changes of build `id` put on its card, for a game's start; `replays`: a replay's, with the songs that are
    /// off as well, when those fit.
    pub fn card_files(&self, build: &Build, replays: bool) -> Result<(Vec<CardFile>, Vec<VirtualFile>), String> {
        let music = GameMusic::open(&self.deps.user_data, &build.id);
        if music == GameMusic::default() {
            return Ok(Default::default());
        }
        let card = self.card(build)?;
        let songs = self.library();
        let mut out = music.card_files(&card, &songs, replays);
        if replays && bytes_of(&out.1) > music_room(&build.card)? {
            out = music.card_files(&card, &songs, false);
        }
        if !out.0.is_empty() {
            LOG.info(format!("{}: {} lists, {} songs of the player's", build.name, out.0.len() / card.folders.len().max(1), out.1.len()));
        }
        Ok(out)
    }

    /// Changes when what [`Music::card_files`] gives may.
    pub fn stamp(&self) -> String {
        let dir = self.deps.user_data.join("music");
        let mut files: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|f| f.path().extension().is_some_and(|e| e == "json"))
            .filter_map(|f| {
                let bytes = std::fs::read(f.path()).ok()?;
                let hash: String = Sha256::digest(&bytes).iter().take(8).map(|b| format!("{b:02x}")).collect();
                Some(format!("{}:{hash}", f.file_name().to_string_lossy()))
            })
            .collect();
        files.sort();
        // (The same changes gave other lists while these could be longer, before the waiting room had its own, and while
        // the songs had long file names.)
        if !files.is_empty() {
            files.push(format!("most {MAX_BYTES}, room, short"));
        }
        files.join(",")
    }

    fn song_of(&self, build: &Build, key: &str) -> Result<Heard, String> {
        let songs = self.library();
        if let Some(id) = key.strip_prefix("c:") {
            let s = songs.get(id).ok_or("This song is gone.")?;
            return heard(&std::fs::read(songs.path(&s.file)).map_err(|e| e.to_string())?, f64::from(s.volume) / 127.0);
        }
        let card = self.card(build)?;
        let e = card.song(key).ok_or("This game has no such song.")?;
        let on_card = e.id >= FIRST_CARD_ID;
        let file = match &e.file {
            Some(f) if on_card => f.clone(),
            _ => crate::disc_songs::disc_song_file(e.id as u16).ok_or("This game has no such song.")?.to_owned(),
        };
        // The card's file, also for a disc's song (it stands in for the disc's); else the disc's.
        let vol = Music::volume(build)?;
        let bytes = vol.read_file(&format!("{}/strm/{file}.brstm", card.sound)).ok().or_else(|| (self.deps.disc)(&format!("sound/strm/{file}.brstm")));
        heard(&bytes.ok_or("This song's file is missing.")?, if on_card { f64::from(e.volume.min(127)) / 127.0 } else { 0.6 })
    }

    /// Puts a song in the asset cache as a WAV; where, and how it plays.
    fn play(&self, name: &str, song: impl FnOnce() -> Result<Heard, String>) -> Result<Value, String> {
        let dir = self.deps.assets.join("music").join("play");
        ppo_common::fs_stat::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let tag: String = Sha256::digest(name.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
        let (wav, about) = (dir.join(format!("{tag}.wav")), dir.join(format!("{tag}.json")));
        let known = std::fs::read(&about).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(|_| ppo_common::fs_stat::is_file(&wav));
        if let Some(known) = known {
            return Ok(known);
        }
        let h = song()?;
        let bytes = ppo_brawl_assets::wav::encode_wav(f64::from(h.pcm.rate), &h.pcm.channels).map_err(|e| e.to_string())?;
        library::write_whole(&wav, &bytes)?;
        let out = json!({
            "file": format!("music/play/{tag}.wav"),
            "seconds": h.pcm.len() as f64 / f64::from(h.pcm.rate),
            "loop": h.looped,
            "gain": h.gain,
        });
        library::write_whole(&about, out.to_string().as_bytes())?;
        let mut old: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|f| f.path().extension().is_some_and(|e| e == "wav"))
            .filter_map(|f| Some((ppo_common::fs_stat::metadata(f.path()).ok()?.modified().ok()?, f.path())))
            .collect();
        old.sort();
        for (_, f) in old.iter().rev().skip(KEPT) {
            let _ = std::fs::remove_file(f.with_extension("json"));
            let _ = std::fs::remove_file(f);
        }
        Ok(out)
    }

    /// The stage pictures of a build, made once for each version of its card.
    fn art(&self, build: &Build) -> Result<Value, String> {
        let meta = ppo_common::fs_stat::metadata(&build.card).map_err(|e| e.to_string())?;
        let version = format!("2 {} {}", meta.len(), self.card(build)?.sound);
        let dir = self.deps.assets.join("music").join("stages").join(&build.id);
        let known = std::fs::read(dir.join("pictures.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        let names = match known.filter(|k| k["version"] == version.as_str()) {
            Some(k) => k["names"].clone(),
            None => {
                let card = self.card(build)?;
                let root = card.sound.strip_suffix("/sound").unwrap_or_default();
                let names = json!(crate::art::extract(&Music::volume(build)?, root, &dir)?);
                library::write_whole(&dir.join("pictures.json"), json!({ "version": version, "names": names }).to_string().as_bytes())?;
                names
            }
        };
        Ok(json!({ "folder": format!("music/stages/{}", build.id), "names": names }))
    }

    fn add(&self, got: listing::Got) -> Result<(Vec<Song>, Vec<String>), String> {
        let songs = library::songs_in(got.bytes, &got.file)?;
        // (Those of a pack have their own names.)
        let from = Source { name: if songs.len() == 1 { got.from.name } else { String::new() }, ..got.from };
        Ok(self.add_all(songs.into_iter().map(|(name, bytes)| (name, SongFile::Read(bytes))).collect(), &from))
    }

    /// Converts songs, several at the same time, and adds each when it is done: they take seconds each, and nothing
    /// else of the music waits for them. Answers those added, and why others were not.
    fn add_all(&self, songs: Vec<(String, SongFile)>, from: &Source) -> (Vec<Song>, Vec<String>) {
        let start = std::time::Instant::now();
        let count = songs.len();
        let songs: Vec<_> = songs.into_iter().map(|s| Mutex::new(Some(s))).collect();
        let (next, large, done) = (AtomicUsize::new(0), Mutex::new(()), Mutex::new(Vec::new()));
        let work = || {
            loop {
                let no = next.fetch_add(1, Ordering::Relaxed);
                let Some(song) = songs.get(no) else { break };
                let Some((name, file)) = song.lock().unwrap_or_else(|e| e.into_inner()).take() else { continue };
                let got = self.add_one(&name, file, from, &large).map_err(|e| (name, e));
                done.lock().unwrap_or_else(|e| e.into_inner()).push((no, got));
            }
        };
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        std::thread::scope(|s| {
            for _ in 0..(cores / 2).clamp(1, AT_ONCE).min(count) {
                s.spawn(work);
            }
        });
        let (mut added, mut refused) = (Vec::new(), Vec::new());
        let mut done = done.into_inner().unwrap_or_else(|e| e.into_inner());
        done.sort_by_key(|(no, _)| *no);
        for (_, one) in done {
            match one {
                Ok(song) => added.push(song),
                Err((name, why)) => {
                    LOG.warn(format!("A song was not added (.{}): {why}", name.rsplit('.').next().unwrap_or_default()));
                    refused.push(library::refusal(&name, &why));
                }
            }
        }
        if start.elapsed().as_secs() >= 10 {
            LOG.warn(format!("{count} songs were converted in {:.1} s", start.elapsed().as_secs_f64()));
        }
        (added, refused)
    }

    fn add_one(&self, name: &str, file: SongFile, from: &Source, large: &Mutex<()>) -> Result<Song, String> {
        let size = match &file {
            SongFile::Read(bytes) => bytes.len() as u64,
            SongFile::At(path) => ppo_common::fs_stat::metadata(path).map_err(|e| e.to_string())?.len(),
        };
        if size > MAX_IMPORT {
            return Err("The file is too large.".into());
        }
        let _alone = (size > LARGE).then(|| large.lock().unwrap_or_else(|e| e.into_inner()));
        let bytes = match file {
            SongFile::Read(bytes) => bytes,
            SongFile::At(path) => std::fs::read(path).map_err(|e| e.to_string())?,
        };
        if let Some(have) = self.library().get(&library::id_of(&bytes)) {
            return Ok(have.clone());
        }
        let converted = library::convert(bytes, name, from)?;
        let song = {
            let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
            self.library().keep(converted)?
        };
        if let Some(events) = self.events.get() {
            events.emit(MUSIC_ADDED, json!({ "id": song.id }));
        }
        Ok(song)
    }

    /// The songs a game has on its card, for [`Music::take`].
    fn songs(&self, build: &Build) -> Result<Value, String> {
        let card = self.card(build)?;
        // (Two lists can write one file in two ways.)
        let mut known = std::collections::HashSet::new();
        let there = card.songs_there(&Music::volume(build)?)?;
        let songs = there.into_iter().filter(|(k, _)| !k.contains('#') && known.insert(k.to_lowercase().replace('\\', "/")));
        Ok(songs.map(|(key, e)| json!({ "key": key, "title": title_of(e) })).collect())
    }

    /// Copies a song of a game's card among the player's own, for the games that don't have it: as loud as there, and with
    /// its last-stock song. One they have already is answered as it is.
    pub fn take(&self, build: &Build, key: &str) -> Result<Song, String> {
        let card = self.card(build)?;
        let e = card.song(key).filter(|e| e.id >= FIRST_CARD_ID).ok_or("This game has no such song.")?;
        let file = e.file.as_deref().ok_or("This game has no such song.")?;
        let vol = Music::volume(build)?;
        let read = |b: &str| vol.read_file(&format!("{}/strm/{file}{b}.brstm", card.sound)).ok();
        let bytes = read("").ok_or("This song's file is missing.")?;
        let (id, size) = (library::id_of(&bytes), bytes.len());
        if let Some(have) = self.library().get(&id) {
            return Ok(have.clone());
        }
        let from = Source { name: title_of(e), ..Source::default() };
        let song = self.add_one(&format!("{file}.brstm"), SongFile::Read(bytes), &from, &Mutex::default())?;
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let mut songs = self.library();
        // (One made louder on its way in has its volume from that.)
        if song.size as usize == size {
            songs.edit(&id, Edit { volume: Some(e.volume.min(127)), ..Edit::default() })?;
        }
        if let Some(last) = read("_b") {
            if let Err(why) = songs.set_last_stock(&id, Some((last, format!("{file}_b.brstm")))) {
                LOG.warn(format!("{}: a last-stock song was not taken: {why}", build.name));
            }
        }
        songs.get(&id).cloned().ok_or_else(|| "This song is gone.".into())
    }

    /// The songs of files, archives and folders.
    pub fn import(&self, paths: &[String]) -> Result<Value, String> {
        self.import_all(paths).map(added_json)
    }

    fn import_all(&self, paths: &[String]) -> Result<(Vec<Song>, Vec<String>), String> {
        let _one = self.importing.lock().unwrap_or_else(|e| e.into_inner());
        let named = |path: PathBuf| (path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), path);
        let files = paths.iter().map(PathBuf::from).flat_map(files_in).map(named);
        let (songs, archives): (Vec<_>, Vec<_>) = files.partition(|(name, _)| library::is_song(name));
        let (mut added, mut refused) = self.add_all(songs.into_iter().map(|(name, path)| (name, SongFile::At(path))).collect(), &Source::default());
        for (name, path) in archives {
            let one = ppo_common::fs_stat::metadata(&path)
                .map_err(|e| e.to_string())
                .and_then(|m| if m.len() > MAX_IMPORT { Err("The file is too large.".into()) } else { std::fs::read(&path).map_err(|e| e.to_string()) })
                .and_then(|bytes| self.add(listing::Got { bytes, file: name.clone(), from: Source::default() }));
            match one {
                Ok((a, r)) => {
                    added.extend(a);
                    refused.extend(r);
                }
                Err(e) => refused.push(format!("{name}: {e}")),
            }
        }
        Ok((added, refused))
    }

    fn remove(&self, id: &str) -> Result<(), String> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        self.forget(|music| music.forget(id))?;
        self.library().remove(id)
    }

    /// Takes something out of every game's changes.
    fn forget(&self, f: impl Fn(&mut GameMusic)) -> Result<(), String> {
        for b in (self.deps.builds)() {
            let mut music = GameMusic::open(&self.deps.user_data, &b.id);
            let was = music.clone();
            f(&mut music);
            if music != was {
                music.save(&self.deps.user_data, &b.id)?;
            }
        }
        Ok(())
    }

    /// Changes the playlists; answers the one it was. Refused when it then is too much for a stage that has it.
    pub fn change_playlist(&self, op: PlaylistOp) -> Result<Value, String> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let was = self.library();
        let mut songs = self.library();
        let grows = matches!(op, PlaylistOp::Add { .. });
        let gone = matches!(op, PlaylistOp::Remove { .. });
        let list = songs.change_playlist(op)?;
        for b in (self.deps.builds)().into_iter().filter(|_| grows) {
            let music = GameMusic::open(&self.deps.user_data, &b.id);
            if !music.has_playlist(&list.id) {
                continue;
            }
            // (A game whose card can't be read has no music to fit.)
            let Ok(card) = self.card(&b) else { continue };
            if let Some(full) = music.full_with(&card, &songs, &list.id) {
                return Err(full);
            }
            has_room(&b, taken(&music, &card, &was), taken(&music, &card, &songs))?;
        }
        songs.save()?;
        if gone {
            self.forget(|music| music.forget_playlist(&list.id))?;
        }
        Ok(json!(list))
    }
}

/// The bytes of the player's songs that `music` puts on its card.
fn taken(music: &GameMusic, card: &CardMusic, songs: &Library) -> u64 {
    bytes_of(&music.card_files(card, songs, false).1)
}

fn bytes_of(files: &[VirtualFile]) -> u64 {
    files.iter().map(|f| u64::from(f.size)).sum()
}

fn has_room(build: &Build, was: u64, now: u64) -> Result<(), String> {
    if now > was && now > music_room(&build.card)? {
        return Err("There is no room for this song on the game's SD card.".into());
    }
    Ok(())
}

/// The songs of a folder and those below it; a file is itself.
fn files_in(path: PathBuf) -> Vec<PathBuf> {
    if !ppo_common::fs_stat::is_dir(&path) {
        return vec![path];
    }
    let (mut out, mut folders) = (Vec::new(), vec![path]);
    let mut seen = 0;
    while let Some(dir) = folders.pop() {
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            seen += 1;
            match f.file_type() {
                _ if seen > MAX_FOLDER => break,
                Ok(t) if t.is_dir() => folders.push(f.path()),
                Ok(t) if t.is_file() && library::is_song(&f.file_name().to_string_lossy()) => out.push(f.path()),
                _ => {}
            }
        }
    }
    out.sort();
    out
}

/// What the Skins page brings in (ppo-skins bring_in.rs).
pub struct PageSongs(pub Arc<Music>);

fn brought((added, refused): (Vec<Song>, Vec<String>)) -> BroughtSongs {
    BroughtSongs { added: added.iter().map(|s| json!(s)).collect(), refused }
}

impl Songs for PageSongs {
    fn is_song(&self, name: &str) -> bool {
        library::is_song(name)
    }
    fn import(&self, path: &Path) -> Result<BroughtSongs, String> {
        self.0.import_all(&[path.to_string_lossy().into_owned()]).map(brought)
    }
    fn add(&self, name: &str, bytes: Vec<u8>) -> Result<BroughtSongs, String> {
        self.0.add(listing::Got { bytes, file: name.to_owned(), from: Default::default() }).map(brought)
    }
    fn is_link(&self, url: &str) -> bool {
        listing::is_song_link(url)
    }
    fn link(&self, url: &str) -> BoxFuture<'static, Result<BroughtSongs, String>> {
        let (music, url) = (self.0.clone(), url.to_owned());
        async move {
            let got = listing::link(&url).await?;
            tokio::task::spawn_blocking(move || music.add(got).map(brought)).await.map_err(|e| e.to_string())?
        }
        .boxed()
    }
}

/// Runs what reads files off the async threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, IpcError> {
    tokio::task::spawn_blocking(f).await.map_err(|e| IpcError::new(e.to_string()))?.map_err(IpcError::new)
}

/// Registers the endpoints.
pub fn setup(registry: &mut Registry, events: Events, music: &Arc<Music>) {
    let _ = music.events.set(events);
    {
        // (No game of this launcher runs yet. A song that is being added has files before it is in the library.)
        let m = music.clone();
        std::thread::spawn(move || {
            let _turn = m.turn.lock().unwrap_or_else(|e| e.into_inner());
            m.library().tidy();
        });
    }
    let m = music.clone();
    registry.handle("music_state", move |BuildPayload { build }| {
        let m = m.clone();
        blocking(move || {
            let build = m.build(&build)?;
            let undos = m.turn.lock().unwrap_or_else(|e| e.into_inner()).get(&build.id).map_or(0, Vec::len);
            m.state(&build, undos)
        })
    });
    let m = music.clone();
    registry.handle("music_change", move |ChangePayload { build, change }| {
        let m = m.clone();
        blocking(move || m.change(&build, Some(change)))
    });
    let m = music.clone();
    registry.handle("music_undo", move |BuildPayload { build }| {
        let m = m.clone();
        blocking(move || m.change(&build, None))
    });
    let m = music.clone();
    registry.handle("music_art", move |BuildPayload { build }| {
        let m = m.clone();
        blocking(move || m.art(&m.build(&build)?))
    });
    let m = music.clone();
    registry.handle("music_import", move |ImportPayload { paths }| {
        let m = m.clone();
        blocking(move || m.import(&paths))
    });
    let m = music.clone();
    registry.handle("music_songs", move |BuildPayload { build }| {
        let m = m.clone();
        blocking(move || Ok(json!({ "songs": m.songs(&m.build(&build)?)? })))
    });
    let m = music.clone();
    registry.handle("music_take", move |TakePayload { build, key }| {
        let m = m.clone();
        blocking(move || m.take(&m.build(&build)?, &key))
    });
    let m = music.clone();
    registry.handle("music_song", move |SongPayload { id, edit }| {
        let m = m.clone();
        blocking(move || {
            let _turn = m.turn.lock().unwrap_or_else(|e| e.into_inner());
            m.library().edit(&id, edit).map(|()| Success::OK)
        })
    });
    let m = music.clone();
    registry.handle("music_outline", move |SongPayload { id, .. }| {
        let m = m.clone();
        blocking(move || Ok(json!({ "outline": m.library().fine_outline(&id)? })))
    });
    let m = music.clone();
    registry.handle("music_lastStock", move |LastStockPayload { id, path }| {
        let m = m.clone();
        blocking(move || {
            let file = path.map(|p| std::fs::read(&p).map(|b| (b, p)).map_err(|e| e.to_string())).transpose()?;
            let _turn = m.turn.lock().unwrap_or_else(|e| e.into_inner());
            m.library().set_last_stock(&id, file).map(|()| Success::OK)
        })
    });
    let m = music.clone();
    registry.handle("music_remove", move |SongPayload { id, .. }| {
        let m = m.clone();
        blocking(move || m.remove(&id).map(|()| Success::OK))
    });
    let m = music.clone();
    registry.handle("music_playlist", move |PlaylistPayload { change }| {
        let m = m.clone();
        blocking(move || m.change_playlist(change))
    });
    let m = music.clone();
    registry.handle("music_play", move |PlayPayload { build, key, whole, preview }| {
        let m = m.clone();
        async move {
            if let Some(url) = preview {
                if !listing::is_preview(&url) {
                    return Err(IpcError::new("This song can't be played."));
                }
                let got = ppo_mod_pack::sources::get(&url, 64 * 1024 * 1024).await.map_err(IpcError::new)?;
                return blocking(move || {
                    m.play(&url, || {
                        let sound = audio::decode(got.bytes, &url)?.sound;
                        Ok(Heard { pcm: audio::to_pcm(&sound, 1.0), looped: None, gain: 0.6 })
                    })
                })
                .await;
            }
            blocking(move || {
                if let Some(id) = whole {
                    let volume = m.library().get(&id).map_or(90, |s| s.volume);
                    return m.play(&format!("whole {id} {volume}"), || Ok(Heard { pcm: m.library().sound(&id)?, looped: None, gain: f64::from(volume) / 127.0 }));
                }
                let key = key.ok_or("No song")?;
                let build = m.build(&build)?;
                // (A song's file name changes with its loop.)
                let version = key.strip_prefix("c:").and_then(|id| m.library().get(id).map(|s| format!("{} {}", s.file, s.volume))).unwrap_or_default();
                m.play(&format!("{} {key} {version}", build.id), || m.song_of(&build, &key))
            })
            .await
        }
    });
    registry.handle("music_listing", move |_: Empty| async move { Ok(json!({ "items": listing::all().await.map_err(IpcError::new)? })) });
    let m = music.clone();
    registry.handle("music_install", move |InstallPayload { id }| {
        let m = m.clone();
        async move {
            let got = listing::sound(id).await.map_err(IpcError::new)?;
            blocking(move || m.add(got).map(added_json)).await
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::tests::{small_card, temp_dir};

    #[test]
    fn a_change_is_seen_saved_and_undone() {
        let dir = temp_dir("setup");
        let card = small_card(&dir);
        let build = Build { id: "pplus".into(), name: "Project+".into(), card, folder: "Project+".into() };
        let b = build.clone();
        let music = Music::new(MusicSetup {
            user_data: dir.clone(),
            assets: dir.join("assets"),
            builds: Arc::new(move || vec![b.clone()]),
            disc: Arc::new(|_| None),
        });
        let before = music.stamp();
        assert!(music.card_files(&build, false).unwrap().0.is_empty());
        let op = Op::On { lists: vec!["Story".into()], key: "f:Story".into(), on: false };
        let state = music.change("pplus", Some(op)).unwrap();
        assert_eq!(state["lists"]["Story"]["rows"][1]["on"], false);
        assert_eq!((&state["lists"]["Story"]["changed"], &state["undos"], &state["stages"][0]["id"]), (&json!(true), &json!(1), &json!(1)));
        assert_eq!(music.card_files(&build, false).unwrap().0.len(), 2);
        assert_ne!(music.stamp(), before);
        let state = music.change("pplus", None).unwrap();
        assert_eq!((&state["lists"]["Story"]["changed"], &state["undos"]), (&json!(false), &json!(0)));
        assert!(music.change("cobalt", None).is_err());

        // An imported song is heard with its loop, and a removed one leaves the lists.
        let wav = ppo_brawl_assets::wav::encode_wav(32000.0, &crate::brstm::tests::tones(1.0).channels).unwrap();
        std::fs::write(dir.join("a.wav"), wav).unwrap();
        let got = music.import(&[dir.join("a.wav").to_string_lossy().into_owned(), "nothing.wav".into()]).unwrap();
        // (A folder is searched for songs.)
        std::fs::create_dir_all(dir.join("mine/below")).unwrap();
        std::fs::copy(dir.join("a.wav"), dir.join("mine/below/b.wav")).unwrap();
        std::fs::write(dir.join("mine/readme.txt"), "").unwrap();
        let of_folder = PageSongs(music.clone()).import(&dir.join("mine")).unwrap();
        assert_eq!((&of_folder.added[0]["id"], of_folder.added.len(), of_folder.refused.len()), (&got["added"][0]["id"], 1, 0));
        let id = got["added"][0]["id"].as_str().unwrap().to_owned();
        assert_eq!(got["refused"].as_array().unwrap().len(), 1);
        music.change("pplus", Some(Op::Add { lists: vec!["Menu".into()], key: format!("c:{id}") })).unwrap();
        let heard = music.play("x", || music.song_of(&build, &format!("c:{id}"))).unwrap();
        assert!(dir.join("assets").join(heard["file"].as_str().unwrap()).is_file() && heard["loop"][0] == 0.0);
        assert!(music.song_of(&build, "d:26fc").is_err());

        // The page is answered while an import runs, and a damaged song doesn't stop those beside it.
        std::fs::write(dir.join("bad.wav"), b"RIFF").unwrap();
        let wav = ppo_brawl_assets::wav::encode_wav(32000.0, &crate::brstm::tests::tones(1.5).channels).unwrap();
        std::fs::write(dir.join("c.wav"), wav).unwrap();
        let busy = music.importing.lock().unwrap();
        let paths = ["bad.wav", "c.wav", "a.wav"].map(|f| dir.join(f).to_string_lossy().into_owned());
        let importing = std::thread::spawn({
            let music = music.clone();
            move || music.import(&paths).unwrap()
        });
        music.change("pplus", None).unwrap();
        music.change("pplus", Some(Op::Add { lists: vec!["Menu".into()], key: format!("c:{id}") })).unwrap();
        drop(busy);
        let got = importing.join().unwrap();
        assert_eq!((got["added"].as_array().unwrap().len(), got["refused"].as_array().unwrap().len()), (2, 1));
        assert_eq!(music.library().all().len(), 2);

        // A playlist on a stage, and removed again.
        let list = music.change_playlist(PlaylistOp::Create { name: "Best".into(), songs: vec![id.clone()] }).unwrap();
        let of = list["id"].as_str().unwrap().to_owned();
        let state = music.change("pplus", Some(Op::Playlist { lists: vec!["Story".into()], id: of.clone(), on: true })).unwrap();
        assert_eq!((&state["playlists"][0]["songs"][0], &state["lists"]["Story"]["playlists"][0]), (&json!(id), &json!(of)));
        assert_eq!(state["lists"]["Story"]["rows"].as_array().unwrap().last().unwrap()["playlist"], json!(of));
        let before = music.stamp();
        music.change_playlist(PlaylistOp::Take { id: of.clone(), songs: vec![id.clone()] }).unwrap();
        assert_ne!(music.stamp(), before);
        music.change_playlist(PlaylistOp::Remove { id: of.clone() }).unwrap();
        assert!(!GameMusic::open(&dir, "pplus").has_playlist(&of));
        music.remove(&id).unwrap();
        assert_eq!(music.state(&build, 0).unwrap()["lists"]["Menu"]["rows"].as_array().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_song_of_another_game_is_copied() {
        let dir = temp_dir("take");
        let card = small_card(&dir);
        let tones = |seconds: f64| crate::brstm::encode(&crate::brstm::tests::tones(seconds), Some(0)).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        for (file, bytes) in [("DK/Fear Factory", tones(1.0)), ("DK/Fear Factory_b", tones(0.5))] {
            vol.write_file(&format!("/Project+/pf/sound/strm/{file}.brstm"), &bytes).unwrap();
        }
        vol.close().unwrap();
        let build = Build { id: "pplus".into(), name: "Project+".into(), card, folder: "Project+".into() };
        let b = build.clone();
        let deps = MusicSetup { user_data: dir.clone(), assets: dir.join("assets"), builds: Arc::new(move || vec![b.clone()]), disc: Arc::new(|_| None) };
        let music = Music::new(deps);
        assert_eq!(music.songs(&build).unwrap(), json!([{ "key": "f:DK/Fear Factory", "title": "DK/Fear Factory" }, { "key": "f:Story", "title": "Story" }]));
        let song = music.take(&build, "f:DK/Fear Factory").unwrap();
        assert_eq!((song.name.as_str(), song.volume, song.looped.is_some(), song.last_stock.is_some()), ("DK/Fear Factory", 70, true, true));
        // Again, it is the one the player has, as they have it.
        music.library().edit(&song.id, Edit { volume: Some(40), ..Edit::default() }).unwrap();
        assert_eq!(music.take(&build, "f:DK/Fear Factory").unwrap().volume, 40);
        // (Not one, a file that is no song, one of the disc's.)
        for key in ["f:Gone", "f:Story", "d:26fc"] {
            assert!(music.take(&build, key).is_err(), "{key}");
        }
        assert_eq!(music.library().all().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
