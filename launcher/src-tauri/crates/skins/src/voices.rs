//! Skins that bring a voice (docs/design/skins-library.md §4.5): a sound bank of their fighter's
//! (`145.sawnd`, Roy's), which Play's overlay puts in the place of Project+'s own while the skin is on.
//!
//! The game loads one bank per fighter, whatever the costume, so everyone who plays that fighter on this
//! machine sounds like it. No other machine is told.
//!
//! Project+'s card has banks for the fighters it changed. For the others the game looks for the same file, doesn't
//! find it and loads the group from the disc's sound archive (P+'s ReplacementSoundbankEngine.asm), so a bank put
//! there plays for them too. Theirs to compare with is made from the archive ([`archive_bank`]).
//!
//! A bank must have the shape of the game's own ([`check`]). Loading one writes its lengths into the sound
//! archive's tables for the rest of the boot (docs/game-code.md, "P+'s stage soundbanks put back"), and the
//! game plays sounds by their number in it. Mods' banks are often of another length, so one is made the card's
//! where it can be ([`fit`]).

use crate::card_overlay::CardFile;
use crate::extra_slots::PPLUS_ROOT;
use crate::fighters::by_kind;
use crate::library::{sha256_hex, Library, LibrarySkin};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::catalog::BRSAR_FILE;
use ppo_brawl_assets::formats::brsar::{parse_brsar, BrsarGroup, BrsarGroupItem};
use ppo_brawl_assets::formats::dsp_adpcm::samples_to_nibbles;
use ppo_brawl_assets::formats::rwsd::{is_rwsd, parse_rwsd, wave_encoding, Rwsd, RwsdWave};
use ppo_brawl_assets::formats::sawnd::{build_sawnd, parse_sawnd, sawnd_path, Sawnd, SAWND_GROUP_ID_BIAS};
use ppo_core::Scope;
use std::collections::BTreeMap;

const LOG: Scope = Scope::new("skins/voices");

/// The sound bank of the fighter `kind` (gmCharacterKind): its group in the sound archive, or P+'s bank for
/// the fighters it adds. Zelda and Sheik share one, and so do Samus and Zero Suit Samus.
pub fn sound_bank(kind: u32) -> Option<u32> {
    Some(match kind {
        0x00 => 0x001, // Mario
        0x01 => 0x006, // Donkey Kong
        0x02 => 0x002, // Link
        0x03 | 0x04 => 0x007, // Samus, Zero Suit Samus
        0x05 => 0x008, // Yoshi
        0x06 => 0x009, // Kirby
        0x07 => 0x00A, // Fox
        0x08 => 0x00B, // Pikachu
        0x09 => 0x00C, // Luigi
        0x0a => 0x00D, // Captain Falcon
        0x0b => 0x00E, // Ness
        0x0c => 0x00F, // Bowser
        0x0d => 0x010, // Peach
        0x0e | 0x0f => 0x011, // Zelda, Sheik
        0x10 => 0x012, // Ice Climbers
        0x13 => 0x013, // Marth
        0x14 => 0x014, // Game & Watch
        0x15 => 0x015, // Falco
        0x16 => 0x016, // Ganondorf
        0x17 => 0x017, // Wario
        0x18 => 0x004, // Meta Knight
        0x19 => 0x003, // Pit
        0x1a => 0x018, // Olimar
        0x1b => 0x019, // Lucas
        0x1c => 0x01A, // Diddy Kong
        0x1e => 0x01C, // Charizard
        0x20 => 0x01D, // Squirtle
        0x22 => 0x01E, // Ivysaur
        0x23 => 0x005, // Dedede
        0x24 => 0x01F, // Lucario
        0x25 => 0x020, // Ike
        0x26 => 0x021, // R.O.B.
        0x27 => 0x022, // Jigglypuff
        0x28 => 0x023, // Toon Link
        0x29 => 0x024, // Wolf
        0x2a => 0x025, // Snake
        0x2b => 0x026, // Sonic
        0x32 => 0x145, // Roy
        0x33 => 0x144, // Mewtwo
        0x35 => 0x146, // Knuckles
        _ => return None,
    })
}

