//! A costume file (`Fit<Name><NN>.pac`): its models, textures and colour animations.

use crate::bytes::{is_packed, unpack, Bytes};
use crate::model::Model;
use crate::pose::Actor;
use crate::texture::Textures;

/// How deep archives lie in each other.
const MAX_DEPTH: u32 = 4;
const MAX_MODELS: usize = 64;

/// The first colour a colour animation can have for the mixer's registers.
const FIRST_REGISTER: i64 = 4;

pub struct Costume<'a> {
    pub textures: Textures<'a>,
    pub models: Vec<Model<'a>>,
    /// Colour animations whose frames are costume numbers.
    tracks: Vec<(Bytes<'a>, i64)>,
}

/// The BRRESes of a costume file, unpacked.
pub fn resources(pac: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    find_resources(pac, 0, &mut out);
    out
}

fn find_resources(data: &[u8], depth: u32, out: &mut Vec<Vec<u8>>) {
    let b = Bytes(data);
    if depth > MAX_DEPTH || data.len() < 32 {
        return;
    }
    if is_packed(data) {
        find_resources(&unpack(data), depth + 1, out);
    } else if b.has_tag(0, b"bres") {
        out.push(data.to_vec());
    } else if b.has_tag(0, b"ARC\0") {
        let mut at = 0x40;
        for _ in 0..b.u16(6) {
            let Ok(size) = usize::try_from(b.i32(at as i64 + 4)) else { return };
            // (The last one can end a few bytes early.)
            let Some(rest) = data.get(at + 32..) else { return };
            find_resources(&rest[..size.min(rest.len())], depth + 1, out);
            at += 32 + size.next_multiple_of(32);
        }
    }
}

/// The name in the file's own header.
pub fn own_name(pac: &[u8]) -> String {
    let unpacked = if is_packed(pac) { unpack(pac) } else { Vec::new() };
    let b = Bytes(if unpacked.is_empty() { pac } else { &unpacked });
    if b.has_tag(0, b"ARC\0") { String::from_utf8_lossy(b.text(0x10)).into_owned() } else { String::new() }
}

impl<'a> Costume<'a> {
    pub fn read(resources: &'a [Vec<u8>]) -> Costume<'a> {
        let mut c = Costume::as_it_is(resources);
        c.models.iter_mut().for_each(Model::as_fighter);
        c
    }

    /// The files of `resources`, without what the game changes of a fighter's.
    pub fn as_it_is<B: AsRef<[u8]>>(resources: &'a [B]) -> Costume<'a> {
        let mut c = Costume { textures: Textures::default(), models: Vec::new(), tracks: Vec::new() };
        for b in resources.iter().map(|r| Bytes(r.as_ref())) {
            let root = i64::from(b.u16(12)) + 8;
            for (kind, group) in b.group(root) {
                let wanted = [&b"3DModels"[..], b"Textures", b"Palettes", b"AnmClr"];
                if !kind.is_empty() && !wanted.iter().any(|w| kind.starts_with(w)) {
                    continue;
                }
                for (name, at) in b.group(group) {
                    c.read_resource(b, at, name);
                }
            }
        }
        c
    }

    fn read_resource(&mut self, b: Bytes<'a>, at: i64, name: &'a [u8]) {
        if b.has_tag(at, b"MDL0") && self.models.len() < MAX_MODELS {
            self.models.extend(Model::read(b, at).filter(|m| m.triangle_count > 0).map(|mut m| {
                m.name = name;
                m
            }));
        } else if b.has_tag(at, b"TEX0") {
            self.textures.add(b, at, name);
        } else if b.has_tag(at, b"PLT0") {
            self.textures.add_palette(b, at, name);
        } else if b.has_tag(at, b"CLR0") {
            self.tracks.push((b, at));
        }
    }

    /// The model `actor` is: the biggest body, unless the pose names bones to look for.
    pub fn find_model(&self, actor: &Actor) -> Option<usize> {
        let mut known = (0..self.models.len()).filter(|&i| actor.know.iter().all(|k| self.models[i].find_bone(k).is_some()));
        if actor.know.is_empty() {
            // (A plain body can have fewer than the shadow's model or a gun's: `FitSamusShd`, `WpnSamusGun`.)
            let is_body = |name: &[u8]| !name.starts_with(b"Wpn") && !name.windows(3).any(|w| w == b"Shd");
            known.rev().max_by_key(|&i| (is_body(self.models[i].name), self.models[i].triangle_count))
        } else {
            known.nth(actor.nth)
        }
    }

    /// The colour of register `which` a material has in costume `number`: some skins keep one for each costume in
    /// an animation, whose first is the main one.
    pub fn colour(&self, material: &[u8], which: i64, number: i64) -> Option<[u8; 3]> {
        self.tracks.iter().find_map(|&(b, at)| {
            let last = i64::from(b.u16(at + 0x1C));
            b.group(at + b.offset(at + 16)).filter(|(name, _)| *name == material).find_map(|(_, entry)| {
                // (Two bits for each colour say if it is there and if it stays the same.)
                let flags = b.i32(entry + 4);
                let of = |n: i64| flags >> (2 * n);
                let target = FIRST_REGISTER + which;
                if of(target) & 1 == 0 {
                    return None;
                }
                let mut from = entry + 12 + 8 * (0..target).filter(|&n| of(n) & 1 == 1).count() as i64;
                if of(target) & 2 == 0 {
                    from += b.offset(from) + 4 * if number > last { 0 } else { number };
                }
                Some([0, 1, 2].map(|n| b.u8(from + n) as u8))
            })
        })
    }

    pub fn has_material(&self, name: &str) -> bool {
        self.models.iter().any(|m| m.parts.iter().any(|p| !p.triangles.is_empty() && m.materials[p.material].name == name.as_bytes()))
    }
}
