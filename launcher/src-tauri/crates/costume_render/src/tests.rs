//! On a costume made here, and on damaged ones: no file may end in a panic, or take forever.

use crate::bytes::{is_packed, unpack};
use crate::{render, BP, CSP, STC};
use std::time::{Duration, Instant};

/// A file being written, its offsets put in as it grows.
struct File(Vec<u8>);

impl File {
    fn put(&mut self, at: usize, v: i64) {
        self.0[at..at + 4].copy_from_slice(&(v as i32).to_be_bytes());
    }
    fn u16(&mut self, v: usize) {
        self.0.extend((v as u16).to_be_bytes());
    }
    fn f32s(&mut self, of: &[f32]) {
        of.iter().for_each(|v| self.0.extend(v.to_be_bytes()));
    }
    fn space(&mut self, n: usize) -> usize {
        self.0.resize(self.0.len().next_multiple_of(4) + n, 0);
        self.0.len() - n
    }
    /// A group with entries of these names; answers it and where each entry is.
    fn group(&mut self, names: &[&str]) -> (usize, Vec<usize>) {
        let group = self.space(24 + 16 * names.len());
        self.put(group + 4, names.len() as i64);
        let entries: Vec<usize> = (0..names.len()).map(|i| group + 24 + 16 * i).collect();
        for (entry, name) in entries.iter().zip(names) {
            let at = self.0.len();
            self.0.extend(name.bytes());
            self.0.push(0);
            self.put(entry + 8, (at - group) as i64);
        }
        (group, entries)
    }
    fn point(&mut self, group: usize, entry: usize, to: usize) {
        self.put(entry + 12, to as i64 - group as i64);
    }
}

/// A Mario's file: a ball of `rings` x 2 `rings` squares, all of them in one primitive, around the bone HeadN.
fn ball(rings: usize) -> Vec<u8> {
    ball_with_head(rings, 0.0)
}