/// The bank a file is by its name, the game's own ("Voice/145.sawnd").
pub fn bank_named(path: &str) -> Option<u32> {
    let name = path.rsplit('/').next()?.to_ascii_lowercase();
    let no = name.strip_suffix(".sawnd")?;
    (no.len() == 3 && no.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(no, 16).ok())?
}

/// The bank a mod's file is: by its name, or for one named otherwise ("26.sawnd", "Mia [Voice].sawnd") by the group
/// in it. (The group in the banks of P+'s own fighters, Roy's, is not theirs, so those go by their name alone.)
pub fn bank_of(path: &str, bytes: &[u8]) -> Option<u32> {
    if !path.to_ascii_lowercase().ends_with(".sawnd") {
        return None;
    }
    bank_named(path).or_else(|| read_bank(bytes).ok()?.group_id.checked_sub(SAWND_GROUP_ID_BIAS))
}

/// A bank by itself: how many files it has is not in it, but the first one's header comes right after their table.
fn read_bank(bytes: &[u8]) -> Result<Sawnd, String> {
    let magic = |at: usize| bytes.get(at..at + 4).is_some_and(|m| matches!(m, b"RWSD" | b"RSEQ" | b"RBNK"));
    let count = (1..=16).find(|n| magic(9 + n * 12)).ok_or("not a sound bank")?;
    let id = |i: usize| i32::from_be_bytes(bytes[9 + i * 12..13 + i * 12].try_into().unwrap());
    let items = (0..count).map(|i| BrsarGroupItem { file_id: id(i), ..Default::default() }).collect();
    parse_sawnd(bytes, &BrsarGroup { items, ..Default::default() }).map_err(|e| e.message)
}

/// Whether the game can load `bank` where it loads `own`, the card's: the same tables and sizes, the same sounds
/// in it, and each wave inside its data. The waves may differ, and how a sound plays its own (volume, pan, pitch).
pub fn check(bank: &[u8], own: &[u8]) -> Result<(), String> {
    let ours = read_bank(own).map_err(|e| format!("the game's own bank: {e}"))?;
    if bank.len() != own.len() {
        return Err(format!("it is {} bytes, the game's is {}", bank.len(), own.len()));
    }
    // (Version, group, the files' ids, and where and how long their data is.)
    let tables = 9 + ours.files.len() * 12;
    if bank[..tables] != own[..tables] {
        return Err("its tables are not the game's".into());
    }
    let bank = read_bank(bank)?;
    for (new, old) in bank.files.iter().zip(&ours.files) {
        if new.header.len() != old.header.len() {
            return Err(format!("file {}: its header is {} bytes, the game's is {}", old.file_id, new.header.len(), old.header.len()));
        }
        if new.header != old.header {
            check_sounds(&new.header, &old.header, new.wave_data.len()).map_err(|e| format!("file {}: {e}", old.file_id))?;
        }
    }
    Ok(())
}

/// A fighter's bank has a file of its voice and one of its effects, in either order (two of each where two fighters
/// share it). In Project+ Ex's 27 a voice has at most 79 sounds and effects at least 87.
const MOST_VOICE_SOUNDS: usize = 80;

fn is_effects(header: &[u8]) -> bool {
    is_rwsd(header) && parse_rwsd(header).is_ok_and(|s| s.entries.len() > MOST_VOICE_SOUNDS)
}

