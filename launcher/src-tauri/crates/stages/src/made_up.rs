//! Small stages for the tests: a floor, a moving platform on a bone, and models with nothing in them but their bones.

use crate::pac::{Archive, Entry, MISC, MODEL, SCENE, TEXTURE};

/// What a drawn model's list of draws is.
pub const DRAW_LIST: &[u8] = &[4, 0xDD, 0xDD, 0xDD];

/// A resource group of `items` (name, bytes); what they hold follows it.
fn group(items: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let head = 8 + (items.len() + 1) * 16;
    let mut out = vec![0u8; head];
    out[4..8].copy_from_slice(&(items.len() as u32).to_be_bytes());
    for (i, (name, data)) in items.iter().enumerate() {
        let e = 8 + (i + 1) * 16;
        let at = out.len() as u32;
        out[e + 8..e + 12].copy_from_slice(&at.to_be_bytes());
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        out.resize(out.len().next_multiple_of(4), 0);
        let at = out.len() as u32;
        out[e + 12..e + 16].copy_from_slice(&at.to_be_bytes());
        out.extend_from_slice(data);
    }
    out
}

/// A model with one bone at `place`, drawn or empty.
fn mdl0(bone: &str, place: (f32, f32), drawn: bool) -> Vec<u8> {
    let mut record = vec![0u8; 0x60];
    for (k, v) in [1.0, 1.0, 1.0, 0.0, 0.0, 0.0, place.0, place.1, 0.0f32].into_iter().enumerate() {
        record[0x20 + k * 4..0x24 + k * 4].copy_from_slice(&v.to_be_bytes());
    }
    let bones = group(&[(bone, record)]);
    let mut out = vec![0u8; 0x40];
    out[..4].copy_from_slice(b"MDL0");
    out[8..12].copy_from_slice(&11u32.to_be_bytes());
    out[0x14..0x18].copy_from_slice(&0x40u32.to_be_bytes());
    out.extend_from_slice(&bones);
    if drawn {
        let at = out.len() as u32;
        out[0x10..0x14].copy_from_slice(&at.to_be_bytes());
        out.extend(group(&[("NodeTree", vec![2, 0, 0, 0, 0, 1]), ("NodeMix", vec![5, 0, 0, 0, 0, 1]), ("DrawOpa", DRAW_LIST.to_vec())]));
        let at = out.len() as u32;
        out[0x38..0x3C].copy_from_slice(&at.to_be_bytes());
        out.extend(group(&[("polygon0", vec![0; 8])]));
    }
    out
}

/// A model file with one model: upright squares, `half` to each side of a middle at (0, y, z), each an object.
pub fn squares(name: &str, of: &[(f32, f32, f32)]) -> Vec<u8> {
    let mut bone = vec![0u8; 0x60];
    for k in [0x20, 0x24, 0x28] {
        bone[k..k + 4].copy_from_slice(&1.0f32.to_be_bytes());
    }
    let names: Vec<String> = (0..of.len()).map(|n| format!("polygon{n}")).collect();
    let points = |&(half, y, z): &(f32, f32, f32)| {
        let mut b = vec![0u8; 0x20];
        // (Its numbers are at 0x20: three axes, whole floats, four points.)
        (b[0x0B], b[0x17], b[0x1B], b[0x1D], b[0x1F]) = (0x20, 1, 4, 12, 4);
        for (x, up) in [(-half, -half), (half, -half), (half, half), (-half, half)] {
            [x, y + up, z].iter().for_each(|v| b.extend(v.to_be_bytes()));
        }
        b
    };
    let object = |n: usize| {
        let mut b = vec![0u8; 0x4C];
        let draw = [0x80, 0, 4, 0, 1, 2, 3, 0];
        // (Points by number, in one byte.)
        let set_up = [0x08, 0x50, 0, 0, 4, 0];
        (b[0x1B], b[0x23], b[0x27], b[0x2F], b[0x49]) = (set_up.len() as u8, 0x4C - 0x18, draw.len() as u8, 0x4C + set_up.len() as u8 - 0x24, n as u8);
        b.extend(set_up);
        b.extend(draw);
        b
    };
    let listed = |f: &dyn Fn(usize) -> Vec<u8>| group(&names.iter().enumerate().map(|(n, name)| (name.as_str(), f(n))).collect::<Vec<_>>());
    let mut out = vec![0u8; 0x80];
    out[..4].copy_from_slice(b"MDL0");
    out[0x0B] = 9;
    out[0x43] = 0x40;
    out[0x44..0x48].copy_from_slice(&(-0x40i32).to_be_bytes());
    for (list, data) in [(1, group(&[("TopN", bone)])), (2, listed(&|n| points(&of[n]))), (8, listed(&object))] {
        out.resize(out.len().next_multiple_of(4), 0);
        let at = (out.len() as u32).to_be_bytes();
        out[0x10 + list * 4..0x14 + list * 4].copy_from_slice(&at);
        out.extend(data);
    }
    bres(&[("3DModels(NW4R)", group(&[(name, out)]))])
}