/// The same, the matrix of HeadN `up` above its own numbers.
fn ball_with_head(rings: usize, up: f32) -> Vec<u8> {
    let mut f = File(b"bres".to_vec());
    f.0.resize(16, 0);
    f.0[13] = 16;
    f.space(8);
    let (top, folders) = f.group(&["3DModels(NW4R)"]);
    assert_eq!(top, 24, "the root block, and its group after it");
    let (models, entries) = f.group(&["FitMario00"]);
    f.point(top, folders[0], models);
    let m = f.space(16 + 44 + 4 + 0x40);
    f.point(models, entries[0], m);
    f.0[m..m + 4].copy_from_slice(b"MDL0");
    f.put(m + 8, 9);
    let header = m + 64;
    let section = |f: &mut File, i: usize, group: usize| f.put(m + 16 + 4 * i, (group - m) as i64);

    let (bones, entries) = f.group(&["TopN", "HeadN"]);
    section(&mut f, 1, bones);
    let mut above = 0;
    for (i, &entry) in entries.iter().enumerate() {
        let bone = f.space(0xD0);
        f.point(bones, entry, bone);
        f.put(bone + 12, i as i64);
        f.put(bone + 20, 0x100);
        f.put(bone + 0x5C, if i == 0 { 0 } else { above as i64 - bone as i64 });
        for k in [0, 5, 10] {
            f.put(bone + 0x70 + 4 * k, i64::from(1f32.to_bits()));
        }
        f.put(bone + 0x70 + 4 * 7, if i == 0 { 0 } else { i64::from(up.to_bits()) });
        above = bone;
    }
    let links = f.space(12);
    f.put(header + 0x24, (links - header) as i64);
    f.put(links, 2);
    f.put(links + 8, 1);

    let across = 2 * rings + 1;
    let mut points = Vec::new();
    for row in 0..=rings {
        for column in 0..across {
            let (up, around) = (row as f32 / rings as f32 * 3.14, column as f32 / rings as f32 * 3.14);
            points.push([up.sin() * around.cos(), up.cos(), up.sin() * around.sin()]);
        }
    }
    for (i, size) in [(2, 3.0), (3, 1.0)] {
        let (group, entries) = f.group(&["List"]);
        section(&mut f, i, group);
        let list = f.space(0x20);
        f.point(group, entries[0], list);
        f.put(list + 8, 0x20);
        f.put(list + 0x18, 4);
        f.0[list + 0x1D] = 12;
        f.0[list + 0x1E..list + 0x20].copy_from_slice(&(points.len() as u16).to_be_bytes());
        points.iter().for_each(|p| f.f32s(&p.map(|v| v * size)));
    }
    let (materials, entries) = f.group(&["Skin"]);
    section(&mut f, 6, materials);
    let material = f.space(0x600);
    f.point(materials, entries[0], material);

    let (objects, entries) = f.group(&["Ball"]);
    section(&mut f, 8, objects);
    let object = f.space(0x68);
    f.point(objects, entries[0], object);
    f.put(object + 8, 1);
    // (Positions and normals, two bytes each.)
    f.put(object + 12, 3 << 9 | 3 << 11);
    let list = f.0.len();
    f.put(object + 0x2C, (list - object - 0x24) as i64);
    f.0.push(0x80);
    f.u16(rings * 2 * rings * 4);
    for (row, column) in (0..rings).flat_map(|r| (0..2 * rings).map(move |c| (r, c))) {
        for i in [row * across + column, row * across + column + 1, (row + 1) * across + column + 1, (row + 1) * across + column] {
            f.u16(i);
            f.u16(i);
        }
    }
    f.put(object + 0x28, (f.0.len() - list) as i64);

    let (lists, entries) = f.group(&["DrawOpa"]);
    section(&mut f, 0, lists);
    let list = f.0.len();
    f.0.extend([4, 0, 0, 0, 0, 0, 1, 0, 1]);
    f.point(lists, entries[0], list);
    f.0.resize(f.0.len().next_multiple_of(32), 0);

    let mut arc = b"ARC\0".to_vec();
    arc.resize(0x60, 0);
    arc[7] = 1;
    arc[0x10..0x1A].copy_from_slice(b"FitMario00");
    arc[0x44..0x48].copy_from_slice(&(f.0.len() as u32).to_be_bytes());
    arc.extend(f.0);
    arc
}

/// How much of a picture is drawn on, of 1.
fn drawn(rgba: &[u8]) -> f32 {
    rgba.chunks_exact(4).filter(|p| p[3] > 128).count() as f32 * 4.0 / rgba.len() as f32
}

#[test]
fn a_costume_gets_its_three_pictures() {
    let made = render(&ball(12), "Mario").unwrap();
    for (picture, size) in [(&made.csp, CSP), (&made.bp, BP), (&made.stc, STC)] {
        assert_eq!((picture.width, picture.height), size);
        assert_eq!(picture.rgba.len(), (size.0 * size.1 * 4) as usize);
        assert!(drawn(&picture.rgba) > 0.15, "{size:?}: {}", drawn(&picture.rgba));
    }
}

#[test]
fn a_primitive_of_many_points_is_drawn_whole() {
    // 33,800 points in one: with the first 4,096 alone there is only the top of the ball.
    let [few, many] = [12, 65].map(|rings| render(&ball(rings), "Mario").unwrap());
    for (few, many) in [(few.csp, many.csp), (few.bp, many.bp), (few.stc, many.stc)] {
        assert!((drawn(&few.rgba) - drawn(&many.rgba)).abs() < 0.03, "{} {}", drawn(&few.rgba), drawn(&many.rgba));
    }
}

#[test]
fn a_head_is_where_the_game_puts_it() {
    let [usual, moved] = [0.0, 5.0].map(|up| render(&ball_with_head(12, up), "Mario").unwrap());
    assert!(usual.csp == moved.csp && usual.stc == moved.stc);
}

#[test]
fn what_is_no_costume_has_no_pictures() {
    let good = ball(6);
    assert!(render(&good, "Nobody").is_err());
    assert!(render(b"", "Mario").is_err());
    assert!(render(b"not a costume at all, but a text of some length", "Mario").is_err());
    // An archive in itself, and one cut short anywhere.
    assert!(render(&good[..0x60], "Mario").is_err());
    for end in (0..good.len()).step_by(good.len() / 40) {
        let _ = render(&good[..end], "Mario");
    }
}

