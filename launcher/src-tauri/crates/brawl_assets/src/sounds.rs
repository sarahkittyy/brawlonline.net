//! Looks sound effects up in the disc's sound archive (and Project+'s SD card group replacements) and decodes them.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::rc::Rc;

use crate::catalog::{Origin, SoundCandidate, BRSAR_FILE};
use crate::formats::brsar::{
    file_groups, find_sound, parse_brsar, read_brsar_file, sound_type, Brsar, BrsarFileData, BrsarGroup, BrsarSound,
};
use crate::formats::rwsd::{decode_rwsd_sound, is_rwsd, parse_rwsd, DecodedSound};
use crate::formats::sawnd::{parse_sawnd, sawnd_file, sawnd_path, Sawnd};
use crate::js::{math_round, Error, Result};
use crate::sources::FileData;

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedSound {
    pub sound: BrsarSound,
    /// The group the bytes are from (`None` where the original has `undefined`: a group number the archive lacks).
    pub group: Option<BrsarGroup>,
    pub origin: Origin,
    /// Where the bytes came from: the BRSAR path, or the .sawnd path on the SD card.
    pub source: String,
    pub decoded: DecodedSound,
    /// A JavaScript number: whole, or Infinity or NaN for a sample rate of 0.
    pub duration_ms: f64,
}

/// A source's sound archive: its bytes and what was parsed from them.
#[derive(Debug)]
pub struct Archive {
    pub buf: FileData,
    pub brsar: Brsar,
}

pub fn sound_duration_ms(d: &DecodedSound) -> f64 {
    let frames = d.channels.iter().map(Vec::len).max().unwrap_or(0);
    math_round((frames as f64 / d.sample_rate) * 1000.0)
}

/// `read` of [`SoundLibrary`]: a file of the disc (relative to DATA/files) or of the P+ SD card (relative to
/// /Project+/pf/), or `None`.
pub type ReadFile<'a> = dyn FnMut(Origin, &str) -> Result<Option<FileData>> + 'a;

/// What a [`SoundLibrary`] has read so far. Each answer is kept, an error too (the original keeps the promise).
#[derive(Default)]
pub(crate) struct SoundState {
    archives: HashMap<Origin, Result<Option<Rc<Archive>>>>,
    sawnds: HashMap<usize, Result<Option<Rc<Sawnd>>>>,
}

impl SoundState {
    pub(crate) fn archive(&mut self, read: &mut ReadFile, origin: Origin) -> Result<Option<Rc<Archive>>> {
        if let Some(known) = self.archives.get(&origin) {
            return known.clone();
        }
        let loaded = read(origin, BRSAR_FILE).and_then(|buf| match buf {
            Some(buf) => {
                let brsar = parse_brsar(&buf)?;
                Ok(Some(Rc::new(Archive { buf, brsar })))
            }
            None => Ok(None),
        });
        self.archives.insert(origin, loaded.clone());
        loaded
    }

    /// P+'s replacement of a sound group (`None` when the SD card does not replace it).
    fn sawnd(&mut self, read: &mut ReadFile, group: &BrsarGroup) -> Result<Option<Rc<Sawnd>>> {
        if let Some(known) = self.sawnds.get(&group.id) {
            return known.clone();
        }
        let loaded = read(Origin::Sd, &sawnd_path(group.id)).and_then(|buf| match buf {
            Some(buf) => Ok(Some(Rc::new(parse_sawnd(&buf, group)?))),
            None => Ok(None),
        });
        self.sawnds.insert(group.id, loaded.clone());
        loaded
    }

    pub(crate) fn load(&mut self, read: &mut ReadFile, c: &SoundCandidate) -> Result<Option<LoadedSound>> {
        let sd_archive = if c.origin == Origin::Sd { self.archive(read, Origin::Sd)? } else { None };
        let info = match &sd_archive {
            Some(archive) => Some(Rc::clone(archive)),
            None => self.archive(read, Origin::Disc)?,
        };
        let Some(info) = info else {
            return Ok(None);
        };
        let Some(sound) = find_sound(&info.brsar, c.sound) else {
            return Ok(None);
        };
        if sound.sound_type != sound_type::WAVE {
            return Err(Error::new(format!("{} is not a wave sound", c.sound)));
        }
        let mut data: Option<BrsarFileData> = None;
        let mut source = BRSAR_FILE.to_string();
        if c.origin == Origin::Sd {
            for group in file_groups(&info.brsar, sound.file_id) {
                let sawnd = self.sawnd(read, group)?;
                data = sawnd.and_then(|sawnd| sawnd_file(&sawnd, group.id, sound.file_id));
                if data.is_some() {
                    source = sawnd_path(group.id);
                    break;
                }
            }
            if data.is_none() {
                if let Some(sd_archive) = &sd_archive {
                    data = read_brsar_file(&sd_archive.buf, &sd_archive.brsar, sound.file_id)?;
                }
            }
        } else {
            data = read_brsar_file(&info.buf, &info.brsar, sound.file_id)?;
        }
        let Some(data) = data else {
            return Ok(None);
        };
        if !is_rwsd(&data.header) {
            return Err(Error::new(format!("{}: file {} is not an RWSD", c.sound, sound.file_id)));
        }
        let decoded = decode_rwsd_sound(&parse_rwsd(&data.header)?, &data.wave_data, sound.index as i64)?;
        let duration_ms = sound_duration_ms(&decoded);
        Ok(Some(LoadedSound {
            sound: sound.clone(),
            group: info.brsar.groups.get(data.group_id).cloned(),
            origin: c.origin,
            source,
            decoded,
            duration_ms,
        }))
    }
}

/// Resolves sound candidates against the game files. `read` returns a file of the disc (relative to DATA/files) or of
/// the P+ SD card (relative to /Project+/pf/), or `None`; it should cache, as the archive is read more than once.
pub struct SoundLibrary<'a> {
    read: Box<ReadFile<'a>>,
    state: SoundState,
}

impl<'a> SoundLibrary<'a> {
    pub fn new(read: impl FnMut(Origin, &str) -> Result<Option<FileData>> + 'a) -> Self {
        SoundLibrary { read: Box::new(read), state: SoundState::default() }
    }

    /// The parsed sound archive of a source (`None` if that source has none).
    pub fn archive(&mut self, origin: Origin) -> Result<Option<Rc<Archive>>> {
        self.state.archive(&mut *self.read, origin)
    }

    /// Loads a candidate. "disc": the disc's archive. "sd": the sound's group as P+ replaces it (sfx/<group>.sawnd),
    /// or an archive on the SD card itself; `None` when the SD card changes nothing for this sound.
    /// Fails when the sound exists but cannot be decoded.
    pub fn load(&mut self, c: &SoundCandidate) -> Result<Option<LoadedSound>> {
        self.state.load(&mut *self.read, c)
    }
}
