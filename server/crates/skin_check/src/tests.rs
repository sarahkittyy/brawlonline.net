//! Synthetic costumes built here (an ARC of one BRRES with a model and a texture), and an ignored
//! check of real costume files.

use super::*;

fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_be_bytes());
}

fn push32(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_be_bytes());
}

fn align(b: &mut Vec<u8>, to: usize) {
    while b.len() % to != 0 {
        b.push(0);
    }
}

/// A BRRES being built: names are written at the end and patched in.
struct B {
    b: Vec<u8>,
    /// (where the i32 goes, what it is relative to, the name)
    names: Vec<(usize, usize, String)>,
}

impl B {
    fn name(&mut self, at: usize, base: usize, s: &str) {
        self.names.push((at, base, s.to_string()));
    }

    /// A resource group of `names` at the end; their data offsets are patched by the caller
    /// (returns the group's offset and each entry's data-offset field).
    fn group(&mut self, names: &[&str]) -> (usize, Vec<usize>) {
        let g = self.b.len();
        push32(&mut self.b, (8 + (names.len() + 1) * 16) as u32);
        push32(&mut self.b, names.len() as u32);
        self.b.extend_from_slice(&[0xFF, 0xFF, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]); // root entry
        let mut fields = Vec::new();
        for n in names {
            let e = self.b.len();
            self.b.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]);
            push32(&mut self.b, 0);
            push32(&mut self.b, 0);
            self.name(e + 8, g, n);
            fields.push(e + 12);
        }
        (g, fields)
    }

    fn point(&mut self, field: usize, group: usize, target: usize) {
        put32(&mut self.b, field, (target as i64 - group as i64) as i32 as u32);
    }

    fn finish(mut self) -> Vec<u8> {
        align(&mut self.b, 4);
        for (at, base, s) in std::mem::take(&mut self.names) {
            push32(&mut self.b, s.len() as u32);
            let pos = self.b.len();
            self.b.extend_from_slice(s.as_bytes());
            self.b.push(0);
            align(&mut self.b, 4);
            put32(&mut self.b, at, (pos as i64 - base as i64) as i32 as u32);
        }
        let len = self.b.len() as u32;
        put32(&mut self.b, 8, len);
        self.b
    }
}

#[derive(Clone)]
struct Bone {
    name: &'static str,
    parent: i32,
    x: f32,
}

fn bones(n: usize) -> Vec<Bone> {
    const NAMES: [&str; 6] = ["TopN", "TransN", "HipN", "WaistN", "HeadN", "ShieldN"];
    (0..n).map(|i| Bone { name: NAMES[i % NAMES.len()], parent: i as i32 - 1, x: i as f32 }).collect()
}

/// Writes a version 9 model with `bones` (and nothing else) at the end of `b`.
fn mdl0(b: &mut B, bones: &[Bone], version: u32) -> usize {
    let m = b.b.len();
    b.b.extend_from_slice(b"MDL0");
    push32(&mut b.b, 0); // size
    push32(&mut b.b, version);
    push32(&mut b.b, (-(m as i64)) as u32);
    let sections = b.b.len();
    b.b.extend_from_slice(&[0; MDL0_SECTIONS * 4]);
    let name_field = b.b.len();
    push32(&mut b.b, 0);
    b.name(name_field, m, "Model");
    b.b.extend_from_slice(&[0; 0x40]); // model info
    let names: Vec<&str> = bones.iter().map(|x| x.name).collect();
    let (g, fields) = b.group(&names);
    put32(&mut b.b, sections + 4, (g - m) as u32);
    let mut at = Vec::new();
    for (i, bone) in bones.iter().enumerate() {
        let o = b.b.len();
        at.push(o);
        let mut d = vec![0u8; BONE_SIZE];
        put32(&mut d, 0, BONE_SIZE as u32);
        put32(&mut d, 4, (m as i64 - o as i64) as i32 as u32);
        put32(&mut d, 0x0C, i as u32);
        put32(&mut d, 0x10, i as u32);
        put32(&mut d, 0x14, 0x31F); // transform flags + visible/geometry bits
        for k in 0..3 {
            put32(&mut d, 0x20 + k * 4, 1.0f32.to_bits());
        }
        put32(&mut d, 0x38, bone.x.to_bits());
        put32(&mut d, 0x50, (o as f32 + 7.0).to_bits()); // bounding box: follows the mesh, ignored
        b.b.extend_from_slice(&d);
        b.name(o + 8, o, bone.name);
        b.point(fields[i], g, o);
    }
    for (i, bone) in bones.iter().enumerate() {
        if bone.parent >= 0 {
            let p = at[bone.parent as usize];
            put32(&mut b.b, at[i] + 0x5C, (p as i64 - at[i] as i64) as i32 as u32);
        }
    }
    let size = (b.b.len() - m) as u32;
    put32(&mut b.b, m + 4, size);
    m
}

