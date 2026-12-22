//! Checks a costume file, a player's skin, before the game loads it (docs/design/skins-library.md
//! §10).
//!
//! A costume is `Fit<Name><NN>.pac`: an ARC archive of BRRES files (models, textures, animations),
//! as Project+ ships it LZ77-compressed (type 0x11) or plain. What is checked:
//!
//! - sizes, from what the game's memory holds (docs/design/skins-library.md §11): the file as stored
//!   at most [`MAX_STORED`] (it is copied whole into the Network heap to be unpacked), unpacked at
//!   most [`max_unpacked`] of its fighter (the room beside the fighter's own files in its port's
//!   fighter resource heap);
//! - LZ77 0x10/0x11: inflated with bounds, the output exactly the header's size, the input used up
//!   but for a little padding;
//! - the ARC: at most [`MAX_ENTRIES`] entries, each inside the file; an entry is empty, a BRRES, or
//!   small misc data (kind 1, as Ivysaur's costumes have), which must be
//!   the stock costume's bytes ([`same_skeletons`]);
//! - every BRRES: its root and resource groups, names and sub-files inside it, each sub-file's back
//!   offset to the BRRES right, only the kinds a costume has; TEX0 and PLT0 pixel data inside them;
//! - every MDL0: version 9, its sections' groups and blocks inside it (each block's size and back
//!   offset to the MDL0), its bones: at most [`MAX_BONES`], numbered 0.., parents that are bones of
//!   the same model, no loops.
//!
//! The skeleton of each model is kept as canonical bytes ([`Model::skeleton`]): bone names,
//! parents, transform flags, billboard mode, scale/rotation/translation and both matrices, so a
//! check can require a skin to have exactly the stock skeleton of the costume it stands in for.
//! Mesh, materials and textures may differ; the bones' bounding boxes and visibility bits (which
//! follow the mesh) are left out.
//!
//! What this does not prove: that every field of a model the game reads (materials, shaders, the
//! objects' display lists) is sane. It bounds what can be wrong.

use std::fmt;

