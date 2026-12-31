//! The player's own songs (docs/design/music.md §3, §4), in `<userData>/music/`: `library.json`, and in
//! `songs/` each song's file as it was added (`<id>.src`) and as the game plays it (`<id>.<n>.brstm`).

use crate::audio::{self, Sound};
use crate::brstm::{self, Brstm, Pcm};
use ppo_core::Scope;
use ppo_mod_pack::archive::{self, Limits};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const LOG: Scope = Scope::new("music/library");

/// The file kinds taken, alone or in an archive.
pub const SONG_ENDINGS: [&str; 7] = [".mp3", ".wav", ".ogg", ".flac", ".m4a", ".aac", ".brstm"];
const OUTLINE: usize = 240;
/// The parts a second of the outline a zoomed song is drawn from, and the most of them.
const FINE: f64 = 200.0;
const MAX_FINE: f64 = 400_000.0;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Song {
    /// The first 12 digits of its file's SHA-256: its name on the card.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    /// Its page, when it was installed from one.
    #[serde(default)]
    pub page: String,
    /// Off: plays nowhere, its places are kept.
    pub on: bool,
    /// Of the whole song.
    pub seconds: f64,
    /// Where its loop starts and ends, in seconds; none: it plays once.
    #[serde(rename = "loop")]
    pub looped: Option<[f64; 2]>,
    /// The volume byte of its list entries (0-127).
    pub volume: u8,
    /// Its BRSTM's name in `songs/`, and that one's bytes.
    pub file: String,
    pub size: u32,
    /// The song that plays instead on the last stock.
    #[serde(default)]
    pub last_stock: Option<LastStock>,
    /// The song's outline for the page, 0-255.
    pub outline: Vec<u8>,
    pub added_at: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LastStock {
    pub name: String,
    pub file: String,
    pub size: u32,
}

/// Songs that are put on stages together: the player's by their id, built-in ones by their key (changes.rs), which a game
/// that has no such song leaves out. A stage keeps the playlist and not its songs, so what is
/// changed in one is changed on every stage that has it, in every game.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub songs: Vec<String>,
}

/// A playlist's song is a game's own. (An id of the player's has no colon.)
pub fn is_built_in(song: &str) -> bool {
    song.starts_with("d:") || song.starts_with("f:")
}

/// What the page changes of the playlists.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum PlaylistOp {
    Create { name: String, songs: Vec<String> },
    Rename { id: String, name: String },
    Add { id: String, songs: Vec<String> },
    Take { id: String, songs: Vec<String> },
    Remove { id: String },
}

/// What the page changes of a song.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Edit {
    pub name: Option<String>,
    pub on: Option<bool>,
    pub volume: Option<u8>,
    /// `loop: null` plays it once; absent: as it is.
    #[serde(rename = "loop", default, with = "some")]
    pub looped: Option<Option<[f64; 2]>>,
}

/// A field that may be null, told from one that is not there.
mod some {
    use serde::{Deserialize, Deserializer};
    pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(d).map(Some)
    }
}

/// Where a song came from.
#[derive(Debug, Clone, Default)]
pub struct Source {
    pub name: String,
    pub author: String,
    pub page: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Manifest {
    songs: Vec<Song>,
    #[serde(default)]
    playlists: Vec<Playlist>,
}

pub struct Library {
    dir: PathBuf,
    songs: Vec<Song>,
    playlists: Vec<Playlist>,
}

pub fn is_song(name: &str) -> bool {
    let low = name.to_lowercase();
    SONG_ENDINGS.iter().any(|e| low.ends_with(e))
}

fn stem(path: &str) -> String {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    file.rsplit_once('.').map_or(file, |(s, _)| s).trim().to_owned()
}

pub(crate) fn write_whole(file: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, file)).map_err(|e| format!("{}: {e}", file.display()))
}

/// A song's file as sound: what the game could play of it, its silence trimmed, at the game's rate.
struct Whole {
    sound: Sound,
    looped: Option<[f64; 2]>,
    title: Option<String>,
    artist: Option<String>,
}