/// A CMPR texture of 8x8 (32 bytes of pixels) filled with `fill`.
fn tex0(b: &mut B, fill: u8) -> usize {
    let t = b.b.len();
    let mut d = vec![0u8; 0x40 + 32];
    d[..4].copy_from_slice(b"TEX0");
    let len = d.len() as u32;
    put32(&mut d, 4, len);
    put32(&mut d, 8, 1);
    put32(&mut d, 0x0C, (-(t as i64)) as u32);
    put32(&mut d, 0x10, 0x40);
    d[0x1C..0x1E].copy_from_slice(&8u16.to_be_bytes());
    d[0x1E..0x20].copy_from_slice(&8u16.to_be_bytes());
    put32(&mut d, 0x20, 0xE);
    put32(&mut d, 0x24, 1);
    d[0x40..].fill(fill);
    b.b.extend_from_slice(&d);
    b.name(t + 0x14, t, "Tex");
    t
}

fn brres(bones: &[Bone], version: u32, fill: u8) -> Vec<u8> {
    let mut b = B { b: Vec::new(), names: Vec::new() };
    b.b.extend_from_slice(b"bres");
    b.b.extend_from_slice(&[0xFE, 0xFF, 0, 0]);
    push32(&mut b.b, 0);
    b.b.extend_from_slice(&[0, 0x10, 0, 1]);
    b.b.extend_from_slice(b"root");
    push32(&mut b.b, 0);
    let (root_g, root_fields) = b.group(&["3DModels(NW4R)", "Textures(NW4R)"]);
    let (models_g, model_fields) = b.group(&["Model"]);
    let (tex_g, tex_fields) = b.group(&["Tex"]);
    b.point(root_fields[0], root_g, models_g);
    b.point(root_fields[1], root_g, tex_g);
    let root_len = (b.b.len() - 0x10) as u32;
    put32(&mut b.b, 0x14, root_len);
    let m = mdl0(&mut b, bones, version);
    b.point(model_fields[0], models_g, m);
    align(&mut b.b, 4);
    let t = tex0(&mut b, fill);
    b.point(tex_fields[0], tex_g, t);
    b.finish()
}

/// An ARC of `entries` (kind, data).
fn arc(entries: &[(i16, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0u8; 0x40];
    out[..4].copy_from_slice(b"ARC\0");
    out[4..6].copy_from_slice(&0x0101u16.to_be_bytes());
    out[6..8].copy_from_slice(&(entries.len() as u16).to_be_bytes());
    for (i, (kind, data)) in entries.iter().enumerate() {
        let mut h = vec![0u8; 0x20];
        h[..2].copy_from_slice(&kind.to_be_bytes());
        h[2..4].copy_from_slice(&(i as u16).to_be_bytes());
        put32(&mut h, 4, data.len() as u32);
        out.extend_from_slice(&h);
        out.extend_from_slice(data);
        align(&mut out, 0x20);
    }
    out
}

fn costume(bones: &[Bone], fill: u8) -> Vec<u8> {
    arc(&[(2, brres(bones, 9, fill)), (4, Vec::new())])
}

/// LZ77 type 0x11 with literals only (any decoder takes it).
fn lz11_literals(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x11, data.len() as u8, (data.len() >> 8) as u8, (data.len() >> 16) as u8];
    for chunk in data.chunks(8) {
        out.push(0);
        out.extend_from_slice(chunk);
    }
    out
}

