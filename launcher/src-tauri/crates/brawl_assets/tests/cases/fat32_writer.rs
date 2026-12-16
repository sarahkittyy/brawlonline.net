//! The FAT32 volume writer.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use ppo_brawl_assets::fat32::{read_at, write_at, FatImage};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::testing::fat_image::{build_fat, make_empty_fat32_image, pattern, BuildFat, EmptyFat32, Node};

use crate::common::{sha256, TempDir};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn next_file(tmp: &TempDir) -> PathBuf {
    tmp.join(&format!("img-{}.raw", COUNTER.fetch_add(1, Ordering::Relaxed)))
}

fn fs_info_free(file: &Path, partitioned: bool) -> u32 {
    let fh = std::fs::File::open(file).unwrap();
    let mut buf = [0u8; 512];
    read_at(&fh, &mut buf, (if partitioned { 2048 * 512 } else { 0 }) + 512).unwrap();
    u32::from_le_bytes(buf[0x1e8..0x1ec].try_into().unwrap())
}

fn plugin() -> Vec<u8> {
    pattern(18_500, 3)
}
const LONG_NAME: &str = "A long file name with spaces (and more).bin";

const CONFIGS: [EmptyFat32; 3] = [
    EmptyFat32 { partitioned: false, clusters: 66000, sectors_per_cluster: 1 },
    EmptyFat32 { partitioned: true, clusters: 66000, sectors_per_cluster: 1 },
    EmptyFat32 { partitioned: false, clusters: 66000, sectors_per_cluster: 4 },
];

fn names(entries: &[ppo_brawl_assets::fat32::FatDirEntry]) -> Vec<&str> {
    entries.iter().map(|e| e.name.as_str()).collect()
}

// describe.each: "FAT32 writer (partitioned: $partitioned, $sectorsPerCluster sectors per cluster)"

#[test]
fn creates_nested_directories_and_files_with_long_names_the_reader_sees_them_byte_identical() {
    let tmp = TempDir::new("fat32-writer-");
    for cfg in CONFIGS {
        let file = next_file(&tmp);
        make_empty_fat32_image(&file, cfg).unwrap();
        let mut vol = Fat32Volume::open_with(&file, true).unwrap();
        vol.write_file("/Project+/pf/plugins/PPOnline.rel", &plugin()).unwrap();
        vol.write_file(&format!("/Project+/pf/plugins/{LONG_NAME}"), b"long").unwrap();
        vol.write_file("/SHORT.TXT", b"short").unwrap();
        vol.write_file("/empty.dat", b"").unwrap();
        // 13 and 26 UTF-16 units: long names without a terminator
        vol.write_file("/thirteen_char", b"13").unwrap();
        vol.write_file("/twenty-six characters.binx", b"26").unwrap();
        vol.write_file("/Unicod\u{e9} \u{ff}.txt", b"u").unwrap();
        vol.flush().unwrap();
        assert_eq!(vol.check(), Vec::<String>::new());
        let free = vol.free_clusters();
        vol.close().unwrap();

        assert_eq!(fs_info_free(&file, cfg.partitioned), free);

        let mut reader = FatImage::open(&file).unwrap();
        assert_eq!(reader.read_file("/Project+/pf/plugins/PPOnline.rel").unwrap(), plugin());
        assert_eq!(reader.read_file(&format!("/project+/PF/Plugins/{}", LONG_NAME.to_uppercase())).unwrap(), b"long");
        assert_eq!(reader.read_file("/short.txt").unwrap(), b"short");
        assert_eq!(reader.read_file("/empty.dat").unwrap().len(), 0);
        assert_eq!(reader.read_file("/thirteen_char").unwrap(), b"13");
        assert_eq!(reader.read_file("/twenty-six characters.binx").unwrap(), b"26");
        assert_eq!(reader.read_file("/Unicod\u{e9} \u{ff}.txt").unwrap(), b"u");
        let root = reader.readdir("/").unwrap();
        assert_eq!(
            names(&root),
            ["Project+", "SHORT.TXT", "empty.dat", "thirteen_char", "twenty-six characters.binx", "Unicod\u{e9} \u{ff}.txt"]
        );
        let plugins = reader.readdir("/Project+/pf/plugins").unwrap();
        assert_eq!(names(&plugins), ["PPOnline.rel", LONG_NAME]);
        assert_eq!(plugins[0].short_name, "PPONLI~1.REL");
        reader.close().unwrap();
    }
}