/// The same numbers each time (xorshift).
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Where a file's resources begin.
fn tags(file: &[u8]) -> Vec<usize> {
    let tags = [b"bres", b"MDL0", b"TEX0", b"PLT0", b"CLR0"];
    (0..file.len() / 4).map(|i| i * 4).filter(|&at| tags.iter().any(|t| file[at..].starts_with(*t))).collect()
}

/// A few of the file's numbers changed to ones that are likely to hurt, half of them at the head of a resource
/// (most of a file is textures).
fn damaged(file: &[u8], tags: &[usize], dice: &mut Dice) -> Vec<u8> {
    let mut bad = file.to_vec();
    for _ in 0..1 + dice.below(12) {
        let near = (tags[dice.below(tags.len())] + dice.below(0x600)).min(bad.len() - 4) / 4 * 4;
        let at = if dice.below(2) == 0 { near } else { dice.below(bad.len() / 4) * 4 };
        let hurt = [0, 1, 0xFF, 0xFFFF, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF, 0x7F80_0000, 0xFFC0_0000, 0x4F00_0000, dice.0 as u32];
        let value = hurt[dice.below(hurt.len())];
        match dice.below(3) {
            0 => bad[at + dice.below(4)] = value as u8,
            _ => bad[at..at + 4].copy_from_slice(&value.to_be_bytes()),
        }
    }
    bad
}

#[test]
fn a_damaged_costume_ends_well() {
    let (good, mut dice) = (ball(6), Dice(0x9E37_79B9_7F4A_7C15));
    for _ in 0..60 {
        let _ = render(&damaged(&good, &tags(&good), &mut dice), "Mario");
    }
}

/// The same on real costumes: `COSTUMES=<folder of Fit<Name>NN.pac> SECONDS=60 cargo test -p costume_render --
/// --ignored --nocapture`.
#[test]
#[ignore = "needs costume files"]
fn damaged_real_costumes_end_well() {
    let folder = std::env::var("COSTUMES").unwrap();
    let time = Duration::from_secs(std::env::var("SECONDS").map_or(60, |s| s.parse().unwrap()));
    let files: Vec<(String, Vec<u8>, Vec<usize>)> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter_map(|p| {
            let name = p.file_stem()?.to_str()?.strip_prefix("Fit")?;
            let data = std::fs::read(&p).ok()?;
            let fighter = name.trim_end_matches(|c: char| c.is_ascii_digit()).to_owned();
            // (Damage in what is packed is damage to the packing, mostly.)
            let data = if is_packed(&data) { unpack(&data) } else { data };
            let tags = tags(&data);
            Some((fighter, data, tags))
        })
        .filter(|(fighter, _, tags)| crate::has_pose(fighter) && !tags.is_empty())
        .collect();
    assert!(!files.is_empty());
    let started = Instant::now();
    let results = std::thread::scope(|threads| {
        let hurt = |n: u64| {
            let files = &files;
            move || {
                let (mut dice, mut rounds, mut made, mut slowest) = (Dice(n * 0x9E37_79B9 + 1), 0, 0, Duration::ZERO);
                while started.elapsed() < time {
                    let (seed, (fighter, data, tags)) = (dice.0, &files[dice.below(files.len())]);
                    let bad = damaged(data, tags, &mut dice);
                    let began = Instant::now();
                    let Ok(result) = std::panic::catch_unwind(|| render(&bad, fighter)) else { panic!("{fighter}, dice {seed}") };
                    rounds += 1;
                    made += usize::from(result.is_ok());
                    slowest = slowest.max(began.elapsed());
                }
                (rounds, made, slowest)
            }
        };
        let threads: Vec<_> = (1..=6).map(|n| threads.spawn(hurt(n))).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect::<Vec<_>>()
    });
    println!("{} files: {results:?} (damaged, drawn all the same, the slowest)", files.len());
}