#[test]
fn a_costume_passes() {
    let file = costume(&bones(5), 0xAA);
    let c = check_costume(&file).unwrap();
    assert!(!c.compressed);
    assert_eq!((c.stored, c.unpacked), (file.len(), file.len()));
    assert_eq!(c.models.len(), 1);
    assert_eq!((c.models[0].entry, c.models[0].name.as_str(), c.models[0].bones), (0, "Model", 5));
    assert!(c.misc.is_empty());
    assert!(c.models[0].skeleton.starts_with(b"TopN\0\xFF\xFF\xFF\xFF"), "the root's parent is -1");
}

#[test]
fn compressed_costumes_pass_with_the_same_skeleton() {
    let plain = costume(&bones(4), 1);
    let packed = lz11_literals(&plain);
    let c = check_costume(&packed).unwrap();
    assert!(c.compressed);
    assert_eq!((c.stored, c.unpacked), (packed.len(), plain.len()));
    assert_eq!(c.models, check_costume(&plain).unwrap().models);
    assert_eq!(unpacked_size(&packed), Some(plain.len()));
    assert_eq!(unpacked_size(&plain), None);
}

#[test]
fn lz11_back_references_inflate() {
    // "abc" then a copy of 6 from 3 back (indicator >= 2: 2 bytes, len = (b0 >> 4) + 1), then "!".
    let src = [0x11, 10, 0, 0, 0b0001_0000, b'a', b'b', b'c', 0x50, 0x02, b'!'];
    assert_eq!(inflate(&src, 100).unwrap(), b"abcabcabc!");
    // LZ77 0x10: len = (b0 >> 4) + 3.
    let src = [0x10, 8, 0, 0, 0b0100_0000, b'x', 0x30, 0x00, b'y'];
    assert_eq!(inflate(&src, 100).unwrap(), b"xxxxxxxy");
}

#[test]
fn broken_compression_is_refused() {
    let early = [0x11, 10, 0, 0, 0, b'a'];
    assert_eq!(inflate(&early, 100), Err(Refusal::Compression("the stream ends early")));
    let before_start = [0x11, 10, 0, 0, 0b1000_0000, 0x50, 0x05];
    assert_eq!(inflate(&before_start, 100), Err(Refusal::Compression("a copy reaches before the start")));
    let past_end = [0x11, 4, 0, 0, 0b0100_0000, b'a', 0xF0, 0x00];
    assert_eq!(inflate(&past_end, 100), Err(Refusal::Compression("a copy runs past the end")));
    let mut trailing = lz11_literals(b"12345678");
    trailing.extend_from_slice(&[0; MAX_LZ_TRAILING + 1]);
    assert_eq!(inflate(&trailing, 100), Err(Refusal::Compression("bytes after the stream's end")));
    let mut padded = lz11_literals(b"12345678");
    padded.extend_from_slice(&[0; 4]);
    assert!(inflate(&padded, 100).is_ok(), "a little padding");
    assert_eq!(inflate(&lz11_literals(&[7; 300]), 200), Err(Refusal::UnpackedTooLarge(300)), "the header's size first");
}

#[test]
fn sizes_are_capped() {
    let mut big = costume(&bones(2), 0);
    big.resize(MAX_STORED + 1, 0);
    assert_eq!(check_costume(&big), Err(Refusal::TooLarge(MAX_STORED + 1)));
    let file = costume(&bones(2), 0);
    assert_eq!(check_costume_within(&file, file.len() - 1), Err(Refusal::UnpackedTooLarge(file.len())));
    assert!(check_costume_within(&file, file.len()).is_ok());
    let packed = lz11_literals(&file);
    assert_eq!(check_costume_within(&packed, 100), Err(Refusal::UnpackedTooLarge(file.len())));
}