/// `bank` as the game can load it where it loads `own`, the card's ([`check`]): a file with less data than the card's is
/// filled up with silence, never with the fighter's own sounds. Effects with more are left out for the card's own, and
/// a voice with more is refused: without it the fighter would sound as ever. With the ids of the files left out.
pub fn fit(bank: &[u8], own: &[u8]) -> Result<(Vec<u8>, Vec<u32>), String> {
    let Err(why) = check(bank, own) else { return Ok((bank.to_vec(), Vec::new())) };
    let (new, ours) = (read_bank(bank)?, read_bank(own).map_err(|e| format!("the game's own bank: {e}"))?);
    let ids = |s: &Sawnd| s.files.iter().map(|f| (f.file_id, f.header.len())).collect::<Vec<_>>();
    if new.group_id != ours.group_id || ids(&new) != ids(&ours) {
        return Err(why);
    }
    let mut out = own.to_vec();
    let mut left_out = Vec::new();
    let data = own.len() - waves_len(own);
    let mut header = 9 + ours.files.len() * 12;
    for (i, (new, old)) in new.files.iter().zip(&ours.files).enumerate() {
        // (Headers may have padding between them.)
        header += own[header..].windows(old.header.len()).position(|w| w == old.header).ok_or("the game's own bank can't be read")?;
        if new.wave_data.len() > old.wave_data.len() {
            if !is_effects(&old.header) {
                return Err(format!("its voice (file {}) is {} bytes, the game's has room for {}", old.file_id, new.wave_data.len(), old.wave_data.len()));
            }
            left_out.push(old.file_id);
        } else {
            let at = data + u32::from_be_bytes(own[13 + i * 12..17 + i * 12].try_into().unwrap()) as usize;
            out[header..header + new.header.len()].copy_from_slice(&new.header);
            out[at..at + old.wave_data.len()].fill(0);
            out[at..at + new.wave_data.len()].copy_from_slice(&new.wave_data);
        }
        header += old.header.len();
    }
    check(&out, own)?;
    Ok((out, left_out))
}

/// How long the waves of a bank are, all its files'.
fn waves_len(bank: &[u8]) -> usize {
    u32::from_be_bytes(bank[5..9].try_into().unwrap()) as usize
}

/// [`check`], of a file's header (an RWSD).
fn check_sounds(new: &[u8], old: &[u8], data: usize) -> Result<(), String> {
    const OTHER: &str = "its sounds are not the game's";
    if !is_rwsd(old) || new.len() != old.len() {
        return Err(OTHER.into());
    }
    let sounds = parse_rwsd(old).map_err(|e| e.message)?;
    let waves_at = u32::from_be_bytes(old[0x18..0x1c].try_into().unwrap()) as usize;
    // All of it up to the count of waves, but for the values of a sound (pitch, pan, sends) and of its notes
    // (wave, envelope, key, volume, pan, pitch). Compared before it is read, as its lists could be made to take
    // for ever.
    let mut same = new.to_vec();
    let values = sounds.entries.iter().flat_map(|e| std::iter::once((e.at, 0x0c)).chain(e.notes.iter().map(|n| (n.at, 0x14))));
    for (at, len) in values {
        same.get_mut(at..at + len).zip(old.get(at..at + len)).ok_or(OTHER)?.0.copy_from_slice(&old[at..at + len]);
    }
    let end = (waves_at + 12).min(old.len());
    if same[..end] != old[..end] {
        return Err(OTHER.into());
    }
    let new = parse_rwsd(new).map_err(|e| e.message)?;
    // (One described as the game's own is fine: a few of those are empty, or end a byte past the data.)
    if let Some(i) = (0..new.waves.len()).find(|&i| new.waves.get(i) != sounds.waves.get(i) && !wave_fits(&new.waves[i], data)) {
        return Err(format!("its wave {i} is not in its data"));
    }
    let wave = |s: &Rwsd, entry: usize, note: usize| s.entries[entry].notes[note].wave_index;
    for (i, e) in new.entries.iter().enumerate() {
        for n in 0..e.notes.len() {
            let w = wave(&new, i, n);
            if w != wave(&sounds, i, n) && usize::try_from(w).map_or(true, |w| w >= new.waves.len()) {
                return Err(format!("its sound {i} plays a wave it doesn't have"));
            }
        }
    }
    Ok(())
}

