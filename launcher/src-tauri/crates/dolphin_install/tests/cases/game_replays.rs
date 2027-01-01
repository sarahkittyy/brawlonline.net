//! P+'s own replays in a Brawl save's collect.vff.

use crate::support::{exists, join, names, read, write, TempDir};
use ppo_dolphin_install::brawl_save::brawl_save_dir;
use ppo_dolphin_install::game_replays::*;

const SIZE: usize = 14_630_912;
const CLUSTER: usize = 512;
const FAT: usize = 57_344;
const ROOT: usize = 32 + 2 * FAT;
const DATA: usize = ROOT + 4096;
const END: usize = 2 + (SIZE - DATA) / CLUSTER;

/// A collect.vff as the game makes it: the folders al, rp and st in clusters 2 to 4.
struct Volume {
    bytes: Vec<u8>,
    next: usize,
    /// The clusters of the rp folder, and its entries so far.
    folder: Vec<usize>,
    entries: Vec<u8>,
}

fn entry(short: &[u8; 11], attributes: u8, cluster: usize, size: usize) -> Vec<u8> {
    let mut e = short.to_vec();
    e.push(attributes);
    e.resize(26, 0);
    e.extend((cluster as u16).to_le_bytes());
    e.extend((size as u32).to_le_bytes());
    e
}

impl Volume {
    fn new() -> Volume {
        let mut bytes = vec![0; SIZE];
        bytes[..14].copy_from_slice(b"VFF \xfe\xff\x01\x00\x00\xdf\x40\x00\x00\x20");
        let mut v = Volume { bytes, next: 5, folder: vec![3], entries: Vec::new() };
        let root: Vec<u8> = [(b"AL         ", 2), (b"RP         ", 3), (b"ST         ", 4)].iter().flat_map(|(n, c)| entry(n, 0x10, *c, 0)).collect();
        v.bytes[ROOT..ROOT + root.len()].copy_from_slice(&root);
        v.link(0, 0xfff0);
        for c in 1..5 {
            v.link(c, 0xffff);
        }
        v
    }
    fn link(&mut self, cluster: usize, to: usize) {
        for fat in [32, 32 + FAT] {
            self.bytes[fat + cluster * 2..][..2].copy_from_slice(&(to as u16).to_le_bytes());
        }
    }
    fn cluster(&mut self) -> usize {
        self.next += 1;
        self.link(self.next - 1, 0xffff);
        self.next - 1
    }
    fn add(&mut self, name: &str, data: &[u8]) {
        let chain: Vec<usize> = data.chunks(CLUSTER).map(|part| {
            let c = self.cluster();
            self.bytes[DATA + (c - 2) * CLUSTER..][..part.len()].copy_from_slice(part);
            c
        }).collect();
        for pair in chain.windows(2) {
            self.link(pair[0], pair[1]);
        }
        let mut units: Vec<u16> = name.encode_utf16().collect();
        let parts = units.len().div_ceil(13);
        if units.len() % 13 != 0 {
            units.push(0);
        }
        units.resize(parts * 13, 0xffff);
        for (i, part) in units.chunks(13).enumerate().rev() {
            let b: Vec<u8> = part.iter().flat_map(|u| u.to_le_bytes()).collect();
            self.entries.push(i as u8 + 1 + if i + 1 == parts { 0x40 } else { 0 });
            self.entries.extend(&b[..10]);
            self.entries.extend([0x0f, 0, 0]);
            self.entries.extend(&b[10..22]);
            self.entries.extend([0, 0]);
            self.entries.extend(&b[22..]);
        }
        self.entries.extend(entry(b"RP_261~1BIN", 0x20, chain.first().copied().unwrap_or(0), data.len()));
        while self.folder.len() * CLUSTER < self.entries.len() {
            let c = self.cluster();
            self.link(*self.folder.last().unwrap(), c);
            self.folder.push(c);
        }
        for (part, &c) in self.entries.chunks(CLUSTER).zip(&self.folder) {
            self.bytes[DATA + (c - 2) * CLUSTER..][..part.len()].copy_from_slice(part);
        }
    }
    fn free_clusters(bytes: &[u8]) -> usize {
        assert_eq!(bytes[32..32 + FAT], bytes[32 + FAT..ROOT], "the two tables differ");
        (2..END).filter(|c| bytes[32 + c * 2..][..2] == [0, 0]).count()
    }
}

fn name(i: usize) -> String {
    format!("rp_2612{:02}_{:02}{:02}_07.bin", 1 + i / 1440, i / 60 % 24, i % 60)
}

fn replay(i: usize) -> Vec<u8> {
    (0..60_000 + i).map(|b| (b * 7 + i) as u8).collect()
}

struct Rig(TempDir);

impl Rig {
    fn new(bytes: &[u8]) -> Rig {
        let rig = Rig(TempDir::new("game-replays-"));
        write(&rig.vff(), bytes);
        rig
    }
    fn user(&self) -> String {
        self.0.join(&["User"])
    }
    fn nand(&self) -> String {
        self.0.join(&["User", "Wii"])
    }
    fn vff(&self) -> String {
        join(&[&brawl_save_dir(&self.nand()), "collect.vff"])
    }
    fn kept(&self) -> String {
        self.0.join(&["User", "ReplayData"])
    }
    async fn run(&self) -> Option<MovedReplays> {
        make_room_for_replays(&self.user(), &self.nand()).await.unwrap()
    }
}