/// A bone animation of `frames` that holds `bone` at one place.
fn chr0(bone: &str, frames: u16, y: f32) -> Vec<u8> {
    let mut out = vec![0u8; 0x28];
    out[8..12].copy_from_slice(&5u32.to_be_bytes());
    out[0x10..0x14].copy_from_slice(&0x28u32.to_be_bytes());
    out[0x20..0x22].copy_from_slice(&frames.to_be_bytes());
    // (Translation there, one value for all axes, itself.)
    let flags = 1u32 << 24 | 1 << 6 | 1 << 19;
    let mut entry = vec![0u8; 4];
    entry.extend(flags.to_be_bytes());
    entry.extend(y.to_be_bytes());
    out.extend(group(&[(bone, entry)]));
    out
}

fn bres(folders: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0u8; 0x18];
    out[..4].copy_from_slice(b"bres");
    out[0x0C..0x0E].copy_from_slice(&0x10u16.to_be_bytes());
    out.extend(group(folders));
    out
}

/// `file` with "DrawOpa" for the name of its first NodeMix too.
pub fn misnamed(file: &[u8]) -> Vec<u8> {
    let at = file.windows(8).position(|w| w == b"NodeMix\0").unwrap();
    let mut out = file.to_vec();
    out[at..at + 7].copy_from_slice(b"DrawOpa");
    out
}

/// A model file with the model `name`.
pub fn model(name: &str, bone: &str, place: (f32, f32), drawn: bool) -> Vec<u8> {
    bres(&[("3DModels(NW4R)", group(&[(name, mdl0(bone, place, drawn))]))])
}

/// `file` (of [`model`]) with a second bone of the name `bone`, which hangs on the first.
pub fn twin(file: &[u8], bone: &str) -> Vec<u8> {
    let at = file.windows(4).position(|w| w == b"MDL0").unwrap();
    let mut out = file.to_vec();
    let bones = out.len() - at;
    out[at + 0x14..at + 0x18].copy_from_slice(&(bones as u32).to_be_bytes());
    let place = |y: f32| {
        let mut b = vec![0u8; 0x60];
        for k in [0x20, 0x24, 0x28] {
            b[k..k + 4].copy_from_slice(&1.0f32.to_be_bytes());
        }
        b[0x3C..0x40].copy_from_slice(&y.to_be_bytes());
        b
    };
    let mut both = group(&[(bone, place(20.0)), (bone, place(90.0))]);
    // (Its parent: the bone before it.)
    let (first, second) = (u32::from_be_bytes(both[0x24..0x28].try_into().unwrap()), u32::from_be_bytes(both[0x34..0x38].try_into().unwrap()));
    let up = (first as i32 - second as i32).to_be_bytes();
    let second = second as usize;
    both[second + 0x5C..second + 0x60].copy_from_slice(&up);
    out.extend(both);
    out
}

