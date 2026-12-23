//! Checks a costume file, a player's skin, before the game loads it (docs/design/skins-library.md
//! §10).
//!
//! A costume is `Fit<Name><NN>.pac`: an ARC archive of BRRES files (models, textures, animations),
//! as Project+ ships it LZ77-compressed (type 0x11) or plain. What is checked:
//!
//! - sizes, from what the game's memory holds (docs/design/skins-library.md §11): the file as stored
//!   at most [`MAX_STORED`] (it is copied whole into the Network heap to be unpacked), unpacked and
//!   with its models built at most [`max_memory`] of its fighter (the room beside the fighter's own
//!   files in its port's fighter resource heap; over it the fighter is not drawn, and online the
//!   game goes another way than on the other machines);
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
//! parents, transform flags, billboard mode and scale/rotation/translation, so a
//! check can require a skin to have exactly the stock skeleton of the costume it stands in for, and with
//! it the same scaling rule ([`Model::scaling_rule`]) and an order of placing the bones that says the same
//! as they do ([`Model::order`]).
//! Mesh, materials and textures may differ, and so may what of a bone's record follows the mesh: its
//! bounding box, visibility bits and bind matrices (blended vertices are drawn by them; the bones
//! themselves are placed by their values and the animations).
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
/// The most a costume of each fighter (Masquerade cosmetic id) may take of its port's fighter resource
/// heap ([`Costume::memory`]): 0x553400 bytes shared with the fighter's resident files (moveset, motions,
/// effects). Measured in P+ 3.2.1 matches of four (harness tests/test_skin_memory.py): the room is what
/// costume 0 takes plus the heap's free block with it loaded, the least seen (items on or off; the
/// results screen keeps the match's heaps). The limit is the room less 16 KiB, and never less than the
/// fighter's largest stock costume takes (which P+ itself loads; Sonic's leaves 22 KB). Kirby's room
/// depends on the other fighters (what Kirby copies), so there it is less 64 KiB.
const FIGHTER_MEMORY: [usize; 43] = [
    2_261_152, //  0 mario: room 2_277_560, largest stock 1_092_376
    1_992_064, //  1 donkey: room 2_008_472, largest stock 1_533_384
    2_303_488, //  2 link: room 2_319_872, largest stock 1_313_952
    2_237_728, //  3 samus: room 2_254_120, largest stock 1_885_496
    2_537_504, //  4 szerosuit: room 2_553_888, largest stock 1_406_784
    2_555_488, //  5 yoshi: room 2_571_896, largest stock 1_181_296
    787_616, //  6 kirby: room 853_176, largest stock 745_424
    1_661_920, //  7 fox: room 1_678_304, largest stock 1_617_280
    1_870_400, //  8 pikachu: room 1_886_800, largest stock 1_000_168
    2_529_920, //  9 luigi: room 2_546_312, largest stock 1_300_648
    1_865_408, // 10 captain: room 1_881_808, largest stock 1_546_768
    1_777_664, // 11 ness: room 1_794_064, largest stock 1_411_216
    2_121_696, // 12 koopa: room 2_138_080, largest stock 993_696
    1_253_216, // 13 peach: room 1_269_608, largest stock 1_192_824
    1_296_768, // 14 zelda: room 1_313_168, largest stock 951_440
    2_441_696, // 15 sheik: room 2_458_080, largest stock 1_526_368
    2_839_936, // 16 popo: room 2_856_320, largest stock 1_369_072
    2_220_576, // 17 marth: room 2_236_984, largest stock 1_366_992
    3_690_144, // 18 gamewatch: room 3_706_544, largest stock 1_947_528
    2_242_944, // 19 falco: room 2_259_352, largest stock 1_534_712
    1_321_184, // 20 ganon: room 1_337_592, largest stock 1_258_784
    1_416_544, // 21 wario: room 1_430_744, largest stock 1_416_544
    2_341_280, // 22 metaknight: room 2_357_688, largest stock 1_426_488
    1_759_648, // 23 pit: room 1_776_056, largest stock 1_420_344
    2_654_688, // 24 pikmin: room 2_671_080, largest stock 1_860_152
    1_393_664, // 25 lucas: room 1_410_056, largest stock 1_238_216
    1_638_400, // 26 diddy: room 1_654_800, largest stock 1_014_192
    0, // 27 Pokémon Trainer: none in Project+
    2_093_216, // 28 pokelizardon: room 2_109_608, largest stock 862_640
    1_994_368, // 29 pokezenigame: room 2_010_776, largest stock 837_792
    2_500_256, // 30 pokefushigisou: room 2_516_640, largest stock 861_888
    1_642_816, // 31 dedede: room 1_659_200, largest stock 1_312_192
    1_888_256, // 32 lucario: room 1_904_656, largest stock 1_882_704
    2_532_256, // 33 ike: room 2_548_656, largest stock 1_823_208
    3_171_904, // 34 robot: room 3_188_304, largest stock 1_654_688
    2_782_976, // 35 purin: room 2_799_360, largest stock 716_512
    1_645_664, // 36 toonlink: room 1_662_056, largest stock 1_149_592
    1_939_712, // 37 wolf: room 1_956_112, largest stock 1_731_920
    1_365_568, // 38 snake: room 1_381_960, largest stock 1_144_584
    1_226_304, // 39 sonic: room 1_242_688, largest stock 1_220_304
    2_029_440, // 40 mewtwo: room 2_045_832, largest stock 1_292_176
    1_594_240, // 41 roy: room 1_610_632, largest stock 1_276_200
    1_577_888, // 42 knuckles: room 1_594_296, largest stock 1_275_072
];
/// The most any costume may take ([`FIGHTER_MEMORY`]'s largest), the bound of [`check_costume`] when the
/// fighter isn't known.
pub const MAX_MEMORY: usize = {
    let mut max = 0;
    let mut i = 0;
    while i < FIGHTER_MEMORY.len() {
        if FIGHTER_MEMORY[i] > max {
            max = FIGHTER_MEMORY[i];
        }
        i += 1;
    }
    max
};