#[test]
fn archive_problems_are_refused() {
    assert_eq!(check_costume(b"PK\x03\x04 not a costume at all, just some bytes that go on for a while...."), Err(Refusal::NotArc));
    let mut cut = costume(&bones(3), 0);
    cut.truncate(0x80);
    assert!(matches!(check_costume(&cut), Err(Refusal::Malformed(m)) if m.contains("entry 0's data is outside")));
    let other = arc(&[(2, brres(&bones(2), 9, 0)), (8, vec![1; 64])]);
    assert!(matches!(check_costume(&other), Err(Refusal::Malformed(m)) if m.contains("neither a BRRES")));
    let only_misc = arc(&[(1, vec![1; 16])]);
    assert_eq!(check_costume(&only_misc), Err(Refusal::NoModel));
    let with_misc = arc(&[(2, brres(&bones(2), 9, 0)), (1, vec![0x57, 0xE0, 0xE0, 0x57])]);
    assert_eq!(check_costume(&with_misc).unwrap().misc, vec![(1, vec![0x57, 0xE0, 0xE0, 0x57])]);
}

/// The BRRES inside `file` (entry 0) at its offset in the ARC.
const BRRES_AT: usize = 0x60;

#[test]
fn brres_problems_are_refused() {
    let file = costume(&bones(3), 0);
    let find = |file: &[u8], tag: &[u8]| file.windows(4).position(|w| w == tag).unwrap();
    // A sub-file that is not costume data.
    let mut kind = file.clone();
    let t = find(&kind, b"TEX0");
    kind[t..t + 4].copy_from_slice(b"RSAR");
    assert!(matches!(check_costume(&kind), Err(Refusal::Malformed(m)) if m.contains("not costume data")));
    // A wrong offset back to the BRRES.
    let mut back = file.clone();
    let t = find(&back, b"TEX0");
    put32(&mut back, t + 0x0C, 0x10);
    assert!(matches!(check_costume(&back), Err(Refusal::Malformed(m)) if m.contains("offset to the BRRES")));
    // Pixels outside the texture.
    let mut pixels = file.clone();
    let t = find(&pixels, b"TEX0");
    pixels[t + 0x1C..t + 0x1E].copy_from_slice(&64u16.to_be_bytes());
    assert!(matches!(check_costume(&pixels), Err(Refusal::Malformed(m)) if m.contains("pixels run outside")));
    // A group count far past the data.
    let mut count = file.clone();
    put32(&mut count, BRRES_AT + 0x18 + 4, 4000);
    assert!(matches!(check_costume(&count), Err(Refusal::Malformed(_))));
    // A name offset outside.
    let mut name = file.clone();
    put32(&mut name, BRRES_AT + 0x18 + 8 + 16 + 8, 0x7FFF_0000);
    assert!(matches!(check_costume(&name), Err(Refusal::Malformed(m)) if m.contains("name is outside")));
}