/// `file` (of [`twin`]) with a search tree over its bones that leads to the second.
pub fn found_second(file: &[u8]) -> Vec<u8> {
    let at = file.windows(4).position(|w| w == b"MDL0").unwrap();
    let mut out = file.to_vec();
    let bones = at + u32::from_be_bytes(file[at + 0x14..at + 0x18].try_into().unwrap()) as usize;
    out[bones + 8..bones + 10].copy_from_slice(&u16::MAX.to_be_bytes());
    // (The next to look at: from the head, and from the second itself, either way.)
    for next in [8 + 4, 8 + 2 * 16 + 4, 8 + 2 * 16 + 6] {
        out[bones + next..bones + next + 2].copy_from_slice(&2u16.to_be_bytes());
    }
    out
}

/// The same, with an animation of its bone.
pub fn moving(name: &str, bone: &str, place: (f32, f32), frames: u16) -> Vec<u8> {
    bres(&[("3DModels(NW4R)", group(&[(name, mdl0(bone, place, true))])), ("AnmChr(NW4R)", group(&[(name, chr0(bone, frames, 5.0))]))])
}

/// A file with a scene of each name; `looks` is in each.
pub fn scenes_file(looks: &str, names: &[&str]) -> Vec<u8> {
    let scenes: Vec<_> = names.iter().map(|n| (*n, format!("SCN0{looks:8}").into_bytes())).collect();
    bres(&[("AnmScn(NW4R)", group(&scenes))])
}

/// A file with a model of each name.
pub fn forest(names: &[String]) -> Vec<u8> {
    let trees: Vec<_> = names.iter().map(|n| (n.as_str(), mdl0("TopN", (0.0, 0.0), true))).collect();
    bres(&[("3DModels(NW4R)", group(&trees))])
}

/// One like [`moving`]'s, with a face that changes in as many animations as `faces` has names.
pub fn with_faces(name: &str, bone: &str, frames: u16, faces: &[&str]) -> Vec<u8> {
    let model = group(&[(name, mdl0(bone, (0.0, 0.0), true))]);
    let faces: Vec<_> = faces.iter().map(|n| (*n, vec![0u8; 8])).collect();
    bres(&[("3DModels(NW4R)", model), ("AnmChr(NW4R)", group(&[(name, chr0(bone, frames, 5.0))])), ("AnmTexPat(NW4R)", group(&faces))])
}

/// A model with an animation that swaps the textures and palettes `of` in.
pub fn swapping(name: &str, of: [&[&str]; 2]) -> Vec<u8> {
    let mut out = vec![0u8; 0x3C];
    out[..4].copy_from_slice(b"PAT0");
    out[8..12].copy_from_slice(&4u32.to_be_bytes());
    for (n, names) in of.into_iter().enumerate() {
        out[0x34 + n * 2..0x36 + n * 2].copy_from_slice(&(names.len() as u16).to_be_bytes());
        let list = out.len();
        out[0x14 + n * 4..0x18 + n * 4].copy_from_slice(&(list as u32).to_be_bytes());
        out.resize(list + names.len() * 4, 0);
        for (k, name) in names.iter().enumerate() {
            let at = (out.len() - list) as u32;
            out[list + k * 4..list + k * 4 + 4].copy_from_slice(&at.to_be_bytes());
            out.extend(name.as_bytes());
            out.resize((out.len() + 1).next_multiple_of(4), 0);
        }
    }
    bres(&[("3DModels(NW4R)", group(&[(name, mdl0("TopN", (0.0, 0.0), true))])), ("AnmTexPat(NW4R)", group(&[(name, out)]))])
}

/// `file` (of [`model`] or [`moving`]) drawn with the texture `name`.
pub fn textured(file: &[u8], name: &str) -> Vec<u8> {
    let at = file.windows(4).position(|w| w == b"MDL0").unwrap();
    let mut out = file.to_vec();
    out[at + 0x3C..at + 0x40].copy_from_slice(&((file.len() - at) as u32).to_be_bytes());
    out.extend(group(&[(name, vec![0; 8])]));
    out
}