/// The largest stored file. The game copies a costume file whole into one block of the Network
/// heap (6) to unpack it, one file at a time. That heap's largest free block is 1,324,928 bytes when
/// fighters load offline and 1,320,704 in an online match (harness tests/test_skin_memory.py,
/// test_skin_big_online.py); this leaves about 90 KiB of it online for what the plugin may add later.
/// P+ 3.2.1's largest stock costume, `FitSamus27.pac`, is 1,096,170 bytes.
pub const MAX_STORED: usize = 0x12_C000;
/// The largest a costume may unpack to for each fighter (Masquerade cosmetic id): the fighter's
/// costume and its resident files (moveset, motions, effects) share the port's fighter resource heap
/// of 0x553400 bytes. Measured in P+ 3.2.1 matches of four (harness tests/test_skin_memory.py):
/// the room is costume 0's unpacked size plus the heap's free block with it loaded, the least seen
/// (items on or off; the results screen keeps the match's heaps). The limit is the room less
/// 64 KiB, and never less than the fighter's largest stock costume (which P+ itself loads); Kirby's
/// room depends on the other fighters (what Kirby copies), so its limit is its largest stock
/// costume.
const FIGHTER_MAX_UNPACKED: [usize; 43] = [
    2_042_816, //  0 mario: room 2_108_352, largest stock 902_720
    1_771_040, //  1 donkey: room 1_836_576, largest stock 1_330_336
    2_051_584, //  2 link: room 2_117_120, largest stock 1_111_200
    1_947_552, //  3 samus: room 2_013_088, largest stock 1_567_072
    2_252_032, //  4 szerosuit: room 2_317_568, largest stock 1_170_464
    2_305_024, //  5 yoshi: room 2_370_560, largest stock 961_504
    603_168, //  6 kirby: room 709_312, largest stock 603_168
    1_329_088, //  7 fox: room 1_390_112, largest stock 1_329_088
    1_689_600, //  8 pikachu: room 1_755_136, largest stock 850_848
    2_304_256, //  9 luigi: room 2_369_792, largest stock 1_124_128
    1_627_488, // 10 captain: room 1_693_024, largest stock 1_357_984
    1_533_472, // 11 ness: room 1_599_008, largest stock 1_216_160
    1_860_320, // 12 koopa: room 1_925_856, largest stock 781_472
    1_003_488, // 13 peach: room 1_069_024, largest stock 974_272
    1_056_160, // 14 zelda: room 1_121_696, largest stock 759_968
    2_229_792, // 15 sheik: room 2_295_328, largest stock 1_363_616
    2_542_144, // 16 popo: room 2_607_680, largest stock 1_110_720
    1_913_184, // 17 marth: room 1_978_720, largest stock 1_140_896
    3_122_848, // 18 gamewatch: room 3_188_384, largest stock 1_384_832
    1_951_840, // 19 falco: room 2_017_376, largest stock 1_292_736
    1_120_224, // 20 ganon: room 1_185_760, largest stock 1_073_824
    1_236_672, // 21 wario: room 1_282_976, largest stock 1_236_672
    2_058_240, // 22 metaknight: room 2_123_776, largest stock 1_187_456
    1_389_408, // 23 pit: room 1_454_944, largest stock 1_099_232
    2_482_208, // 24 pikmin: room 2_547_744, largest stock 1_669_440
    1_188_448, // 25 lucas: room 1_253_984, largest stock 1_082_144
    1_417_824, // 26 diddy: room 1_483_360, largest stock 848_928
    0, // 27 Pokémon Trainer: none in Project+
    1_932_864, // 28 pokelizardon: room 1_998_400, largest stock 685_600
    1_828_128, // 29 pokezenigame: room 1_893_664, largest stock 715_680
    2_294_272, // 30 pokefushigisou: room 2_359_808, largest stock 700_544
    1_348_544, // 31 dedede: room 1_414_080, largest stock 1_067_072
    1_667_616, // 32 lucario: room 1_689_568, largest stock 1_667_616
    2_201_120, // 33 ike: room 2_266_656, largest stock 1_520_160
    2_951_616, // 34 robot: room 3_017_152, largest stock 1_385_088
    2_641_792, // 35 purin: room 2_707_328, largest stock 620_192
    1_468_480, // 36 toonlink: room 1_534_016, largest stock 971_552
    1_578_240, // 37 wolf: room 1_643_776, largest stock 1_419_584
    1_062_624, // 38 snake: room 1_128_160, largest stock 890_784
    944_672, // 39 sonic: room 974_528, largest stock 944_672
    1_839_648, // 40 mewtwo: room 1_905_184, largest stock 1_112_736
    1_307_584, // 41 roy: room 1_373_120, largest stock 1_003_808
    1_272_224, // 42 knuckles: room 1_337_760, largest stock 1_016_736
];
/// The largest any costume may unpack to ([`FIGHTER_MAX_UNPACKED`]'s largest), the bound of
/// [`check_costume`] when the fighter isn't known.
pub const MAX_UNPACKED: usize = {
    let mut max = 0;
    let mut i = 0;
    while i < FIGHTER_MAX_UNPACKED.len() {
        if FIGHTER_MAX_UNPACKED[i] > max {
            max = FIGHTER_MAX_UNPACKED[i];
        }
        i += 1;
    }
    max
};

/// The largest a costume of the fighter with Masquerade cosmetic id `cosmetic` may unpack to; None
/// for an id that is no fighter.
pub fn max_unpacked(cosmetic: u8) -> Option<usize> {
    FIGHTER_MAX_UNPACKED.get(usize::from(cosmetic)).copied().filter(|&n| n > 0)
}
/// Stock costumes have up to 68 entries (Pokémon Trainer's).
pub const MAX_ENTRIES: usize = 256;
/// Bones in one model (stock fighters have under 150).
pub const MAX_BONES: usize = 512;
/// Misc data entries (kind 1, not a BRRES): Ivysaur's are small.
pub const MAX_MISC: usize = 64 * 1024;
/// Bytes an LZ77 stream may leave after its end (stock files leave none; tools may pad to 4 or 32).
pub const MAX_LZ_TRAILING: usize = 32;
/// Names (resource group entries, bones) at most this long.
const MAX_NAME: usize = 256;
/// Sub-file kinds a costume's BRRES may hold.
const KINDS: [&[u8; 4]; 10] =
    [b"MDL0", b"TEX0", b"PLT0", b"CHR0", b"CLR0", b"SRT0", b"PAT0", b"VIS0", b"SHP0", b"SCN0"];