/// The most a costume of the fighter with Masquerade cosmetic id `cosmetic` may take of its memory
/// ([`Costume::memory`]); None for an id that is no fighter.
pub fn max_memory(cosmetic: u8) -> Option<usize> {
    FIGHTER_MEMORY.get(usize::from(cosmetic)).copied().filter(|&n| n > 0)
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
/// Where such a model's info block is: after the header, the sections' offsets and its name.
pub const MDL0_INFO: usize = 0x10 + MDL0_SECTIONS * 4 + 4;
const BONE_SIZE: usize = 0xD0;

/// Why a file is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The stored file is larger than [`MAX_STORED`] (its size).
    TooLarge(usize),
    /// Unpacked larger than [`MAX_MEMORY`] or than the caller's limit (its unpacked size).
    UnpackedTooLarge(usize),
    /// Unpacked it would fit, but not with its models built ([`Costume::memory`]).
    ModelTooLarge(usize),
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
            Refusal::ModelTooLarge(n) => write!(f, "the costume takes {n} bytes with its model built, more than allowed"),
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
    /// How a bone's scale reaches its children (0 as it is, 1 Softimage's, 2 Maya's): with animations
    /// that scale bones, another rule puts the bones elsewhere.
    pub scaling_rule: u32,
    /// The order the game places the bones in (NodeTree) says what their records say; else how not. (Not
    /// looked at for a shadow.)
    pub order: Result<(), String>,
    /// Bytes the game takes to build it ([`built_size`]).
    pub built: usize,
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
    /// Bytes it takes of the fighter's heap in a match: the unpacked file and its built models (the
    /// shadows' are built elsewhere).
    pub fn memory(&self) -> usize {
        self.unpacked + self.models.iter().filter(|m| !is_shadow(&m.name)).map(|m| m.built).sum::<usize>()
    }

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

/// A shadow's model, by its name ("FitMarioShd", "WpnFoxBlasterShd").
pub fn is_shadow(model: &str) -> bool {
    model.contains("Shd")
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
    check_costume_within(bytes, MAX_MEMORY)
}

/// Checks `bytes`, a costume of the fighter with Masquerade cosmetic id `cosmetic`, with that
/// fighter's limit ([`max_memory`]); a costume of an id that is no fighter is refused.
pub fn check_costume_for(bytes: &[u8], cosmetic: u8) -> Result<Costume, Refusal> {
    let max = max_memory(cosmetic).ok_or_else(|| bad(format!("{cosmetic} is not a fighter")))?;
    check_costume_within(bytes, max)
}

/// [`check_costume`] with a lower limit of what it may take ([`Costume::memory`]). `max` above
/// [`MAX_MEMORY`] counts as [`MAX_MEMORY`].
pub fn check_costume_within(bytes: &[u8], max: usize) -> Result<Costume, Refusal> {
    let max = max.min(MAX_MEMORY);
    if bytes.len() > MAX_STORED {
        return Err(Refusal::TooLarge(bytes.len()));
    }
    let compressed = matches!(bytes.first(), Some(0x10 | 0x11));
    let inflated;
    let arc: &[u8] = if compressed {
        inflated = inflate(bytes, max)?;
        &inflated
    } else {
        if bytes.len() > max {
            return Err(Refusal::UnpackedTooLarge(bytes.len()));
        }
        bytes
    };
    let costume = Costume { stored: bytes.len(), compressed, ..check_unpacked(arc)? };
    match costume.memory() {
        n if n > max => Err(Refusal::ModelTooLarge(n)),
        _ => Ok(costume),
    }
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
        if let Err(e) = &a.order {
            return Err(format!("model {} ({}): {e}", i + 1, a.name));
        }
        if a.scaling_rule != b.scaling_rule {
            return Err(format!("model {} ({}) scales its bones by rule {}, the stock costume's by {}", i + 1, a.name, a.scaling_rule, b.scaling_rule));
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
                b"MDL0" => check_mdl0(sub, (b, f), is_shadow(&name)).map(|m| models.push(Model { entry, name: name.clone(), ..m })),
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
/// billboard mode (u32) and scale/rotation/translation (0x24).
const BONE_FIXED: usize = 4 + 4 + 4 + 0x24;
/// Bone flags that change how it transforms (the higher ones follow the mesh: visible, has geometry,
/// has a billboard parent).
const BONE_TRANSFORM_FLAGS: u32 = 0xFF;

/// Checks a model; what is kept of it (its entry and name are the caller's to fill in).
fn check_mdl0(m: &[u8], brres: (&[u8], usize), shadow: bool) -> Result<Model, String> {
    let version = u32_at(m, 8).unwrap_or(0);
    if version != 9 {
        return Err(format!("model version {version} (costumes are version 9)"));
    }
    let (mut bones, mut tree) = (Vec::new(), None);
    let mut lists: [Vec<usize>; MDL0_SECTIONS] = Default::default();
    for (section, list) in lists.iter_mut().enumerate() {
        let off = i32_at(m, 0x10 + section * 4).ok_or("short header")?;
        if off == 0 {
            continue;
        }
        let g = usize::try_from(off).ok().filter(|&g| g < m.len()).ok_or("a section is outside")?;
        let entries = group(m, g, brres).map_err(|e| format!("section {section}: {e}"))?;
        for (name, at) in &entries {
            match section {
                // Definitions: byte code (bounds only, but for the bones' order).
                0 if name == "NodeTree" => tree = Some(*at),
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
        *list = entries.iter().map(|e| e.1).collect();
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
    let bones = bones_by_number(m, &bones, brres)?;
    // (Two of Peach's stock shadows have an order that isn't their bones': nothing but the picture goes
    // by a shadow's.)
    let order = if shadow { Ok(()) } else { tree.ok_or("no order to place its bones in".into()).and_then(|at| check_tree(m, at, &bones)) };
    let scaling_rule = u32_at(m, MDL0_INFO + 8).filter(|&r| r <= 2).ok_or("its scaling rule")?;
    Ok(Model { entry: 0, name: String::new(), bones: bones.len(), skeleton: skeleton(m, &bones), scaling_rule, order, built: built_size(m, &lists)? })
}

/// What the game takes of the fighter's heap to build a model, beside the file: a copy of every
/// vertex, normal and colour list the objects use, each matrix twice (in the world and as seen) with what the
/// normals and environment maps need of it, and a copy of each material. Measured in matches of four
/// with 34 skins of Sonic, Mario, Marth and Link (docs/design/skins-library.md §11.1): never over
/// this, and at most 1 KiB under.
fn built_size(m: &[u8], lists: &[Vec<usize>; MDL0_SECTIONS]) -> Result<usize, String> {
    const PER_MATRIX: usize = 136;
    const PER_MATRIX_MAPPED: usize = 48;
    const PER_MATERIAL: usize = 1200;
    const MORE: usize = 1024;
    let matrices = u32_at(m, MDL0_INFO + 0x1C).filter(|&n| n <= 0x1_0000).ok_or("its number of matrices")? as usize;
    let mapped = m.get(MDL0_INFO + 0x21).is_some_and(|&f| f != 0);
    let mut size = MORE + matrices * (PER_MATRIX + if mapped { PER_MATRIX_MAPPED } else { 0 }) + lists[6].len() * PER_MATERIAL;
    // Positions, normals, two colours: where an object names the list, and the section it is in.
    for (section, fields) in [(2, &[0x48][..]), (3, &[0x4A]), (4, &[0x4C, 0x4E])] {
        for &list in &lists[section] {
            let id = u32_at(m, list + 0x10).ok_or("a list is outside")?;
            if lists[8].iter().any(|o| fields.iter().any(|f| u16_at(m, o + f).map(u32::from) == Some(id))) {
                size += u32_at(m, list).unwrap_or(0) as usize;
            }
        }
    }
    Ok(size)
}

/// The bones' order (byte code): the game places each bone at its turn, from the matrix of the parent
/// this list gives it, which must be the one its record has. Every bone has one turn, after its
/// parent's.
fn check_tree(m: &[u8], mut at: usize, bones: &[Bone]) -> Result<(), String> {
    let mut placed = vec![false; bones.len()];
    loop {
        match *m.get(at).ok_or("the bones' order runs outside")? {
            0 => at += 1,
            1 => break,
            2 => {
                let (bone, from) = u16_at(m, at + 1).zip(u16_at(m, at + 3)).ok_or("the bones' order runs outside")?;
                let b = bones.get(usize::from(bone)).ok_or(format!("the bones' order has a bone {bone}"))?;
                if std::mem::replace(&mut placed[usize::from(bone)], true) {
                    return Err(format!("the bones' order has bone {bone} twice"));
                }
                // (A root has no parent to be placed from.)
                if let Ok(p) = usize::try_from(b.parent) {
                    if bones[p].matrix != i32::from(from) || !placed[p] {
                        return Err(format!("the bones' order places bone {bone} from another than its parent"));
                    }
                }
                at += 5;
            }
            c => return Err(format!("the bones' order has a command {c}")),
        }
    }
    match placed.iter().position(|p| !p) {
        Some(i) => Err(format!("the bones' order leaves out bone {i}")),
        None => Ok(()),
    }
}

/// A bone's record.
struct Bone<'a> {
    at: usize,
    name: &'a [u8],
    parent: i32,
    /// The number of its matrix, which the mesh and its children go by.
    matrix: i32,
}

fn bones_by_number<'a>(m: &[u8], bones: &[(String, usize)], brres: (&'a [u8], usize)) -> Result<Vec<Bone<'a>>, String> {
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
    let mut matrices: Vec<i32> = offsets.iter().map(|at| i32_at(m, at + 0x10).unwrap_or(-1)).collect();
    let out = by_index.iter().zip(&parents).zip(&matrices).filter_map(|((b, &parent), &matrix)| b.map(|(at, name)| Bone { at, name, parent, matrix })).collect();
    matrices.sort_unstable();
    if matrices.first().is_none_or(|&i| i < 0) || matrices.windows(2).any(|w| w[0] == w[1]) {
        return Err("two bones with one matrix".into());
    }
    Ok(out)
}

/// The canonical bytes of a model's bones (the crate's doc).
fn skeleton(m: &[u8], bones: &[Bone]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bones.len() * (16 + BONE_FIXED));
    for b in bones {
        let at = b.at;
        out.extend_from_slice(b.name);
        out.push(0);
        out.extend_from_slice(&b.parent.to_be_bytes());
        out.extend_from_slice(&(u32_at(m, at + 0x14).unwrap_or(0) & BONE_TRANSFORM_FLAGS).to_be_bytes());
        out.extend_from_slice(&u32_at(m, at + 0x18).unwrap_or(0).to_be_bytes());
        out.extend_from_slice(&m[at + 0x20..at + 0x44]);
    }
    out
}

#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
#[cfg(test)]
mod tests;