/// `file` (of [`moving`]) with key frames for the bone, `pace` as one over its length.
pub fn keyed(file: &[u8], pace: f32) -> Vec<u8> {
    let (held, keyed) = (1u32 << 24 | 1 << 6 | 1 << 19, 1u32 << 24 | 1 << 6 | 1 << 30);
    let at = file.windows(4).position(|w| w == held.to_be_bytes()).unwrap();
    let mut out = file.to_vec();
    out[at..at + 4].copy_from_slice(&keyed.to_be_bytes());
    // (From the bone's entry, 4 bytes before.)
    out[at + 4..at + 8].copy_from_slice(&((file.len() - at + 4) as u32).to_be_bytes());
    out.extend([0; 4]);
    out.extend(pace.to_be_bytes());
    out.extend([0; 8]);
    out
}

/// `file` (of [`moving`]) with its bone going from side to side: `far` each way, and back where it was.
pub fn swinging(file: &[u8], far: f32) -> Vec<u8> {
    let mut out = keyed(file, 1.0);
    // (Three key frames over the first 600: four bytes, the pace, then each one's moment, value and how steep.)
    let one = (1u32 << 24 | 1 << 6 | 1 << 30).to_be_bytes();
    let flags = out.windows(4).position(|w| w == one).unwrap();
    out[flags..flags + 4].copy_from_slice(&(u32::from_be_bytes(one) | 1 << 31).to_be_bytes());
    let at = out.len() - 16;
    out.truncate(at);
    out.extend([0, 3, 0, 0]);
    out.extend(1.0f32.to_be_bytes());
    for (moment, value) in [(0.0f32, -far), (300.0, far), (600.0, -far)] {
        for v in [moment, value, 0.0] {
            out.extend(v.to_be_bytes());
        }
    }
    out
}

/// A model file whose model is drawn in full, as the game's own are (version 9): a board on `bone`, `half` to each side of it and
/// two high, with a material of the texture `texture`. The bone swings `far` each way.
pub fn board(name: &str, bone: &str, half: f32, texture: &str, far: f32) -> Vec<u8> {
    let mut b = vec![0u8; 0x80];
    b[..4].copy_from_slice(b"MDL0");
    (b[0x0B], b[0x43], b[0x5F], b[0x67]) = (9, 0x40, 1, 0x40);
    b[0x44..0x48].copy_from_slice(&(-0x40i32).to_be_bytes());
    // (Which bone its one matrix is of.)
    b.extend([0, 0, 0, 1, 0, 0, 0, 0]);
    let word = |b: &mut Vec<u8>, at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_be_bytes());
    let text = |b: &mut Vec<u8>, from: usize, at: usize, name: &str| {
        let to = (b.len() - from) as u32;
        b.extend(name.as_bytes());
        b.resize((b.len() + 1).next_multiple_of(4), 0);
        b[at..at + 4].copy_from_slice(&to.to_be_bytes());
    };
    let list = |b: &mut Vec<u8>, n: usize, name: &str, data: Vec<u8>| {
        b.resize(b.len().next_multiple_of(4), 0);
        let (at, size) = (b.len(), data.len());
        b[0x10 + n * 4..0x14 + n * 4].copy_from_slice(&(at as u32).to_be_bytes());
        b.extend(group(&[(name, data)]));
        b.len() - size
    };
    let tree = b.len() as u32;
    word(&mut b, 0x10, tree);
    b.extend(group(&[("NodeTree", vec![2, 0, 0, 0, 0, 1]), ("DrawOpa", vec![4, 0, 0, 0, 0, 0, 0, 7, 1])]));
    let mut record = vec![0u8; 0xD0];
    // (Its flag for being seen.)
    record[0x16] = 1;
    for k in [0x20, 0x24, 0x28] {
        record[k..k + 4].copy_from_slice(&1.0f32.to_be_bytes());
    }
    list(&mut b, 1, bone, record);
    let mut points = vec![0u8; 0x40];
    points[..4].copy_from_slice(&0x70u32.to_be_bytes());
    (points[0x0B], points[0x17], points[0x1B], points[0x1D], points[0x1F]) = (0x40, 1, 4, 12, 4);
    for (x, y) in [(-half, -2.0), (half, -2.0), (half, 0.0), (-half, 0.0f32)] {
        [x, y, 0.0].iter().for_each(|v| points.extend(v.to_be_bytes()));
    }
    list(&mut b, 2, "points", points);
    let mut shader = vec![0u8; 0x20];
    shader[3] = 0x20;
    let shader_at = list(&mut b, 7, "paint", shader);
    let mut material = vec![0u8; 0x80];
    (material[3], material[0x2F], material[0x33]) = (0x80, 1, 0x40);
    let at = list(&mut b, 6, "paint", material);
    word(&mut b, at + 0x28, (shader_at as u32).wrapping_sub(at as u32));
    text(&mut b, at + 0x40, at + 0x40, texture);
    let mut object = vec![0u8; 0x78];
    object[3] = 0x78;
    (object[0x1B], object[0x23], object[0x27], object[0x2F]) = (6, 0x68 - 0x18, 8, 0x70 - 0x24);
    object[0x4A..0x60].fill(0xFF);
    object[0x68..0x6E].copy_from_slice(&[0x08, 0x50, 0, 0, 4, 0]);
    object[0x70..0x78].copy_from_slice(&[0x80, 0, 4, 0, 1, 2, 3, 0]);
    list(&mut b, 8, "board", object);
    let uses = list(&mut b, 9, texture, vec![0u8; 12]);
    word(&mut b, uses, 1);
    text(&mut b, 0, 0x3C, name);
    swinging(&bres(&[("3DModels(NW4R)", group(&[(name, b)])), ("AnmChr(NW4R)", group(&[(name, chr0(bone, 600, 5.0))]))]), far)
}