/// (An empty wave of the game's has a loop's start past its end, and doesn't loop.)
fn wave_fits(w: &RwsdWave, data: usize) -> bool {
    let bytes = match w.encoding {
        wave_encoding::PCM8 => w.sample_count,
        wave_encoding::PCM16 => w.sample_count * 2,
        wave_encoding::ADPCM => samples_to_nibbles(w.sample_count).div_ceil(2),
        _ => return false,
    };
    let inside = |at: u32| u64::from(w.data_location) + u64::from(at) + bytes <= data as u64;
    let decodes = |c: &Option<Vec<i16>>| w.encoding != wave_encoding::ADPCM || c.is_some();
    (1..=2).contains(&w.channels.len()) && (!w.looped || w.loop_start <= w.sample_count) && w.channels.iter().all(|c| inside(c.data_offset) && decodes(&c.coefs))
}

/// Where the game looks for the bank of the fighter `kind` on the card.
fn card_path(kind: u32) -> Option<String> {
    Some(format!("{PPLUS_ROOT}/pf/{}", sawnd_path(sound_bank(kind)? as usize)))
}

/// The group `no` of the game's sound archive (`smashbros_sound.brsar`), as a bank.
pub fn archive_bank(archive: &[u8], no: u32) -> Result<Vec<u8>, String> {
    let sounds = parse_brsar(archive).map_err(|e| e.message)?;
    let group = sounds.groups.get(no as usize).ok_or("not in the sound archive")?;
    let part = |base: u32, at: u32, len: u32| {
        let from = base as usize + at as usize;
        archive.get(from..from + len as usize).ok_or("the sound archive is cut short")
    };
    let mut files = Vec::new();
    for item in &group.items {
        let header = part(group.header_offset, item.header_offset, item.header_length)?;
        // (P+ takes a header's length from the header, and so where the next one starts.)
        let len = header.get(8..12).map_or(0, |l| u32::from_be_bytes(l.try_into().unwrap()) as usize);
        let header = header.get(..len).filter(|h| !h.is_empty()).ok_or("a sound file without its header")?;
        // (Each file's waves start on 32 bytes, as they do on the disc.)
        let mut waves = part(group.wave_data_offset, item.data_offset, item.data_length)?.to_vec();
        waves.resize(waves.len().next_multiple_of(32), 0);
        files.push((u32::try_from(item.file_id).map_err(|_| "a sound file without a number")?, header, waves));
    }
    let bank = build_sawnd(no, &files.iter().map(|(id, header, waves)| (*id, *header, &waves[..])).collect::<Vec<_>>());
    read_bank(&bank).map(|_| bank)
}

/// Why a voice wasn't fitted.
enum NoFit {
    /// The game's own bank isn't here to compare with.
    NoOwn(String),
    Unfit(String),
}

impl std::fmt::Display for NoFit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (NoFit::NoOwn(e) | NoFit::Unfit(e)) = self;
        f.write_str(e)
    }
}

impl Library {
    /// Mutes the voices of the skins `shas`, or lets them be heard. A bank has room for one voice, so the others of the
    /// same bank are then muted: what shows as on is what the game plays. (Skins that share a voice, one mod's, are on
    /// together. Of `shas` with several voices for a bank, the one added last is heard.)
    pub fn set_voice(&mut self, shas: &[String], on: bool) -> Result<(), String> {
        let voice = |lib: &Library, s: &LibrarySkin| Some(sha256_hex(&std::fs::read(lib.picture_path(&s.sha256, "voice")?).ok()?));
        let mut heard = BTreeMap::new();
        for s in self.all().iter().filter(|s| on && s.has_voice && shas.contains(&s.sha256)) {
            heard.insert(sound_bank(s.kind), voice(self, s));
        }
        let off: Vec<Option<bool>> = (self.all().iter())
            .map(|s| match (s.has_voice, shas.contains(&s.sha256), heard.get(&sound_bank(s.kind))) {
                (false, ..) => None,
                (true, true, None) => Some(true),
                (true, asked, Some(v)) if voice(self, s) == *v => asked.then_some(false),
                (true, _, Some(_)) => Some(true),
                (true, false, None) => None,
            })
            .collect();
        self.set_voices_off(&off)
    }

