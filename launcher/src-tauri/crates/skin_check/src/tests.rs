//! Synthetic costumes built here (an ARC of one BRRES with a model and a texture), and an ignored
//! check of real costume files.

use super::*;
use crate::fixtures::*;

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
    let most = check_costume(&file).unwrap().memory();
    assert!(most > file.len());
    assert!(check_costume_within(&file, most).is_ok());
    assert_eq!(check_costume_within(&file, most - 1), Err(Refusal::ModelTooLarge(most)));
    let packed = lz11_literals(&file);
    assert_eq!(check_costume_within(&packed, 100), Err(Refusal::UnpackedTooLarge(file.len())));
}

#[test]
fn each_fighter_has_its_own_unpacked_limit() {
    // Marth (17) has room past his largest stock costume (1,140,896); Fox (7) has none.
    assert!(max_memory(17).unwrap() > 2_000_000);
    assert_eq!(max_memory(7), Some(1_661_920));
    assert_eq!(max_memory(27), None, "Pokémon Trainer");
    assert_eq!(max_memory(43), None);
    assert_eq!(MAX_MEMORY, (0..43).filter_map(max_memory).max().unwrap());
    let file = costume(&bones(2), 0);
    assert!(check_costume_for(&file, 7).is_ok());
    assert!(matches!(check_costume_for(&file, 27), Err(Refusal::Malformed(_))));
}

#[test]
fn archive_problems_are_refused() {
    assert_eq!(
        check_costume(b"PK\x03\x04 not a costume at all, just some bytes that go on for a while...."),
        Err(Refusal::NotArc)
    );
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
    // The order the game places the bones in: one from another parent, one twice, one before its parent.
    let tree = file.windows(5).position(|w| w == [2, 0, 1, 0, 0]).unwrap();
    for (at, value, why) in [(9, 0, "another than its parent"), (2, 0, "bone 0 twice"), (2, 2, "another than its parent"), (5, 1, "leaves out bone 2"), (5, 9, "a command 9")] {
        let mut order = file.clone();
        order[tree + at] = value;
        let order = check_costume(&order).unwrap();
        assert!(same_skeletons(&order, &check_costume(&file).unwrap()).is_err_and(|e| e.contains(why)), "{why}");
    }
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
    assert_eq!(
        same_skeletons(&moved, &stock),
        Err("model 1 (Model): bone HipN differs from the stock costume's".into())
    );
    // A bone re-parented.
    let mut parent = bones(4);
    parent[3].parent = 0;
    let parent = check_costume(&costume(&parent, 0x11)).unwrap();
    assert!(same_skeletons(&parent, &stock).unwrap_err().contains("bone WaistN"));
    // Another scaling rule.
    let mut ruled = costume(&bones(4), 0x11);
    let info = ruled.windows(4).position(|w| w == b"MDL0").unwrap() + MDL0_INFO;
    put32(&mut ruled, info + 8, 2);
    let ruled = check_costume(&ruled).unwrap();
    assert!(same_skeletons(&ruled, &stock).unwrap_err().contains("by rule 2"));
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

/// What the game needs to build a model counts, but for a shadow's (docs/design/skins-library.md §11.1).
#[test]
fn a_built_model_takes_memory() {
    let file = costume(&bones(4), 0);
    let empty = check_costume(&file).unwrap();
    assert_eq!(empty.memory(), empty.unpacked + empty.models[0].built);
    let info = file.windows(4).position(|w| w == b"MDL0").unwrap() + MDL0_INFO;
    let mut more = file.clone();
    put32(&mut more, info + 0x1C, 1000);
    let plain = check_costume(&more).unwrap();
    assert_eq!(plain.memory() - empty.memory(), 136_000);
    more[info + 0x21] = 1;
    assert_eq!(check_costume(&more).unwrap().memory() - empty.memory(), 184_000);
    // Peach's limit: her file is within it, but not with so many matrices.
    put32(&mut more, info + 0x1C, 10_000);
    assert!(matches!(check_costume_for(&more, 13), Err(Refusal::ModelTooLarge(n)) if n > 1_840_000));
    let name = more.windows(6).position(|w| w == b"Model\0").unwrap();
    more[name..name + 5].copy_from_slice(b"MyShd");
    assert!(check_costume_for(&more, 13).is_ok());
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