/// MDL0 version 9 (every stock costume's) has 11 sections; the bones are section 1.
const MDL0_SECTIONS: usize = 11;
const BONE_SIZE: usize = 0xD0;

/// Why a file is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The stored file is larger than [`MAX_STORED`] (its size).
    TooLarge(usize),
    /// Unpacked larger than [`MAX_UNPACKED`] or than the caller's limit (its unpacked size).
    UnpackedTooLarge(usize),
    /// The LZ77 stream is broken.
    Compression(&'static str),
    /// Not an ARC archive (after inflating).
    NotArc,
    /// The archive, a BRRES or a model is malformed: where and what.
    Malformed(String),
    /// No model (MDL0) in the file.
    NoModel,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::TooLarge(n) => write!(f, "the file is {n} bytes, more than {MAX_STORED}"),
            Refusal::UnpackedTooLarge(n) => write!(f, "the costume unpacks to {n} bytes, more than allowed"),
            Refusal::Compression(why) => write!(f, "the compression is broken: {why}"),
            Refusal::NotArc => write!(f, "not a costume file (no ARC archive)"),
            Refusal::Malformed(why) => write!(f, "malformed: {why}"),
            Refusal::NoModel => write!(f, "no model in the file"),
        }
    }
}

impl std::error::Error for Refusal {}

/// One model (MDL0) of a costume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    /// The ARC entry it is in (0-based) and its name in the BRRES.
    pub entry: usize,
    pub name: String,
    pub bones: usize,
    /// The skeleton's canonical bytes (see the crate's doc).
    pub skeleton: Vec<u8>,
}

/// A costume that passed the checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Costume {
    pub stored: usize,
    pub unpacked: usize,
    /// It was LZ77-compressed.
    pub compressed: bool,
    /// Every model, in the order of the archive.
    pub models: Vec<Model>,
    /// Misc data entries: the entry index and its bytes.
    pub misc: Vec<(usize, Vec<u8>)>,
}

impl Costume {
    /// The bone names and parents of every model as one string of bytes, for a server to keep a
    /// hash of (what skeleton a skin has, without the card to compare it with).
    pub fn skeleton_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for m in &self.models {
            out.extend_from_slice(m.name.as_bytes());
            out.push(0);
            out.extend_from_slice(&(m.skeleton.len() as u32).to_be_bytes());
            out.extend_from_slice(&m.skeleton);
        }
        out
    }
}

/// The unpacked size an LZ77-compressed costume's header gives; None for anything else (a plain
/// ARC's unpacked size is its file size). Reads only the first 8 bytes.
pub fn unpacked_size(head: &[u8]) -> Option<usize> {
    match head.first()? {
        0x10 | 0x11 => lz_header(head).map(|(size, _)| size),
        _ => None,
    }
}

/// Checks `bytes` (a costume file as the game loads it) with the global limits (any fighter's).
pub fn check_costume(bytes: &[u8]) -> Result<Costume, Refusal> {
    check_costume_within(bytes, MAX_UNPACKED)
}

/// Checks `bytes`, a costume of the fighter with Masquerade cosmetic id `cosmetic`, with that
/// fighter's unpacked limit ([`max_unpacked`]); a costume of an id that is no fighter is refused.
pub fn check_costume_for(bytes: &[u8], cosmetic: u8) -> Result<Costume, Refusal> {
    let max = max_unpacked(cosmetic).ok_or_else(|| bad(format!("{cosmetic} is not a fighter")))?;
    check_costume_within(bytes, max)
}