    /// The game's own bank of the fighter `kind`: the card's, else the one in the sound archive of the card or the
    /// disc. That is 60 MB, taken out of the disc image each time, so the disc's bank is kept (`<skins>/banks`).
    fn own_bank(&self, vol: &Fat32Volume, kind: u32) -> Result<Vec<u8>, String> {
        let no = sound_bank(kind).ok_or("a fighter without a sound bank")?;
        if let Ok(own) = vol.read_file(&card_path(kind).unwrap_or_default()) {
            return Ok(own);
        }
        if let Ok(archive) = vol.read_file(&format!("{PPLUS_ROOT}/pf/{BRSAR_FILE}")) {
            return archive_bank(&archive, no);
        }
        let kept = self.banks().join(format!("{no:03X}.sawnd"));
        if let Some(own) = std::fs::read(&kept).ok().filter(|b| read_bank(b).is_ok()) {
            return Ok(own);
        }
        let archive = self.disc().and_then(|d| d(BRSAR_FILE)).ok_or("the Brawl disc's sounds could not be read")?;
        let own = archive_bank(&archive, no)?;
        if let Err(e) = ppo_common::fs_stat::create_dir_all(self.banks()).and_then(|()| std::fs::write(&kept, &own)) {
            LOG.warn(format!("{}: not kept: {e}", kept.display()));
        }
        Ok(own)
    }

    /// [`fit`], to the game's own bank of the fighter `kind`.
    fn fit_own(&self, vol: &Fat32Volume, kind: u32, bank: &[u8]) -> Result<(Vec<u8>, Vec<u32>), NoFit> {
        let own = self.own_bank(vol, kind).map_err(NoFit::NoOwn)?;
        fit(bank, &own).map_err(NoFit::Unfit)
    }

    /// Keeps the bank that came with the skin `sha256` beside it, unless the game can't take it. It is fitted at each
    /// game start, so it is kept as it came, and also when there is nothing to compare it with yet.
    pub(crate) fn keep_voice(&self, vol: Option<&Fat32Volume>, kind: u32, sha256: &str, bank: &[u8]) -> bool {
        if let Some(Err(NoFit::Unfit(e))) = vol.map(|v| self.fit_own(v, kind, bank)) {
            LOG.warn(format!("{}: its voice was left out: {e}", by_kind(kind).map_or("?", |f| f.name)));
            return false;
        }
        self.picture_path(sha256, "voice").is_some_and(|p| std::fs::write(p, bank).is_ok())
    }
}