#[test]
fn replaces_an_existing_file_without_leaking_clusters() {
    let tmp = TempDir::new("fat32-writer-");
    for cfg in CONFIGS {
        let file = next_file(&tmp);
        make_empty_fat32_image(&file, cfg).unwrap();
        let mut vol = Fat32Volume::open_with(&file, true).unwrap();
        let free_at_start = vol.free_clusters();
        vol.write_file("/Project+/pf/plugins/PPOnline.rel", &plugin()).unwrap();
        vol.close().unwrap();

        let mut vol = Fat32Volume::open_with(&file, true).unwrap();
        let smaller = pattern(700, 9);
        vol.write_file("/Project+/pf/plugins/PPOnline.rel", &smaller).unwrap();
        vol.flush().unwrap();
        assert_eq!(vol.check(), Vec::<String>::new());
        let cs = vol.cluster_size() as usize;
        // three directories (Project+, pf, plugins) + the file
        let expected_free = free_at_start - 3 - smaller.len().div_ceil(cs) as u32;
        assert_eq!(vol.free_clusters(), expected_free);
        let plugins = vol.lookup("/Project+/pf/plugins").unwrap().unwrap();
        assert_eq!(vol.list_dir(plugins.first_cluster).unwrap().len(), 1);
        vol.close().unwrap();

        let mut reader = FatImage::open(&file).unwrap();
        assert_eq!(reader.read_file("/Project+/pf/plugins/PPOnline.rel").unwrap(), smaller);
        reader.close().unwrap();
        assert_eq!(fs_info_free(&file, cfg.partitioned), expected_free);
    }
}

#[test]
fn grows_a_directory_past_one_cluster() {
    let tmp = TempDir::new("fat32-writer-");
    for cfg in CONFIGS {
        let file = next_file(&tmp);
        make_empty_fat32_image(&file, cfg).unwrap();
        let mut vol = Fat32Volume::open_with(&file, true).unwrap();
        let wanted: Vec<String> = (0..60).map(|i| format!("replay file number {i}.rep")).collect();
        for n in &wanted {
            vol.write_file(&format!("/Project+/rp/{n}"), n.as_bytes()).unwrap();
        }
        vol.flush().unwrap();
        assert_eq!(vol.check(), Vec::<String>::new());
        vol.close().unwrap();
        let mut reader = FatImage::open(&file).unwrap();
        assert_eq!(names(&reader.readdir("/Project+/rp").unwrap()), wanted);
        assert_eq!(
            reader.read_file("/Project+/rp/replay file number 59.rep").unwrap(),
            b"replay file number 59.rep"
        );
        reader.close().unwrap();
    }
}

// describe: "FAT32 writer on a populated image"

fn tree(with_deleted: bool) -> Vec<Node> {
    let mut menu2 = Vec::new();
    if with_deleted {
        menu2.push(Node::file("old_file.pac", b"deleted".to_vec()).deleted());
    }
    menu2.push(Node::file("mu_menumain.pac", pattern(1300, 7)).fragment());
    menu2.push(Node::file("A.BIN", b"small file".to_vec()));
    let mut nodes = vec![Node::dir("Project+", vec![Node::dir("pf", vec![Node::dir("menu2", menu2)])])];
    nodes.extend((0..20).map(|i| Node::file(&format!("file number {i}.dat"), format!("#{i}").into_bytes())));
    nodes
}

// it.each([false, true]): "adds and replaces files next to existing ones (partitioned: %s)"
#[test]
fn adds_and_replaces_files_next_to_existing_ones() {
    let tmp = TempDir::new("fat32-writer-");
    for partitioned in [false, true] {
        let file = next_file(&tmp);
        std::fs::write(&file, build_fat(&BuildFat { fat: 32, partitioned, tree: tree(false) })).unwrap();
        let mut vol = Fat32Volume::open_with(&file, true).unwrap();
        assert_eq!(vol.check(), Vec::<String>::new());
        let replacement = pattern(3000, 11);
        vol.write_file("/Project+/pf/menu2/mu_menumain.pac", &replacement).unwrap();
        vol.write_file("/Project+/pf/plugins/PPOnline.rel", &plugin()).unwrap();
        assert!(vol.delete("/file number 3.dat").unwrap());
        assert!(!vol.delete("/missing.dat").unwrap());
        vol.flush().unwrap();
        assert_eq!(vol.check(), Vec::<String>::new());
        vol.close().unwrap();

        let mut reader = FatImage::open(&file).unwrap();
        assert_eq!(reader.read_file("/Project+/pf/menu2/mu_menumain.pac").unwrap(), replacement);
        assert_eq!(reader.read_file("/Project+/pf/menu2/a.bin").unwrap(), b"small file");
        assert_eq!(sha256(&reader.read_file("/Project+/pf/plugins/PPOnline.rel").unwrap()), sha256(&plugin()));
        assert!(!reader.exists("/file number 3.dat").unwrap());
        assert_eq!(reader.read_file("/file number 19.dat").unwrap(), b"#19");
        reader.close().unwrap();
    }
}