/// [`check_costume`] with a lower unpacked limit. `max_unpacked` above [`MAX_UNPACKED`] counts as
/// [`MAX_UNPACKED`].
pub fn check_costume_within(bytes: &[u8], max_unpacked: usize) -> Result<Costume, Refusal> {
    let max_unpacked = max_unpacked.min(MAX_UNPACKED);
    if bytes.len() > MAX_STORED {
        return Err(Refusal::TooLarge(bytes.len()));
    }
    let compressed = matches!(bytes.first(), Some(0x10 | 0x11));
    let inflated;
    let arc: &[u8] = if compressed {
        inflated = inflate(bytes, max_unpacked)?;
        &inflated
    } else {
        if bytes.len() > max_unpacked {
            return Err(Refusal::UnpackedTooLarge(bytes.len()));
        }
        bytes
    };
    Ok(Costume { stored: bytes.len(), compressed, ..check_unpacked(arc)? })
}

/// The checks of an unpacked costume (an ARC) alone, whatever its sizes: for a caller that has its own
/// limits and would pack it only to have it unpacked here.
pub fn check_unpacked(arc: &[u8]) -> Result<Costume, Refusal> {
    let (models, misc) = check_arc(arc)?;
    if models.is_empty() {
        return Err(Refusal::NoModel);
    }
    Ok(Costume { stored: arc.len(), unpacked: arc.len(), compressed: false, models, misc })
}

/// A skin's skeletons against the stock costume's it stands in for: as many models, in order, each
/// with exactly the same skeleton, and the same misc data entries. Err names the first difference.
pub fn same_skeletons(skin: &Costume, stock: &Costume) -> Result<(), String> {
    if skin.models.len() != stock.models.len() {
        return Err(format!("{} models where the stock costume has {}", skin.models.len(), stock.models.len()));
    }
    for (i, (a, b)) in skin.models.iter().zip(&stock.models).enumerate() {
        if a.bones != b.bones {
            return Err(format!("model {} ({}) has {} bones, the stock costume's {}", i + 1, a.name, a.bones, b.bones));
        }
        if a.skeleton != b.skeleton {
            let bone = first_different_bone(&a.skeleton, &b.skeleton);
            return Err(format!("model {} ({}): bone {} differs from the stock costume's", i + 1, a.name, bone));
        }
    }
    if skin.misc != stock.misc {
        return Err("its misc data is not the stock costume's".into());
    }
    Ok(())
}

/// The name of the first bone whose canonical record differs (records start with the name).
fn first_different_bone(a: &[u8], b: &[u8]) -> String {
    let (ra, rb) = (bone_records(a), bone_records(b));
    for (x, y) in ra.iter().zip(&rb) {
        if x != y {
            let name_end = x.iter().position(|&c| c == 0).unwrap_or(x.len());
            return String::from_utf8_lossy(&x[..name_end]).into_owned();
        }
    }
    "?".into()
}

/// Splits canonical skeleton bytes into per-bone records (name, 0, then the fixed part).
fn bone_records(s: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < s.len() {
        let Some(nul) = s[pos..].iter().position(|&c| c == 0) else { break };
        let end = (pos + nul + 1 + BONE_FIXED).min(s.len());
        out.push(&s[pos..end]);
        pos = end;
    }
    out
}

// ---------------------------------------------------------------------------------------------
// LZ77

fn lz_header(src: &[u8]) -> Option<(usize, usize)> {
    if src.len() < 4 {
        return None;
    }
    let size = src[1] as usize | (src[2] as usize) << 8 | (src[3] as usize) << 16;
    if size != 0 {
        return Some((size, 4));
    }
    let b = src.get(4..8)?;
    Some((u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize, 8))
}