fn whole(bytes: &[u8], name: &str) -> Result<Whole, String> {
    if let Some(b) = Brstm::parse(bytes) {
        let end = b.seconds();
        let looped = b.looped.map(|s| [s as f64 / f64::from(b.rate), end]);
        return Ok(Whole { sound: audio::from_pcm(&b.decode(bytes)), looped, title: None, artist: None });
    }
    if name.to_lowercase().ends_with(".brstm") {
        return Err("This BRSTM is damaged.".into());
    }
    let got = audio::decode(bytes.to_vec(), name)?;
    let rate = f64::from(got.sound.rate);
    let mut sound = audio::resample(&got.sound, audio::RATE);
    // A loop its tags name counts from the file's start, so that one isn't trimmed there.
    let (first, last) = if got.looped.is_some() { (0, sound.channels[0].len()) } else { audio::trimmed(&sound) };
    for c in &mut sound.channels {
        c.truncate(last);
        c.drain(..first);
    }
    let seconds = sound.channels[0].len() as f64 / f64::from(audio::RATE);
    let looped = match got.looped {
        Some((s, e)) if (s as f64) / rate < seconds => [s as f64 / rate, (e as f64 / rate).min(seconds)],
        _ => [0.0, seconds],
    };
    Ok(Whole { sound, looped: Some(looped), title: got.title, artist: got.artist })
}

/// `x` up to its loop's end, as a BRSTM.
fn made(x: &Pcm, looped: Option<[f64; 2]>) -> Result<Vec<u8>, String> {
    let Some([start, end]) = looped else { return brstm::encode(x, None) };
    let at = |s: f64| (s * f64::from(x.rate)).round().clamp(0.0, x.len() as f64) as usize;
    let (start, end) = (at(start), at(end));
    if end < start + x.rate as usize / 10 {
        return Err("The loop is too short.".into());
    }
    let cut = Pcm { rate: x.rate, channels: x.channels.iter().map(|c| c[..end].to_vec()).collect() };
    brstm::encode(&cut, Some(start))
}

/// How much of a song's id its file on the card is named by.
const CARD_NAME: usize = 6;

/// A song's id: of its file's bytes.
pub fn id_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// The songs in a file: itself, or those of an archive.
pub fn songs_in(bytes: Vec<u8>, file_name: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    if is_song(file_name) {
        return Ok(vec![(file_name.to_owned(), bytes)]);
    }
    let got = archive::read(&bytes, file_name, &|n, _| is_song(n), Limits::default())?;
    let files: Vec<_> = got.entries.into_iter().map(|e| (e.path, e.data)).filter(|(n, _)| is_song(n)).collect();
    if files.is_empty() {
        return Err("No song found.".into());
    }
    Ok(files)
}

/// Why a song was not taken, for the page.
pub fn refusal(path: &str, why: &str) -> String {
    format!("{}: {why}", stem(path))
}

/// A song as the game plays it, not in the library yet ([`Library::keep`]).
pub struct Converted {
    song: Song,
    source: Vec<u8>,
    brstm: Vec<u8>,
}

/// Converts a song's file: a second or so for each few minutes of it, so not while something waits.
pub fn convert(source: Vec<u8>, path: &str, from: &Source) -> Result<Converted, String> {
    // (Some damaged files make the decoder panic: one of those doesn't take the songs beside it along.)
    std::panic::catch_unwind(|| convert_file(source, path, from)).unwrap_or_else(|_| Err("This file is damaged.".into()))
}

fn convert_file(source: Vec<u8>, path: &str, from: &Source) -> Result<Converted, String> {
    let got = whole(&source, path)?;
    let (gain, volume) = gain_of(&got.sound);
    // A BRSTM stays as it is, unless it is too quiet for the volume byte.
    let brstm = match Brstm::parse(&source) {
        Some(b) if b.adpcm() && gain < 1.05 => source.clone(),
        _ => made(&audio::to_pcm(&got.sound, gain), got.looped)?,
    };
    let text = |s: &String| !s.trim().is_empty();
    let song = Song {
        name: Some(from.name.clone()).filter(text).or(got.title.filter(text)).unwrap_or_else(|| stem(path)),
        author: Some(from.author.clone()).filter(text).or(got.artist).unwrap_or_default(),
        page: from.page.clone(),
        on: true,
        seconds: got.sound.channels[0].len() as f64 / f64::from(got.sound.rate),
        looped: got.looped,
        volume,
        size: brstm.len() as u32,
        outline: audio::outline(&got.sound, OUTLINE),
        id: id_of(&source),
        ..Song::default()
    };
    LOG.info(format!("Converted {} ({:.0} s, {} bytes, volume {volume}, gain {gain:.2})", song.name, song.seconds, song.size));
    Ok(Converted { song, source, brstm })
}