/// The bytes of the replay folder.
fn folder(v: &Volume, bytes: &[u8]) -> Vec<u8> {
    v.folder.iter().flat_map(|c| bytes[DATA + (c - 2) * CLUSTER..][..CLUSTER].to_vec()).collect()
}

#[tokio::test]
async fn moves_the_oldest_replays_out_when_there_are_too_many() {
    let mut v = Volume::new();
    v.add("rp_000001_sample.bin", b"not one P+ saved");
    for i in 0..140 {
        // (From EmissaryRecomp, whose clock starts in 2000: the newest, whatever their names say.)
        v.add(&if i < 130 { name(i) } else { format!("rp_000101_0037_{i}.bin", i = i - 100) }, &replay(i)[..20_000]);
    }
    let rig = Rig::new(&v.bytes);
    assert!(Volume::free_clusters(&v.bytes) * CLUSTER > LOW_FREE_BYTES);

    let moved = rig.run().await.unwrap();
    assert_eq!((moved.moved, moved.left), (90, KEPT_REPLAYS));
    assert_eq!(names(&rig.kept()), (0..90).map(name).collect::<Vec<_>>());
    let after = read(&rig.vff());
    // The entries left follow one another, with nothing after them: the sample's and the 50 replays'.
    let (was, is) = (folder(&v, &v.bytes), folder(&v, &after));
    let (sample, entries) = (3 * 32, 3 * 32);
    assert!(is[..sample] == was[..sample]);
    assert!(is[sample..sample + 50 * entries] == was[sample + 90 * entries..sample + 140 * entries]);
    assert!(is[sample + 50 * entries..].iter().all(|&b| b == 0));
    assert_eq!(rig.run().await, None);
}

#[tokio::test]
async fn moves_the_oldest_replays_out_of_a_nearly_full_save() {
    let mut v = Volume::new();
    for i in 0..95 {
        v.add(&name(i), &[replay(i), replay(i)].concat());
    }
    let rig = Rig::new(&v.bytes);
    assert!(Volume::free_clusters(&v.bytes) * CLUSTER < LOW_FREE_BYTES);

    let moved = rig.run().await.unwrap();
    let after = read(&rig.vff());
    assert_eq!(after.len(), SIZE);
    assert_eq!(moved.free_bytes, Volume::free_clusters(&after) * CLUSTER);
    assert!(moved.free_bytes >= TARGET_FREE_BYTES && moved.left <= KEPT_REPLAYS);
    assert_eq!(names(&rig.kept()), (0..moved.moved).map(name).collect::<Vec<_>>());
    for i in 0..moved.moved {
        assert!(read(&join(&[&rig.kept(), &name(i)])) == [replay(i), replay(i)].concat(), "{i}");
    }
    assert!(!exists(&format!("{}.writing", rig.vff())));
    // The others' data is where it was: only table and folder entries changed.
    let folder: Vec<std::ops::Range<usize>> = v.folder.iter().map(|c| DATA + (c - 2) * CLUSTER..DATA + (c - 1) * CLUSTER).collect();
    assert!((DATA..SIZE).filter(|at| !folder.iter().any(|f| f.contains(at))).all(|at| after[at] == v.bytes[at]));
    assert_eq!(rig.run().await, None);
}

#[tokio::test]
async fn only_reads_a_save_with_few_replays_and_enough_room() {
    let mut v = Volume::new();
    for i in 0..MOST_REPLAYS {
        v.add(&name(i), &replay(i));
    }
    let rig = Rig::new(&v.bytes);
    assert_eq!(rig.run().await, None);
    assert!(read(&rig.vff()) == v.bytes && !exists(&rig.kept()));
}

#[tokio::test]
async fn keeps_both_of_two_replays_of_one_name() {
    let mut v = Volume::new();
    for i in 0..200 {
        v.add(&name(i), &replay(i));
    }
    let rig = Rig::new(&v.bytes);
    write(&join(&[&rig.kept(), &name(0)]), b"an older game's");
    write(&join(&[&rig.kept(), &name(1)]), replay(1));
    rig.run().await.unwrap();
    assert_eq!(read(&join(&[&rig.kept(), &name(0)])), b"an older game's");
    assert!(read(&join(&[&rig.kept(), &name(0).replace(".bin", "-1.bin")])) == replay(0));
    assert!(!exists(&join(&[&rig.kept(), &name(1).replace(".bin", "-1.bin")])));
}

#[tokio::test]
async fn leaves_a_damaged_or_unknown_file_alone() {
    let mut v = Volume::new();
    for i in 0..200 {
        v.add(&name(i), &replay(i));
    }
    // The oldest replay's chain leads back to itself.
    v.link(6, 5);
    let rig = Rig::new(&v.bytes);
    make_room_for_replays(&rig.user(), &rig.nand()).await.unwrap_err();
    assert!(read(&rig.vff()) == v.bytes);

    for bytes in [&b""[..], b"VFF ", &v.bytes[..SIZE - 1], &vec![0xff; SIZE]] {
        write(&rig.vff(), bytes);
        assert_eq!(rig.run().await, None);
        assert!(read(&rig.vff()) == bytes);
    }
    std::fs::remove_file(rig.vff()).unwrap();
    assert_eq!(rig.run().await, None);
}