/// Inflates an LZ77 (0x10) or LZ77 extended (0x11) stream into at most `max` bytes.
pub fn inflate(src: &[u8], max: usize) -> Result<Vec<u8>, Refusal> {
    let kind = *src.first().ok_or(Refusal::Compression("empty"))?;
    if kind != 0x10 && kind != 0x11 {
        return Err(Refusal::Compression("not LZ77"));
    }
    let (size, mut s) = lz_header(src).ok_or(Refusal::Compression("short header"))?;
    if size == 0 {
        return Err(Refusal::Compression("nothing in it"));
    }
    if size > max {
        return Err(Refusal::UnpackedTooLarge(size));
    }
    let eof = Refusal::Compression("the stream ends early");
    let mut out: Vec<u8> = Vec::with_capacity(size);
    while out.len() < size {
        let flags = *src.get(s).ok_or(eof.clone())?;
        s += 1;
        for bit in (0..8).rev() {
            if out.len() >= size {
                break;
            }
            if flags & (1 << bit) == 0 {
                out.push(*src.get(s).ok_or(eof.clone())?);
                s += 1;
                continue;
            }
            let at = |i: usize| src.get(i).copied().ok_or(Refusal::Compression("the stream ends early"));
            let b0 = at(s)? as usize;
            let (len, disp) = if kind == 0x10 {
                let b1 = at(s + 1)? as usize;
                s += 2;
                ((b0 >> 4) + 3, ((b0 & 0xF) << 8 | b1) + 1)
            } else {
                match b0 >> 4 {
                    0 => {
                        let (b1, b2) = (at(s + 1)? as usize, at(s + 2)? as usize);
                        s += 3;
                        ((((b0 & 0xF) << 4) | (b1 >> 4)) + 0x11, (((b1 & 0xF) << 8) | b2) + 1)
                    }
                    1 => {
                        let (b1, b2, b3) = (at(s + 1)? as usize, at(s + 2)? as usize, at(s + 3)? as usize);
                        s += 4;
                        ((((b0 & 0xF) << 12) | (b1 << 4) | (b2 >> 4)) + 0x111, (((b2 & 0xF) << 8) | b3) + 1)
                    }
                    _ => {
                        let b1 = at(s + 1)? as usize;
                        s += 2;
                        ((b0 >> 4) + 1, (((b0 & 0xF) << 8) | b1) + 1)
                    }
                }
            };
            if disp > out.len() {
                return Err(Refusal::Compression("a copy reaches before the start"));
            }
            if out.len() + len > size {
                return Err(Refusal::Compression("a copy runs past the end"));
            }
            let from = out.len() - disp;
            for i in 0..len {
                let c = out[from + i];
                out.push(c);
            }
        }
    }
    if src.len() - s.min(src.len()) > MAX_LZ_TRAILING {
        return Err(Refusal::Compression("bytes after the stream's end"));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Readers

fn bad(why: impl Into<String>) -> Refusal {
    Refusal::Malformed(why.into())
}

fn u16_at(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(off..off.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(off..off.checked_add(4)?)?.try_into().ok()?))
}

fn i32_at(b: &[u8], off: usize) -> Option<i32> {
    u32_at(b, off).map(|v| v as i32)
}

/// `base + rel` as an index of a buffer of `len` bytes, when inside it.
fn rel(base: usize, rel: i32, len: usize) -> Option<usize> {
    let at = base as i64 + rel as i64;
    (at >= 0 && (at as usize) < len).then_some(at as usize)
}

/// A NUL-terminated name at `off`, at most [`MAX_NAME`] bytes, inside `b`.
fn name_at(b: &[u8], off: usize) -> Option<&[u8]> {
    let rest = b.get(off..)?;
    let end = rest.iter().take(MAX_NAME + 1).position(|&c| c == 0)?;
    Some(&rest[..end])
}

// ---------------------------------------------------------------------------------------------
// ARC

/// Misc data entries: (entry index, bytes).
type Misc = Vec<(usize, Vec<u8>)>;

fn check_arc(arc: &[u8]) -> Result<(Vec<Model>, Misc), Refusal> {
    if arc.len() < 0x40 || &arc[..4] != b"ARC\0" {
        return Err(Refusal::NotArc);
    }
    let count = u16_at(arc, 6).unwrap_or(0) as usize;
    if count == 0 || count > MAX_ENTRIES {
        return Err(bad(format!("the archive has {count} entries")));
    }
    let mut models = Vec::new();
    let mut misc = Vec::new();
    let mut off = 0x40usize;
    for i in 0..count {
        let head = arc.get(off..off + 0x20).ok_or_else(|| bad(format!("entry {i}'s header is outside the file")))?;
        let kind = i16::from_be_bytes([head[0], head[1]]);
        let size = i32::from_be_bytes([head[4], head[5], head[6], head[7]]);
        let start = off + 0x20;
        if size < 0 || start + size as usize > arc.len() {
            return Err(bad(format!("entry {i}'s data is outside the file")));
        }
        let data = &arc[start..start + size as usize];
        if data.is_empty() {
            // (empty entries: stock costumes have them)
        } else if data.starts_with(b"bres") {
            check_brres(data, i, &mut models).map_err(|e| bad(format!("entry {i}: {e}")))?;
        } else if kind == 1 && data.len() <= MAX_MISC {
            misc.push((i, data.to_vec()));
        } else {
            return Err(bad(format!("entry {i} is neither a BRRES nor small misc data")));
        }
        off = (start + size as usize + 0x1F) & !0x1F;
    }
    Ok((models, misc))
}

// ---------------------------------------------------------------------------------------------
// BRRES

/// A resource group at `g` inside `b`: its entries' (name offset, data offset), absolute, the
/// root entry left out. Every name is checked inside `names` (the whole BRRES) and every data
/// offset inside `b`.
fn group(b: &[u8], g: usize, names: (&[u8], usize)) -> Result<Vec<(String, usize)>, String> {
    let len = u32_at(b, g).ok_or("a group's header is outside")? as usize;
    let count = i32_at(b, g + 4).ok_or("a group's header is outside")?;
    if !(0..=4096).contains(&count) {
        return Err(format!("a group of {count} entries"));
    }
    let count = count as usize;
    let end = g + 8 + (count + 1) * 16;
    if end > b.len() || len < 8 + (count + 1) * 16 || g + len > b.len() {
        return Err("a group runs outside".into());
    }
    let (brres, base) = names;
    let mut out = Vec::with_capacity(count);
    for k in 1..=count {
        let e = g + 8 + k * 16;
        let name_off = i32_at(b, e + 8).unwrap_or(0);
        let data_off = i32_at(b, e + 12).unwrap_or(0);
        let name_at_brres = rel(base + g, name_off, brres.len()).ok_or("a name is outside")?;
        let name = name_at(brres, name_at_brres).ok_or("a name is outside or too long")?;
        let data = rel(g, data_off, b.len()).ok_or("an entry's data is outside")?;
        out.push((String::from_utf8_lossy(name).into_owned(), data));
    }
    Ok(out)
}

fn check_brres(b: &[u8], entry: usize, models: &mut Vec<Model>) -> Result<(), String> {
    if b.len() < 0x10 || u16_at(b, 4) != Some(0xFEFF) {
        return Err("not a big-endian BRRES".into());
    }
    let len = u32_at(b, 8).unwrap_or(0) as usize;
    if len > b.len() || len < 0x10 {
        return Err("the BRRES's size is wrong".into());
    }
    let b = &b[..len];
    let root = u16_at(b, 0x0C).unwrap_or(0) as usize;
    if b.get(root..root + 4) != Some(b"root".as_slice()) {
        return Err("no root section".into());
    }
    let root_len = u32_at(b, root + 4).unwrap_or(0) as usize;
    if root + root_len > b.len() {
        return Err("the root section runs outside".into());
    }
    for (folder, at) in group(b, root + 8, (b, 0))? {
        for (name, f) in group(b, at, (b, 0)).map_err(|e| format!("{folder}: {e}"))? {
            let tag: [u8; 4] = b.get(f..f + 4).and_then(|t| t.try_into().ok()).ok_or("a sub-file is outside")?;
            if !KINDS.iter().any(|k| **k == tag) {
                return Err(format!("{folder}/{name}: a {} is not costume data", String::from_utf8_lossy(&tag)));
            }
            let size = u32_at(b, f + 4).unwrap_or(0) as usize;
            if size < 0x10 || f + size > b.len() {
                return Err(format!("{folder}/{name}: its size runs outside"));
            }
            if i32_at(b, f + 0x0C).map(|o| o as i64) != Some(-(f as i64)) {
                return Err(format!("{folder}/{name}: its offset to the BRRES is wrong"));
            }
            let sub = &b[f..f + size];
            let r = match &tag {
                b"MDL0" => check_mdl0(sub, (b, f)).map(|(bones, skeleton)| {
                    models.push(Model { entry, name: name.clone(), bones, skeleton });
                }),
                b"TEX0" => check_tex0(sub),
                b"PLT0" => check_plt0(sub),
                _ => Ok(()),
            };
            r.map_err(|e| format!("{folder}/{name}: {e}"))?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Textures

/// GX texture formats: (block width, block height, bits per pixel).
fn gx_format(format: u32) -> Option<(usize, usize, usize)> {
    Some(match format {
        0 => (8, 8, 4),    // I4
        1 => (8, 4, 8),    // I8
        2 => (8, 4, 8),    // IA4
        3 => (4, 4, 16),   // IA8
        4 => (4, 4, 16),   // RGB565
        5 => (4, 4, 16),   // RGB5A3
        6 => (4, 4, 32),   // RGBA8
        8 => (8, 8, 4),    // C4
        9 => (8, 4, 8),    // C8
        0xA => (4, 4, 16), // C14X2
        0xE => (8, 8, 4),  // CMPR
        _ => return None,
    })
}

fn image_size(format: u32, width: usize, height: usize, levels: usize) -> Option<usize> {
    let (bw, bh, bpp) = gx_format(format)?;
    let (mut w, mut h, mut total) = (width, height, 0usize);
    for _ in 0..levels.max(1) {
        let bytes = w.div_ceil(bw) * bw * h.div_ceil(bh) * bh * bpp / 8;
        total = total.checked_add(bytes)?;
        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }
    Some(total)
}

fn check_tex0(t: &[u8]) -> Result<(), String> {
    let data = i32_at(t, 0x10).ok_or("short header")?;
    let width = u16_at(t, 0x1C).ok_or("short header")? as usize;
    let height = u16_at(t, 0x1E).ok_or("short header")? as usize;
    let format = u32_at(t, 0x20).ok_or("short header")?;
    let levels = u32_at(t, 0x24).ok_or("short header")? as usize;
    if width == 0 || height == 0 || width > 1024 || height > 1024 || levels > 11 {
        return Err(format!("a texture of {width}x{height} with {levels} levels"));
    }
    let size = image_size(format, width, height, levels).ok_or(format!("texture format {format}"))?;
    let start = usize::try_from(data).map_err(|_| "its data is outside")?;
    if start < 0x30 || start + size > t.len() {
        return Err("its pixels run outside".into());
    }
    Ok(())
}

fn check_plt0(p: &[u8]) -> Result<(), String> {
    let data = i32_at(p, 0x10).ok_or("short header")?;
    let format = u32_at(p, 0x18).ok_or("short header")?;
    let count = u16_at(p, 0x1C).ok_or("short header")? as usize;
    if format > 2 || count == 0 || count > 16384 {
        return Err(format!("a palette of {count} entries in format {format}"));
    }
    let start = usize::try_from(data).map_err(|_| "its data is outside")?;
    if start < 0x20 || start + count * 2 > p.len() {
        return Err("its entries run outside".into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// MDL0

/// Each bone's canonical record after its name: parent index (i32), transform flags (u32),
/// billboard mode (u32), scale/rotation/translation (0x24) and both matrices (0x60).
const BONE_FIXED: usize = 4 + 4 + 4 + 0x24 + 0x60;
/// Bone flags that change how it transforms (the higher ones follow the mesh: visible, has geometry,
/// has a billboard parent).
const BONE_TRANSFORM_FLAGS: u32 = 0xFF;

/// Checks a model; its bone count and canonical skeleton.
fn check_mdl0(m: &[u8], brres: (&[u8], usize)) -> Result<(usize, Vec<u8>), String> {
    let version = u32_at(m, 8).unwrap_or(0);
    if version != 9 {
        return Err(format!("model version {version} (costumes are version 9)"));
    }
    let mut bones = Vec::new();
    for section in 0..MDL0_SECTIONS {
        let off = i32_at(m, 0x10 + section * 4).ok_or("short header")?;
        if off == 0 {
            continue;
        }
        let g = usize::try_from(off).ok().filter(|&g| g < m.len()).ok_or("a section is outside")?;
        let entries = group(m, g, brres).map_err(|e| format!("section {section}: {e}"))?;
        for (name, at) in &entries {
            match section {
                // Definitions: byte code (bounds only).
                0 => {}
                // Textures and palettes: lists of (material, reference) offsets.
                9 | 10 => {
                    let count = u32_at(m, *at).ok_or("a texture list is outside")? as usize;
                    if count > 4096 || at + 4 + count * 8 > m.len() {
                        return Err(format!("texture list {name} runs outside"));
                    }
                }
                // Bones, vertices, normals, colours, UVs, materials, shaders, objects: a block
                // with its size and its offset back to the model.
                _ => {
                    let size = u32_at(m, *at).ok_or("a block is outside")? as usize;
                    if size < 8 || at + size > m.len() {
                        return Err(format!("section {section}'s {name} runs outside"));
                    }
                    if i32_at(m, at + 4).map(|o| o as i64) != Some(-(*at as i64)) {
                        return Err(format!("section {section}'s {name}: its offset to the model is wrong"));
                    }
                }
            }
        }
        if section == 1 {
            bones = entries;
        }
    }
    if bones.is_empty() {
        return Err("a model without bones".into());
    }
    if bones.len() > MAX_BONES {
        return Err(format!("{} bones", bones.len()));
    }
    skeleton(m, &bones, brres)
}

fn skeleton(m: &[u8], bones: &[(String, usize)], brres: (&[u8], usize)) -> Result<(usize, Vec<u8>), String> {
    let n = bones.len();
    // index -> (bone offset, its name)
    let mut by_index: Vec<Option<(usize, &[u8])>> = vec![None; n];
    for (_, at) in bones {
        if at + BONE_SIZE > m.len() || (u32_at(m, *at).unwrap_or(0) as usize) < BONE_SIZE {
            return Err("a bone is outside".into());
        }
        let index = i32_at(m, at + 0x0C).unwrap_or(-1);
        let slot = usize::try_from(index).ok().filter(|&i| i < n).ok_or(format!("bone number {index}"))?;
        if by_index[slot].is_some() {
            return Err(format!("two bones numbered {index}"));
        }
        let (brres_buf, mdl0_at) = brres;
        let name_rel = i32_at(m, at + 8).unwrap_or(0);
        let name_off = rel(mdl0_at + at, name_rel, brres_buf.len()).ok_or("a bone's name is outside")?;
        let name = name_at(brres_buf, name_off).ok_or("a bone's name is outside or too long")?;
        by_index[slot] = Some((*at, name));
    }
    let offsets: Vec<usize> = by_index.iter().map(|b| b.map(|(o, _)| o).unwrap_or(usize::MAX)).collect();
    let mut parents = vec![-1i32; n];
    for (i, b) in by_index.iter().enumerate() {
        let (at, _) = b.ok_or("bones are not numbered 0 on")?;
        let p = i32_at(m, at + 0x5C).unwrap_or(0);
        if p != 0 {
            let target = rel(at, p, m.len()).ok_or("a bone's parent is outside")?;
            let parent = offsets.iter().position(|&o| o == target).ok_or("a bone's parent is not a bone")?;
            parents[i] = parent as i32;
        }
    }
    // No loops: following parents from any bone ends at a root within n steps.
    for start in 0..n {
        let (mut at, mut steps) = (start as i32, 0);
        while at >= 0 {
            steps += 1;
            if steps > n {
                return Err("the bones' parents loop".into());
            }
            at = parents[at as usize];
        }
    }
    let mut out = Vec::with_capacity(n * (16 + BONE_FIXED));
    for (i, b) in by_index.iter().enumerate() {
        let (at, name) = b.expect("checked above");
        out.extend_from_slice(name);
        out.push(0);
        out.extend_from_slice(&parents[i].to_be_bytes());
        out.extend_from_slice(&(u32_at(m, at + 0x14).unwrap_or(0) & BONE_TRANSFORM_FLAGS).to_be_bytes());
        out.extend_from_slice(&u32_at(m, at + 0x18).unwrap_or(0).to_be_bytes());
        out.extend_from_slice(&m[at + 0x20..at + 0x44]);
        out.extend_from_slice(&m[at + 0x70..at + 0xD0]);
    }
    Ok((n, out))
}

#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
#[cfg(test)]
mod tests;
