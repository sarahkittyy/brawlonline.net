//! A stage's file (`pf/stage/melee/STG<name>.pac`): an ARC with the stage's own ARC packed in it. That one has what is
//! seen (models, textures, scenes) beside what the game plays by (collisions, positions, the module's data).

use ppo_brawl_assets::formats::lz77::{compress_lz77, detect_compression};
use std::sync::Arc;

/// An unpacked stage is held to this; the game's own stage heap has less room ([`crate::fit::MAX_STAGE`]).
const MAX_UNPACKED: usize = 32 << 20;
const MAX_ENTRIES: usize = 4096;

pub const MISC: i16 = 1;
pub const MODEL: i16 = 2;
pub const TEXTURE: i16 = 3;
pub const SCENE: i16 = 5;

/// The outer ARC's entries: the stage's ARC, and its effects.
const STAGE: (i16, i16) = (MISC, 1);
const EFFECTS: (i16, i16) = (MISC, 2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: i16,
    pub index: i16,
    pub group: u8,
    /// The entry this one stands for, by its place in the ARC (-1: none).
    pub redirect: i16,
    /// As the file has it (maybe packed).
    pub data: Arc<[u8]>,
}

impl Entry {
    pub fn key(&self) -> (i16, i16) {
        (self.kind, self.index)
    }

    /// The bytes the game gets, or nothing when they can't be unpacked.
    pub fn unpacked(&self) -> Option<Arc<[u8]>> {
        if self.data.starts_with(b"bres") || self.data.starts_with(b"ARC\0") || detect_compression(&self.data).is_none() {
            return Some(self.data.clone());
        }
        skin_check::inflate(&self.data, MAX_UNPACKED).ok().map(Into::into)
    }
}

/// One ARC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    head: [u8; 0x40],
    pub entries: Vec<Entry>,
}

impl Archive {
    pub fn read(bytes: &[u8]) -> Option<Archive> {
        if !bytes.starts_with(b"ARC\0") {
            return None;
        }
        let head: [u8; 0x40] = bytes.get(..0x40)?.try_into().ok()?;
        let count = usize::from(u16::from_be_bytes([head[6], head[7]]));
        if count > MAX_ENTRIES {
            return None;
        }
        let mut entries = Vec::with_capacity(count);
        let mut at = 0x40;
        for _ in 0..count {
            let h = bytes.get(at..at + 0x20)?;
            let i16_at = |o: usize| i16::from_be_bytes([h[o], h[o + 1]]);
            let size = usize::try_from(i32::from_be_bytes(h[4..8].try_into().ok()?)).ok()?;
            let data = bytes.get(at + 0x20..(at + 0x20).checked_add(size)?)?;
            entries.push(Entry { kind: i16_at(0), index: i16_at(2), group: h[8], redirect: i16_at(10), data: data.into() });
            at = (at + 0x20 + size).next_multiple_of(0x20);
        }
        Some(Archive { head, entries })
    }

    pub fn write(&self) -> Vec<u8> {
        let mut out = self.head.to_vec();
        out[6..8].copy_from_slice(&(self.entries.len() as u16).to_be_bytes());
        for e in &self.entries {
            let mut h = [0u8; 0x20];
            h[0..2].copy_from_slice(&e.kind.to_be_bytes());
            h[2..4].copy_from_slice(&e.index.to_be_bytes());
            h[4..8].copy_from_slice(&(e.data.len() as u32).to_be_bytes());
            h[8] = e.group;
            h[10..12].copy_from_slice(&e.redirect.to_be_bytes());
            out.extend_from_slice(&h);
            out.extend_from_slice(&e.data);
            out.resize(out.len().next_multiple_of(0x20), 0);
        }
        out
    }

    /// The entry `key`, or the one it stands for.
    pub fn find(&self, key: (i16, i16)) -> Option<&Entry> {
        self.resolve(self.entries.iter().find(|e| e.key() == key)?)
    }

    pub fn resolve<'a>(&'a self, mut e: &'a Entry) -> Option<&'a Entry> {
        for _ in 0..4 {
            if !e.data.is_empty() || e.redirect < 0 {
                return Some(e);
            }
            e = self.entries.get(e.redirect as usize)?;
        }
        None
    }
}

/// A stage's file, unpacked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageFile {
    outer: Archive,
    pub stage: Archive,
    /// The stage's ARC unpacked.
    pub unpacked: usize,
    /// Only that one is packed, as in the game's own: it has little room to load the file before it unpacks it.
    pub is_packed: bool,
}

impl StageFile {
    pub fn read(bytes: &[u8]) -> Option<StageFile> {
        // (Some are packed whole.)
        let whole;
        let outside = !bytes.starts_with(b"ARC\0");
        let bytes = if bytes.starts_with(b"ARC\0") {
            bytes
        } else {
            whole = skin_check::inflate(bytes, MAX_UNPACKED).ok()?;
            &whole
        };
        let outer = Archive::read(bytes)?;
        let own = outer.find(STAGE)?;
        let inner = own.unpacked()?;
        Some(StageFile { stage: Archive::read(&inner)?, unpacked: inner.len(), is_packed: !outside && !own.data.starts_with(b"ARC\0"), outer })
    }

    pub fn effects(&self) -> Option<&Entry> {
        self.outer.find(EFFECTS)
    }

    /// This file with another stage's ARC in it, and other effects.
    pub fn with(&self, stage: &Archive, effects: Option<&Entry>) -> Vec<u8> {
        let mut outer = self.outer.clone();
        for e in &mut outer.entries {
            if e.key() == STAGE {
                e.data = compress_lz77(&stage.write(), true).into();
            } else if let Some(effects) = effects.filter(|_| e.key() == EFFECTS) {
                e.data = effects.data.clone();
            }
        }
        outer.write()
    }
}