fn gain_of(sound: &Sound) -> (f32, u8) {
    audio::volume_for(audio::loudness(sound), audio::peak(sound))
}

impl Library {
    pub fn open(user_data: &Path) -> Library {
        let dir = user_data.join("music");
        let read = std::fs::read(dir.join("library.json")).ok().and_then(|b| serde_json::from_slice::<Manifest>(&b).ok());
        let Manifest { songs, playlists } = read.unwrap_or_default();
        Library { songs, playlists, dir }
    }

    pub(crate) fn save(&self) -> Result<(), String> {
        ppo_common::fs_stat::create_dir_all(self.folder()).map_err(|e| e.to_string())?;
        let json = serde_json::to_vec_pretty(&serde_json::json!({ "songs": self.songs, "playlists": self.playlists })).map_err(|e| e.to_string())?;
        write_whole(&self.dir.join("library.json"), &json)
    }

    pub fn folder(&self) -> PathBuf {
        self.dir.join("songs")
    }
    pub fn all(&self) -> &[Song] {
        &self.songs
    }
    pub fn get(&self, id: &str) -> Option<&Song> {
        self.songs.iter().find(|s| s.id == id)
    }
    /// The song's file name on the card: short, since a stage's list has little room, and no other song's.
    pub fn card_name<'a>(&self, id: &'a str) -> &'a str {
        let short = id.get(..CARD_NAME).unwrap_or(id);
        if self.songs.iter().any(|s| s.id != id && s.id.starts_with(short)) { id } else { short }
    }
    pub fn playlists(&self) -> &[Playlist] {
        &self.playlists
    }
    pub fn playlist(&self, id: &str) -> Option<&Playlist> {
        self.playlists.iter().find(|p| p.id == id)
    }

    /// Changes the playlists, not yet saved; answers the one it was.
    pub fn change_playlist(&mut self, op: PlaylistOp) -> Result<Playlist, String> {
        const GONE: &str = "This playlist is gone.";
        let named = |name: &str| -> Option<String> { Some(name.trim().chars().take(120).collect()).filter(|n: &String| !n.is_empty()) };
        let known: Vec<String> = self.songs.iter().map(|s| s.id.clone()).collect();
        let join = |p: &mut Playlist, songs: Vec<String>| {
            for id in songs.into_iter().filter(|id| known.contains(id) || is_built_in(id)) {
                if !p.songs.contains(&id) {
                    p.songs.push(id);
                }
            }
        };
        let of = match &op {
            PlaylistOp::Create { name, .. } => {
                let name = named(name).ok_or("A playlist needs a name.")?;
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
                let id = (now..).map(|n| format!("{n:x}")).find(|id| self.playlist(id).is_none()).unwrap_or_default();
                self.playlists.push(Playlist { id: id.clone(), name, songs: Vec::new() });
                id
            }
            PlaylistOp::Rename { id, .. } | PlaylistOp::Add { id, .. } | PlaylistOp::Take { id, .. } | PlaylistOp::Remove { id } => id.clone(),
        };
        let at = self.playlists.iter().position(|p| p.id == of).ok_or(GONE)?;
        let list = &mut self.playlists[at];
        match op {
            PlaylistOp::Create { songs, .. } | PlaylistOp::Add { songs, .. } => join(list, songs),
            PlaylistOp::Rename { name, .. } => list.name = named(&name).unwrap_or_else(|| list.name.clone()),
            PlaylistOp::Take { songs, .. } => list.songs.retain(|s| !songs.contains(s)),
            PlaylistOp::Remove { .. } => return Ok(self.playlists.remove(at)),
        }
        Ok(list.clone())
    }

    /// Exactly these songs are off.
    pub(crate) fn turn_off(&mut self, off: &BTreeSet<String>) -> Result<(), String> {
        if self.songs.iter().all(|s| s.on != off.contains(&s.id)) {
            return Ok(());
        }
        self.songs.iter_mut().for_each(|s| s.on = !off.contains(&s.id));
        self.save()
    }

    /// These songs are on.
    pub(crate) fn turn_on(&mut self, on: &BTreeSet<String>) -> Result<(), String> {
        let off = self.songs.iter().filter(|s| !s.on && !on.contains(&s.id)).map(|s| s.id.clone()).collect();
        self.turn_off(&off)
    }

    /// The library as a profile has it whose songs `off` are off, for reading.
    pub(crate) fn with_off(mut self, off: &BTreeSet<String>) -> Library {
        self.songs.iter_mut().for_each(|s| s.on = !off.contains(&s.id));
        self
    }

    /// A song that can play: on, with its file there.
    pub fn playable(&self, id: &str) -> Option<&Song> {
        self.get(id).filter(|s| s.on && ppo_common::fs_stat::is_file(self.path(&s.file)))
    }
    pub fn path(&self, file: &str) -> PathBuf {
        self.folder().join(file)
    }

    /// Adds a converted song, and saves. One it already has is answered as it is.
    pub fn keep(&mut self, new: Converted) -> Result<Song, String> {
        let Converted { mut song, source, brstm } = new;
        if let Some(have) = self.get(&song.id) {
            return Ok(have.clone());
        }
        ppo_common::fs_stat::create_dir_all(self.folder()).map_err(|e| e.to_string())?;
        song.file = self.write_brstm(&song.id, &brstm)?;
        song.added_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        write_whole(&self.original(&song.id), &source)?;
        self.songs.push(song.clone());
        self.save()?;
        Ok(song)
    }

    pub(crate) fn original(&self, id: &str) -> PathBuf {
        self.folder().join(format!("{id}.src"))
    }

    /// A name of its own for each version: a game that is running still reads the last one.
    fn write_brstm(&self, id: &str, bytes: &[u8]) -> Result<String, String> {
        let tag: String = Sha256::digest(bytes).iter().take(4).map(|b| format!("{b:02x}")).collect();
        let name = format!("{id}.{tag}.brstm");
        write_whole(&self.path(&name), bytes)?;
        Ok(name)
    }

    /// The whole song as sound, past the end of its loop too.
    pub fn sound(&self, id: &str) -> Result<Pcm, String> {
        let bytes = std::fs::read(self.original(id)).map_err(|e| e.to_string())?;
        // (Its name's ending isn't kept: the bytes say what it is.)
        let got = whole(&bytes, "")?;
        let (gain, _) = gain_of(&got.sound);
        Ok(audio::to_pcm(&got.sound, gain))
    }

    /// The whole song's outline in parts of 5 ms, for the page to zoom in on.
    pub fn fine_outline(&self, id: &str) -> Result<Vec<u8>, String> {
        let song = self.get(id).ok_or("This song is gone.")?;
        let bytes = std::fs::read(self.original(id)).map_err(|e| e.to_string())?;
        Ok(audio::outline(&whole(&bytes, "")?.sound, (song.seconds * FINE).clamp(1.0, MAX_FINE) as usize))
    }

    pub fn edit(&mut self, id: &str, edit: Edit) -> Result<(), String> {
        let mut song = self.get(id).cloned().ok_or("This song is gone.")?;
        if let Some(name) = edit.name.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()) {
            song.name = name.chars().take(120).collect();
        }
        song.on = edit.on.unwrap_or(song.on);
        song.volume = edit.volume.unwrap_or(song.volume).min(127);
        if let Some(looped) = edit.looped.filter(|l| *l != song.looped) {
            let looped = looped.map(|[s, e]| [s.max(0.0), e.min(song.seconds)]);
            let bytes = made(&self.sound(id)?, looped)?;
            song.file = self.write_brstm(id, &bytes)?;
            song.size = bytes.len() as u32;
            song.looped = looped;
        }
        self.put(song)
    }

    fn put(&mut self, song: Song) -> Result<(), String> {
        if let Some(have) = self.songs.iter_mut().find(|s| s.id == song.id) {
            *have = song;
        }
        self.save()
    }

    /// Gives song `id` the file as its last-stock song; none takes it away.
    pub fn set_last_stock(&mut self, id: &str, file: Option<(Vec<u8>, String)>) -> Result<(), String> {
        let mut song = self.get(id).cloned().ok_or("This song is gone.")?;
        song.last_stock = match file {
            None => None,
            Some((bytes, name)) => {
                let got = whole(&bytes, &name)?;
                // As loud as the song it takes over from: they share the entry's volume byte.
                let want = f64::from(song.volume) / f64::from(gain_of(&got.sound).1.max(1));
                let gain = (gain_of(&got.sound).0 * (1.0 / want) as f32).min(0.99 / audio::peak(&got.sound).max(1e-6));
                let bytes = made(&audio::to_pcm(&got.sound, gain), got.looped)?;
                Some(LastStock { name: got.title.unwrap_or_else(|| stem(&name)), file: self.write_brstm(&format!("{id}_b"), &bytes)?, size: bytes.len() as u32 })
            }
        };
        self.put(song)
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        self.songs.retain(|s| s.id != id);
        self.playlists.iter_mut().for_each(|p| p.songs.retain(|s| s != id));
        let _ = std::fs::remove_file(self.original(id));
        self.save()
    }

    /// Deletes the files in `songs/` of no song and no version in use. Only while no game runs.
    pub fn tidy(&self) {
        let mut used: Vec<String> = Vec::new();
        for s in &self.songs {
            used.extend([format!("{}.src", s.id), s.file.clone()]);
            used.extend(s.last_stock.as_ref().map(|l| l.file.clone()));
        }
        for f in std::fs::read_dir(self.folder()).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if (name.ends_with(".brstm") || name.ends_with(".src") || name.ends_with(".tmp")) && !used.contains(&name) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::brstm::tests::tones;
    use crate::card::tests::temp_dir;

    /// Adds the songs of a file; answers them, and why others were not taken.
    fn add(lib: &mut Library, bytes: Vec<u8>, file_name: &str, from: &Source) -> Result<(Vec<Song>, Vec<String>), String> {
        let (mut added, mut refused) = (Vec::new(), Vec::new());
        for (path, bytes) in songs_in(bytes, file_name)? {
            match convert(bytes, &path, from).and_then(|c| lib.keep(c)) {
                Ok(song) => added.push(song),
                Err(e) => refused.push(refusal(&path, &e)),
            }
        }
        Ok((added, refused))
    }

    /// A song in the library, `seconds` long.
    pub fn add_song(lib: &mut Library, name: &str, seconds: f64) -> Song {
        let wav = ppo_brawl_assets::wav::encode_wav(32000.0, &tones(seconds).channels).unwrap();
        add(lib, wav, &format!("a/{name}.wav"), &Source::default()).unwrap().0.remove(0)
    }

    #[test]
    fn a_song_is_added_edited_and_removed() {
        let dir = temp_dir("library");
        let mut lib = Library::open(&dir);
        let song = add_song(&mut lib, "Tones", 2.0);
        assert_eq!((song.name.as_str(), song.on), ("Tones", true));
        assert!((song.seconds - 2.0).abs() < 0.01 && song.outline.len() == OUTLINE);
        assert!(lib.fine_outline(&song.id).unwrap().len().abs_diff(400) <= 1 && lib.fine_outline("none").is_err());
        assert_eq!(song.looped, Some([0.0, song.seconds]));
        // The same file again is the same song.
        assert_eq!(add_song(&mut lib, "Other", 2.0), song);

        // Another loop: another file, the one before is still there for a game that plays it.
        lib.edit(&song.id, Edit { name: Some("  New  ".into()), looped: Some(Some([0.5, 1.5])), ..Default::default() }).unwrap();
        let lib2 = Library::open(&dir);
        let now = lib2.get(&song.id).unwrap().clone();
        assert_eq!((now.name.as_str(), now.looped), ("New", Some([0.5, 1.5])));
        let read = Brstm::parse(&std::fs::read(lib2.path(&now.file)).unwrap()).unwrap();
        assert_eq!(read.samples - read.looped.unwrap(), 32000);
        assert!(now.file != song.file && lib2.path(&song.file).is_file());
        lib2.tidy();
        assert!(!lib2.path(&song.file).is_file() && lib2.path(&now.file).is_file());
        // The whole song is there to widen the loop again.
        assert!(lib2.sound(&song.id).unwrap().len() > 63_000);
        assert!(lib.edit(&song.id, Edit { looped: Some(Some([1.0, 1.01])), ..Default::default() }).is_err());

        let wav = ppo_brawl_assets::wav::encode_wav(32000.0, &tones(1.0).channels).unwrap();
        lib.set_last_stock(&song.id, Some((wav, "Fast.wav".into()))).unwrap();
        assert_eq!(lib.get(&song.id).unwrap().last_stock.as_ref().unwrap().name, "Fast");
        lib.remove(&song.id).unwrap();
        lib.tidy();
        assert_eq!(std::fs::read_dir(lib.folder()).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn playlists_are_made_filled_renamed_and_removed() {
        let dir = temp_dir("playlists");
        let mut lib = Library::open(&dir);
        let (a, b) = (add_song(&mut lib, "A", 0.4).id, add_song(&mut lib, "B", 0.5).id);
        let create = |name: &str, songs: &[&String]| PlaylistOp::Create { name: name.into(), songs: songs.iter().map(|s| s.to_string()).collect() };
        assert!(lib.change_playlist(create("  ", &[])).is_err());
        let one = lib.change_playlist(create(" One ", &[&a, &a, &"gone".to_string()])).unwrap();
        let two = lib.change_playlist(create("Two", &[])).unwrap();
        assert_eq!((one.name.as_str(), &one.songs, one.id != two.id), ("One", &vec![a.clone()], true));
        let id = one.id.clone();
        lib.change_playlist(PlaylistOp::Add { id: id.clone(), songs: vec![b.clone(), a.clone()] }).unwrap();
        lib.change_playlist(PlaylistOp::Rename { id: id.clone(), name: "Best".into() }).unwrap();
        lib.save().unwrap();
        // A song that leaves the library leaves its playlists.
        let mut lib = Library::open(&dir);
        assert_eq!(lib.playlist(&id), Some(&Playlist { id: id.clone(), name: "Best".into(), songs: vec![a.clone(), b.clone()] }));
        lib.remove(&a).unwrap();
        assert_eq!(Library::open(&dir).playlist(&id).unwrap().songs, std::slice::from_ref(&b));
        lib.change_playlist(PlaylistOp::Take { id: id.clone(), songs: vec![b] }).unwrap();
        assert!(lib.playlist(&id).unwrap().songs.is_empty());
        lib.change_playlist(PlaylistOp::Remove { id: id.clone() }).unwrap();
        assert!(lib.playlists().len() == 1 && lib.change_playlist(PlaylistOp::Remove { id }).is_err());
        // A library from before there were playlists.
        assert!(serde_json::from_str::<Manifest>(r#"{"songs":[]}"#).unwrap().playlists.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_brstm_is_kept_as_it_is_and_a_damaged_one_refused() {
        let dir = temp_dir("library-brstm");
        let mut lib = Library::open(&dir);
        let mut loud = tones(1.0);
        loud.channels.iter_mut().flatten().for_each(|v| *v = v.saturating_mul(2));
        let file = brstm::encode(&loud, Some(brstm::BLOCK_SAMPLES)).unwrap();
        let (added, _) = add(&mut lib, file.clone(), "x.brstm", &Source { name: "Named".into(), ..Default::default() }).unwrap();
        assert_eq!(added[0].name, "Named");
        assert!(std::fs::read(lib.path(&added[0].file)).unwrap() == file);
        let (added, refused) = add(&mut lib, file[..5000].to_vec(), "y.brstm", &Source::default()).unwrap();
        assert!(added.is_empty() && refused.len() == 1);
        assert!(add(&mut lib, b"text".to_vec(), "z.txt", &Source::default()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_edit_tells_no_loop_from_an_absent_one() {
        let e: Edit = serde_json::from_str(r#"{"loop":null}"#).unwrap();
        assert_eq!(e.looped, Some(None));
        assert_eq!(serde_json::from_str::<Edit>("{}").unwrap().looped, None);
        assert_eq!(serde_json::from_str::<Edit>(r#"{"loop":[1,2.5]}"#).unwrap().looped, Some(Some([1.0, 2.5])));
    }
}