/// Collisions: a floor from -`half` to `half`, and a platform that hangs on `on` (model, bone).
pub fn collisions(half: f32, on: Option<(&str, &str)>) -> Vec<u8> {
    let objects = 1 + usize::from(on.is_some());
    let points = [(-half, 0.0), (half, 0.0), (-10.0, 0.0f32), (10.0, 0.0)];
    let mut b = vec![0u8; 0x28];
    let (points, planes) = (&points[..objects * 2], objects);
    b[0..2].copy_from_slice(&(points.len() as u16).to_be_bytes());
    b[2..4].copy_from_slice(&(planes as u16).to_be_bytes());
    b[4..6].copy_from_slice(&(objects as u16).to_be_bytes());
    let at = [0x28, 0x28 + points.len() * 8, 0x28 + points.len() * 8 + planes * 16];
    for (k, a) in at.into_iter().enumerate() {
        b[8 + k * 4..12 + k * 4].copy_from_slice(&(a as u32).to_be_bytes());
    }
    for (x, y) in points {
        b.extend(x.to_be_bytes());
        b.extend(y.to_be_bytes());
    }
    for i in 0..planes as u16 {
        let mut p = [0u8; 16];
        p[0..2].copy_from_slice(&(i * 2).to_be_bytes());
        p[2..4].copy_from_slice(&(i * 2 + 1).to_be_bytes());
        p[0x0D] = 1;
        b.extend(p);
    }
    for i in 0..objects {
        let mut o = [0u8; 0x6C];
        o[1] = i as u8;
        o[3] = 1;
        match on.filter(|_| i == 1) {
            Some((model, bone)) => {
                o[0x2C..0x2C + model.len()].copy_from_slice(model.as_bytes());
                o[0x4C..0x4C + bone.len()].copy_from_slice(bone.as_bytes());
            }
            None => o[0x11] = 2,
        }
        b.extend(o);
    }
    b
}

pub fn entry(kind: i16, index: i16, data: Vec<u8>) -> Entry {
    Entry { kind, index, group: 0, redirect: -1, data: data.into() }
}

fn arc(entries: Vec<Entry>) -> Vec<u8> {
    let mut b = vec![0u8; 0x40];
    b[..4].copy_from_slice(b"ARC\0");
    let mut a = Archive::read(&b).unwrap();
    a.entries = entries;
    a.write()
}