#[test]
fn model_problems_are_refused() {
    let v11 = arc(&[(2, brres(&bones(2), 11, 0))]);
    assert!(matches!(check_costume(&v11), Err(Refusal::Malformed(m)) if m.contains("model version 11")));

    let file = costume(&bones(3), 0);
    let bone_at = |file: &[u8], i: usize| {
        let m = file.windows(4).position(|w| w == b"MDL0").unwrap();
        let first = m + 0x10 + MDL0_SECTIONS * 4 + 4 + 0x40 + 8 + 4 * 16;
        first + i * BONE_SIZE
    };
    // A loop: the root's parent is bone 2 (whose parent chain leads back to it).
    let mut looped = file.clone();
    let (b0, b2) = (bone_at(&looped, 0), bone_at(&looped, 2));
    put32(&mut looped, b0 + 0x5C, (b2 as i64 - b0 as i64) as i32 as u32);
    assert!(matches!(check_costume(&looped), Err(Refusal::Malformed(m)) if m.contains("loop")));
    // A parent that is not a bone.
    let mut stray = file.clone();
    let b1 = bone_at(&stray, 1);
    put32(&mut stray, b1 + 0x5C, 4);
    assert!(matches!(check_costume(&stray), Err(Refusal::Malformed(m)) if m.contains("not a bone")));
    // Two bones with one number.
    let mut twice = file.clone();
    let b2 = bone_at(&twice, 2);
    put32(&mut twice, b2 + 0x0C, 1);
    assert!(matches!(check_costume(&twice), Err(Refusal::Malformed(m)) if m.contains("two bones numbered 1")));
    // A bone block whose back offset is wrong.
    let mut back = file.clone();
    let b1 = bone_at(&back, 1);
    put32(&mut back, b1 + 4, 0);
    assert!(matches!(check_costume(&back), Err(Refusal::Malformed(m)) if m.contains("offset to the model")));
}

#[test]
fn skeletons_compare_bone_by_bone() {
    let stock = check_costume(&costume(&bones(4), 0x11)).unwrap();
    // Other textures, the same bones: the same skeleton.
    let recolour = check_costume(&costume(&bones(4), 0x22)).unwrap();
    assert_eq!(same_skeletons(&recolour, &stock), Ok(()));
    // A bone moved.
    let mut moved = bones(4);
    moved[2].x = 2.5;
    let moved = check_costume(&costume(&moved, 0x11)).unwrap();
    assert_eq!(same_skeletons(&moved, &stock), Err("model 1 (Model): bone HipN differs from the stock costume's".into()));
    // A bone re-parented.
    let mut parent = bones(4);
    parent[3].parent = 0;
    let parent = check_costume(&costume(&parent, 0x11)).unwrap();
    assert!(same_skeletons(&parent, &stock).unwrap_err().contains("bone WaistN"));
    // Another bone count.
    let fewer = check_costume(&costume(&bones(3), 0x11)).unwrap();
    assert!(same_skeletons(&fewer, &stock).unwrap_err().contains("3 bones"));
    // Misc data must be the stock's.
    let with_misc = |b: u8| check_costume(&arc(&[(2, brres(&bones(4), 9, 0)), (1, vec![b; 8])])).unwrap();
    assert_eq!(same_skeletons(&with_misc(1), &with_misc(1)), Ok(()));
    assert!(same_skeletons(&with_misc(1), &with_misc(2)).is_err());
    // Bytes for the server's record: names and skeletons only.
    assert_eq!(recolour.skeleton_bytes(), stock.skeleton_bytes());
    assert_ne!(moved.skeleton_bytes(), stock.skeleton_bytes());
}

/// Every costume file under `SKIN_CHECK_DIR` (`<dir>/<fighter folder>/Fit*.pac`, e.g. extracted
/// from a P+ card) passes, and each fighter's files compare against the folder's lowest-numbered.
#[test]
#[ignore = "needs SKIN_CHECK_DIR with real costume files"]
fn real_costumes_pass() {
    let dir = std::env::var("SKIN_CHECK_DIR").expect("SKIN_CHECK_DIR");
    let (mut passed, mut same, mut differ) = (0, 0, 0);
    let mut folders: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
    folders.sort();
    for folder in folders.iter().filter(|p| p.is_dir()) {
        let mut files: Vec<_> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()).collect();
        files.sort();
        let mut first: Option<Costume> = None;
        for f in files {
            let bytes = std::fs::read(&f).unwrap();
            let c = check_costume(&bytes).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            passed += 1;
            match &first {
                None => first = Some(c),
                Some(stock) => match same_skeletons(&c, stock) {
                    Ok(()) => same += 1,
                    Err(_) => differ += 1,
                },
            }
        }
    }
    eprintln!("{passed} costumes passed; against each fighter's first: {same} the same skeleton, {differ} not");
    assert!(passed > 0);
}