/// The banks of the skins `on` (those in the game, in the order they were added) as the card gets them, and a line
/// for the log of each, but for the voices muted. Of two with a voice for one bank, the one added last has it.
pub fn voice_files<'a>(library: &Library, vol: &Fat32Volume, on: impl Iterator<Item = &'a LibrarySkin>) -> (Vec<CardFile>, Vec<String>) {
    let mut out: BTreeMap<String, (CardFile, String)> = BTreeMap::new();
    for skin in on.filter(|s| s.has_voice && !s.voice_off) {
        let (Some(path), Some(file)) = (card_path(skin.kind), library.picture_path(&skin.sha256, "voice")) else { continue };
        // (The card may be another release's than the one it was imported with.)
        let bank = std::fs::read(file).map_err(|e| e.to_string()).and_then(|b| library.fit_own(vol, skin.kind, &b).map_err(|e| e.to_string()));
        match bank {
            Ok((data, left_out)) => {
                let without = if left_out.is_empty() { String::new() } else { format!(", with the game's own effects (its own, {left_out:?}, are longer)") };
                let line = format!("{path}: the voice of \"{}\"{without}", skin.name);
                out.insert(path.clone(), (CardFile { path, data }, line));
            }
            Err(e) => LOG.warn(format!("Play: the voice of {} was left out: {e}", skin.name)),
        }
    }
    out.into_values().unzip()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::fighters::FIGHTERS;
    use ppo_brawl_assets::formats::rwsd::{build_rwsd, BuildRwsdChannel, BuildRwsdEntry, BuildRwsdWave};
    use ppo_brawl_assets::formats::sawnd::build_sawnd;

    fn wave(samples: &[u8]) -> BuildRwsdWave {
        let channel = BuildRwsdChannel { data: samples.to_vec(), ..Default::default() };
        BuildRwsdWave { encoding: wave_encoding::PCM8, sample_rate: 22050, sample_count: samples.len() as u64, channels: vec![channel], ..Default::default() }
    }

    fn entry(wave_index: i32) -> BuildRwsdEntry {
        BuildRwsdEntry { wave_index, ..Default::default() }
    }

    /// A bank of a voice (two sounds, `fill` in their waves) and the fighter's effects.
    pub(crate) fn bank(fill: u8) -> Vec<u8> {
        let voice = build_rwsd(&[entry(0), entry(1)], &[wave(&[fill; 64]), wave(&[fill; 32])]);
        let effects = build_rwsd(&[entry(0)], &[wave(&[7; 32])]);
        build_sawnd(1, &[(261, &voice.header, &voice.wave_data), (629, &effects.header, &effects.wave_data)])
    }

    #[test]
    fn a_bank_by_its_name() {
        assert_eq!(bank_named("Sora/Voice/145.sawnd"), Some(0x145));
        assert_eq!(bank_named("00b.SAWND"), Some(0x00B));
        for other in ["1145.sawnd", "064_Smashville.sawnd", "+45.sawnd", "145.pac", "Sora.sawnd"] {
            assert_eq!(bank_named(other), None, "{other}");
        }
    }

    #[test]
    fn a_bank_named_otherwise_goes_by_its_group() {
        assert_eq!(bank_of("Mia [Voice].sawnd", &bank(1)), Some(1));
        assert_eq!(bank_of("26.sawnd", &bank(1)), Some(1));
        assert_eq!(bank_of("145.sawnd", &bank(1)), Some(0x145));
        assert_eq!(bank_of("26.bnk", &bank(1)), None);
        assert_eq!(bank_of("Voice.sawnd", &[0; 40]), None);
    }

    /// A bank with a voice of `voice` samples and effects (as many sounds as a fighter's) of `effects`, in either order.
    fn sized(fill: u8, voice: usize, effects: usize, voice_first: bool) -> Vec<u8> {
        let voice = build_rwsd(&[entry(0), entry(0)], &[wave(&vec![fill; voice])]);
        let effects = build_rwsd(&vec![entry(0); MOST_VOICE_SOUNDS + 1], &[wave(&vec![fill; effects])]);
        let mut files = [(261, &voice.header[..], &voice.wave_data[..]), (629, &effects.header[..], &effects.wave_data[..])];
        if !voice_first {
            files.reverse();
        }
        build_sawnd(1, &files)
    }

    #[test]
    fn a_bank_of_another_length_is_made_the_cards() {
        for voice_first in [true, false] {
            let (v, e) = if voice_first { (0, 1) } else { (1, 0) };
            let own = sized(1, 640, 640, voice_first);
            // One that fits is as it was.
            let same = sized(9, 640, 640, voice_first);
            assert_eq!(fit(&same, &own), Ok((same.clone(), vec![])));
            // A shorter voice: its own sounds, then silence. Effects: shorter too, or longer, which are the card's.
            for (effects, left_out) in [(320, vec![]), (6400, vec![629])] {
                let short = sized(9, 320, effects, voice_first);
                assert!(check(&short, &own).is_err());
                let (made, left) = fit(&short, &own).unwrap();
                assert_eq!((made.len(), &left), (own.len(), &left_out));
                assert_eq!(check(&made, &own), Ok(()));
                let (made, short, own) = (read_bank(&made).unwrap(), read_bank(&short).unwrap(), read_bank(&own).unwrap());
                let voice = &short.files[v].wave_data;
                assert_eq!(made.files[v].header, short.files[v].header);
                assert_eq!(made.files[v].wave_data[..voice.len()], voice[..]);
                assert!(voice.len() < own.files[v].wave_data.len() && made.files[v].wave_data[voice.len()..].iter().all(|&b| b == 0));
                if left.is_empty() {
                    assert_eq!(made.files[e].header, short.files[e].header);
                } else {
                    assert_eq!(made.files[e], own.files[e]);
                }
            }
            // A longer voice is refused, whatever its effects.
            for effects in [320, 640, 6400] {
                let long = fit(&sized(9, 6400, effects, voice_first), &own);
                assert!(long.as_ref().is_err_and(|e| e.contains("its voice (file 261)")), "{long:?}");
            }
            // Another fighter's; one with other files.
            let mut other = sized(9, 320, 320, voice_first);
            other[4] = 9;
            assert!(fit(&other, &own).is_err());
            assert!(fit(&bank(9), &own).is_err());
        }
    }

    /// A sound archive with [`bank`]`(fill)` as its group 1.
    pub(crate) fn archive(fill: u8) -> Vec<u8> {
        use ppo_brawl_assets::formats::brsar::{build_brsar, BuildBrsarFile, BuildBrsarGroup};
        // (Files are numbered in it from 0, without a gap.)
        let of = |files: Vec<Sawnd>| files.into_iter().flat_map(|b| b.files);
        let files = |b: Vec<u8>, first: i32| of(vec![read_bank(&b).unwrap()]).zip(first..).map(|(f, file_id)| BuildBrsarFile { file_id, header: f.header, wave_data: f.wave_data }).collect();
        build_brsar(&[], &[BuildBrsarGroup { name: "common".into(), files: files(bank(0), 0) }, BuildBrsarGroup { name: "mario".into(), files: files(bank(fill), 2) }])
    }

    #[test]
    fn a_bank_out_of_the_sound_archive() {
        let archive = archive(5);
        let made = archive_bank(&archive, 1).unwrap();
        let (got, want) = (read_bank(&made).unwrap(), read_bank(&bank(5)).unwrap());
        assert_eq!((got.group_id, got.files.iter().map(|f| f.file_id).collect::<Vec<_>>()), (want.group_id, vec![2, 3]));
        for (g, w) in got.files.iter().zip(&want.files) {
            assert_eq!((&g.header, &g.wave_data[..w.wave_data.len()]), (&w.header, &w.wave_data[..]));
            assert_eq!(g.wave_data.len() % 32, 0);
        }
        assert_eq!(check(&made, &made), Ok(()));
        assert!(archive_bank(&archive, 2).is_err());
        assert!(archive_bank(&archive[..archive.len() - 40], 1).is_err());
        assert!(archive_bank(&[0; 40], 1).is_err());
    }

    #[test]
    fn every_fighter_has_a_bank() {
        for f in &FIGHTERS {
            assert!(sound_bank(u32::from(f.kind)).is_some(), "{}", f.name);
        }
        let banks: std::collections::BTreeSet<_> = FIGHTERS.iter().filter_map(|f| sound_bank(u32::from(f.kind))).collect();
        assert_eq!(banks.len(), FIGHTERS.len() - 2);
    }

    #[test]
    fn other_waves_and_volumes_fit_and_another_shape_does_not() {
        let own = bank(1);
        assert_eq!(check(&bank(9), &own), Ok(()));
        // The first file's header, and in it the first sound's note and the first wave.
        let h = 9 + 2 * 12;
        let sounds = parse_rwsd(&read_bank(&own).unwrap().files[0].header).unwrap();
        let note = h + sounds.entries[0].notes[0].at;
        let waves = h + u32::from_be_bytes(own[h + 0x18..h + 0x1c].try_into().unwrap()) as usize;
        let first_wave = waves + u32::from_be_bytes(own[waves + 12..waves + 16].try_into().unwrap()) as usize;
        let with = |at: usize, bytes: &[u8]| {
            let mut b = bank(9);
            b[at..at + bytes.len()].copy_from_slice(bytes);
            check(&b, &own)
        };
        assert_eq!(with(note + 0x0d, &[90]), Ok(()));
        assert_eq!(with(note, &[0, 0, 0, 1]), Ok(()));
        let refused = |r: Result<(), String>, why: &str| assert!(r.as_ref().is_err_and(|e| e.contains(why)), "{r:?}, not {why}");
        refused(with(note, &[0, 0, 0, 2]), "a wave it doesn't have");
        refused(with(first_wave + 0x14, &[0, 0, 1, 0]), "wave 0 is not in its data");
        // How many sounds there are, how many waves, a file's id, the group.
        refused(with(h + 0x28, &[0, 0, 0, 1]), "sounds are not the game's");
        refused(with(waves + 8, &[0, 0, 0, 1]), "sounds are not the game's");
        refused(with(9, &[0, 0, 0, 1]), "tables");
        refused(with(1, &[0, 0, 0, 1]), "tables");
        refused(check(&own[..own.len() - 1], &own), "bytes");
        refused(check(&[0; 40], &[0; 40]), "not a sound bank");
        // No byte of a header that is broken makes it panic.
        for at in 0..h + sounds.entries[0].at + 0x200 {
            for value in [0, 0x7f, 0xff] {
                let _ = with(at.min(own.len() - 1), &[value]);
            }
        }
    }

    /// The banks of a real card fit in their own place: `PPO_SAWNDS=<folder of .sawnd files>`.
    #[test]
    #[ignore]
    fn real_banks_fit_in_their_own_place() {
        let dir = std::env::var("PPO_SAWNDS").expect("PPO_SAWNDS");
        let mut seen = 0;
        for f in std::fs::read_dir(&dir).unwrap().flatten() {
            let Some(no) = bank_named(&f.file_name().to_string_lossy()) else { continue };
            let own = std::fs::read(f.path()).unwrap();
            assert_eq!(check(&own, &own), Ok(()), "{no:03X}");
            for file in read_bank(&own).unwrap().files.iter().filter(|f| is_rwsd(&f.header)) {
                assert_eq!(check_sounds(&file.header, &file.header, file.wave_data.len()), Ok(()), "{no:03X}, file {}", file.file_id);
            }
            // Half of its sounds' files are voices.
            let files = read_bank(&own).unwrap().files;
            let sounds = files.iter().filter(|f| is_rwsd(&f.header)).count();
            if no != 0 {
                assert_eq!(files.iter().filter(|f| is_effects(&f.header)).count() * 2, sounds, "{no:03X}");
            }
            seen += 1;
        }
        println!("{seen} banks");
        assert!(seen > 0);
        // A mod's bank for one of them: `PPO_SAWND=<file>`.
        if let Ok(mod_file) = std::env::var("PPO_SAWND") {
            let bank = std::fs::read(&mod_file).unwrap();
            let no = bank_of(&mod_file, &bank).expect("whose bank it is");
            let own = std::fs::read(std::path::Path::new(&dir).join(format!("{no:03X}.sawnd"))).unwrap();
            let (made, left_out) = fit(&bank, &own).unwrap();
            println!("{no:03X}: {} bytes made {}, left out {left_out:?}", bank.len(), made.len());
            if let Ok(to) = std::env::var("PPO_FITTED") {
                std::fs::write(to, made).unwrap();
            }
        }
    }
}