/// A stage's file with these entries.
pub fn stage(entries: Vec<Entry>) -> Vec<u8> {
    let packed = ppo_brawl_assets::formats::lz77::compress_lz77(&arc(entries), true);
    arc(vec![entry(MISC, 1, packed), entry(MISC, 2, b"effects".to_vec())])
}

/// The same, not packed.
pub fn loose(entries: Vec<Entry>) -> Vec<u8> {
    arc(vec![entry(MISC, 1, arc(entries)), entry(MISC, 2, b"effects".to_vec())])
}

/// A stage with a floor of `half` each way, a platform at `y` on model file `at`, and `looks` as its textures.
pub fn simple(half: f32, y: f32, at: i16, looks: &str) -> Vec<Entry> {
    vec![
        entry(MISC, 2, collisions(half, Some(("StgPlat", "PlatM")))),
        entry(MISC, 20, format!("module data of {looks}").into_bytes()),
        entry(MODEL, 1, model(&format!("Stg{looks}"), "TopN", (0.0, 0.0), true)),
        entry(MODEL, at, moving("StgPlat", "PlatM", (0.0, y), 600)),
        entry(MODEL, 100, model("StgPosition", "Player1", (0.0, 0.0), false)),
        entry(TEXTURE, 0, looks.as_bytes().to_vec()),
        entry(SCENE, 0, looks.as_bytes().to_vec()),
    ]
}

fn asl(entries: &[(u16, &str)]) -> Vec<u8> {
    let names = 8 + entries.len() * 4;
    let (mut out, mut text) = (b"ASL\0".to_vec(), Vec::new());
    out.extend((entries.len() as u16).to_be_bytes());
    out.extend((names as u16).to_be_bytes());
    for (flags, name) in entries {
        out.extend(flags.to_be_bytes());
        out.extend((text.len() as u16).to_be_bytes());
        text.extend(name.as_bytes());
        text.push(0);
    }
    out.extend(text);
    out
}

fn param(id: &str) -> Vec<u8> {
    let mut out = vec![0; 0x2C];
    out[..4].copy_from_slice(b"STEX");
    out[4..8].copy_from_slice(&0x2Cu32.to_be_bytes());
    out[0x1C..0x20].copy_from_slice(&1u32.to_be_bytes());
    out[0x20..0x24].copy_from_slice(&(id.len() as u32 + 2).to_be_bytes());
    out.extend(format!("\0{id}\0st_{}.rel\0", id.to_lowercase()).bytes());
    out
}

/// A Project+ card: Field (a floor of 60), Field_L (of 90), and Day, whose module takes one of two files, one of them a layout too.
pub fn card(dir: &std::path::Path) -> std::path::PathBuf {
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
    let card = dir.join("sd.raw");
    make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
    let mut vol = ppo_brawl_assets::fat32_writer::Fat32Volume::open_with(&card, true).unwrap();
    let mut put = |p: &str, b: &[u8]| vol.write_file(&format!("/Project+/pf/stage/{p}"), b).unwrap();
    put("stageslot/01.asl", &asl(&[(0, "Field"), (0x40, "Field_L"), (0x20, "Field")]));
    put("stageslot/02.asl", &asl(&[(0, "Day"), (0x4000, "Day_01_Night")]));
    for id in ["Field", "Field_L", "Day", "Day_01_Night"] {
        put(&format!("stageinfo/{id}.param"), &param(id));
    }
    for (file, half) in [("STGFIELD", 60.0), ("STGFIELD_L", 90.0), ("STGDAY_00_MORNING", 120.0), ("STGDAY_01_NIGHT", 120.0)] {
        put(&format!("melee/{file}.pac"), &stage(simple(half, 20.0, 2, file)));
    }
    vol.close().unwrap();
    card
}

pub fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ppo-stages-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    ppo_common::fs_stat::create_dir_all(&dir).unwrap();
    dir
}