#[test]
fn reports_lost_chains_and_shared_clusters() {
    let tmp = TempDir::new("fat32-writer-");
    let file = next_file(&tmp);
    // The builder allocates clusters for the deleted entry: a lost chain.
    std::fs::write(&file, build_fat(&BuildFat { fat: 32, partitioned: false, tree: tree(true) })).unwrap();
    let mut vol = Fat32Volume::open_with(&file, true).unwrap();
    assert_eq!(vol.check(), ["1 allocated clusters are not reachable (lost chains)"]);
    // Point A.BIN at mu_menumain.pac's clusters.
    let big = vol.lookup("/Project+/pf/menu2/mu_menumain.pac").unwrap().unwrap();
    let small = vol.lookup("/Project+/pf/menu2/A.BIN").unwrap().unwrap();
    vol.close().unwrap();
    {
        let fh = std::fs::OpenOptions::new().read(true).write(true).open(&file).unwrap();
        let slot = small.slot_offsets[small.slot_offsets.len() - 1];
        let b = ((big.first_cluster & 0xffff) as u16).to_le_bytes();
        write_at(&fh, &b, slot as u64 + 26).unwrap();
    }
    let mut vol = Fat32Volume::open(&file).unwrap();
    let problems = vol.check();
    vol.close().unwrap();
    // /A\.BIN: cluster 0x[0-9a-f]+ shared with/
    assert!(
        problems.iter().any(|p| {
            p.split_once("A.BIN: cluster 0x").is_some_and(|(_, rest)| {
                let digits = rest.chars().take_while(|c| matches!(c, '0'..='9' | 'a'..='f')).count();
                digits > 0 && rest[digits..].starts_with(" shared with")
            })
        }),
        "{problems:?}"
    );
    assert!(problems.iter().any(|p| p.contains("A.BIN: chain 3 clusters, size needs 1")), "{problems:?}");
}

// describe: "FAT32 writer errors"

#[test]
fn refuses_to_write_a_read_only_volume_and_non_fat32_images() {
    let tmp = TempDir::new("fat32-writer-");
    let file = next_file(&tmp);
    make_empty_fat32_image(&file, EmptyFat32::default()).unwrap();
    let mut vol = Fat32Volume::open(&file).unwrap();
    assert!(vol.write_file("/x.bin", b"x").unwrap_err().is_fat());
    vol.close().unwrap();

    let fat16 = next_file(&tmp);
    std::fs::write(&fat16, build_fat(&BuildFat { fat: 16, partitioned: false, tree: Vec::new() })).unwrap();
    assert!(Fat32Volume::open(&fat16).unwrap_err().is_fat());
    let zeros = next_file(&tmp);
    std::fs::write(&zeros, vec![0u8; 4096]).unwrap();
    assert!(Fat32Volume::open(&zeros).unwrap_err().is_fat());
}

#[test]
fn rejects_invalid_names_and_reports_a_full_card() {
    let tmp = TempDir::new("fat32-writer-");
    let file = next_file(&tmp);
    make_empty_fat32_image(&file, EmptyFat32 { clusters: 65530, ..EmptyFat32::default() }).unwrap();
    let mut vol = Fat32Volume::open_with(&file, true).unwrap();
    let message = |r: ppo_brawl_assets::Result<()>| r.unwrap_err().message;
    assert!(message(vol.write_file("/bad:name.txt", b"x")).contains("invalid file name"));
    assert!(message(vol.write_file("/dir/bad\u{1}.txt", b"x")).contains("invalid file name"));
    assert!(message(vol.write_file("/huge.bin", &vec![0u8; 65530 * 512])).contains("full"));
    vol.close().unwrap();
}
