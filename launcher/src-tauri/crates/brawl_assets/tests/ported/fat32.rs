//! fat32.test.ts

use ppo_brawl_assets::fat32::{BufferReader, FatImage};
use ppo_brawl_assets::testing::fat_image::{build_fat, pattern, BuildFat, Node};

fn big() -> Vec<u8> {
    pattern(1300, 7) // three clusters, stored out of order
}
const SMALL: &[u8] = b"small file";

fn tree() -> Vec<Node> {
    let mut nodes = vec![
        Node::dir(
            "Project+",
            vec![Node::dir(
                "pf",
                vec![Node::dir(
                    "menu2",
                    vec![
                        Node::file("old_file.pac", b"deleted".to_vec()).deleted(),
                        Node::file("mu_menumain.pac", big()).fragment(),
                        Node::file("A.BIN", SMALL.to_vec()),
                        Node::file("empty.dat", Vec::new()),
                    ],
                )],
            )],
        ),
        Node::file("readme.txt", b"lower".to_vec()).lower_case(),
    ];
    nodes.extend((0..20).map(|i| Node::file(&format!("file number {i}.dat"), format!("#{i}").into_bytes())));
    nodes
}

#[derive(Clone, Copy)]
struct Cfg {
    fat: u8,
    partitioned: bool,
}

const CONFIGS: [Cfg; 3] =
    [Cfg { fat: 32, partitioned: true }, Cfg { fat: 32, partitioned: false }, Cfg { fat: 16, partitioned: true }];

fn image(cfg: Cfg) -> Vec<u8> {
    build_fat(&BuildFat { fat: cfg.fat, partitioned: cfg.partitioned, tree: tree() })
}

// describe.each: "FAT$fat image (partitioned: $partitioned)"

#[test]
fn detects_the_volume_and_lists_directories_with_long_names() {
    for cfg in CONFIGS {
        let mut fs = FatImage::from_reader(BufferReader::new(image(cfg))).unwrap();
        assert_eq!(fs.fat_type, cfg.fat);
        let root = fs.readdir("/").unwrap();
        assert_eq!(root.len(), 22);
        assert_eq!((root[0].name.as_str(), root[0].is_directory), ("Project+", true));
        assert_eq!((root[1].name.as_str(), root[1].is_directory, root[1].size), ("readme.txt", false, 5));
        assert_eq!(root[21].name, "file number 19.dat");
        let menu2 = fs.readdir("/Project+/pf/menu2").unwrap();
        assert_eq!(menu2.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["mu_menumain.pac", "A.BIN", "empty.dat"]);
    }
}

#[test]
fn reads_files_by_path_case_insensitive_short_names_fragmented_chains() {
    for cfg in CONFIGS {
        let mut fs = FatImage::from_reader(BufferReader::new(image(cfg))).unwrap();
        assert_eq!(fs.read_file("/Project+/pf/menu2/mu_menumain.pac").unwrap(), big());
        assert_eq!(fs.read_file("project+/PF/Menu2/MU_MENUMAIN.PAC").unwrap(), big());
        let short = fs.readdir("/Project+/pf/menu2").unwrap()[0].short_name.clone();
        assert!(short.contains('~'), "{short}");
        assert_eq!(fs.read_file(&format!("/Project+/pf/menu2/{short}")).unwrap(), big());
        assert_eq!(fs.read_file("/Project+/pf/menu2/a.bin").unwrap(), b"small file");
        assert_eq!(fs.read_file("/Project+/pf/menu2/empty.dat").unwrap().len(), 0);
        assert_eq!(fs.read_file("/readme.txt").unwrap(), b"lower");
        assert_eq!(fs.read_file("/file number 17.dat").unwrap(), b"#17");
        assert_eq!(fs.stat("/Project+/pf/menu2/old_file.pac").unwrap(), None);
        assert!(!fs.exists("/nope/x").unwrap());
        assert!(fs.read_file("/Project+/pf").is_err());
        assert!(fs.read_file("/missing.bin").is_err());
    }
}

/// The port's own (fat32.test.ts has no case of `readFileHead`, main's 7518f791f; tests/golden/file_head.json has many):
/// a file's first bytes are its whole file's, and a folder is no file.
#[test]
fn reads_a_file_s_head_without_the_rest() {
    for cfg in CONFIGS {
        let mut fs = FatImage::from_reader(BufferReader::new(image(cfg))).unwrap();
        let path = "/Project+/pf/menu2/mu_menumain.pac";
        for n in [1usize, 0x44, 511, 512, 513, big().len()] {
            assert_eq!(fs.read_file_head(path, n as i64).unwrap(), big()[..n]);
        }
        assert_eq!(fs.read_file_head(path, big().len() as i64 + 1).unwrap(), big());
        assert_eq!(fs.read_file_head(path, 0).unwrap(), b"");
        assert_eq!(fs.read_file_head(path, -1).unwrap(), b"");
        assert_eq!(fs.read_file_head("/Project+/pf/menu2/empty.dat", 10).unwrap(), b"");
        assert_eq!(fs.read_file_head("/Project+/pf", 4).unwrap_err().message, "FAT: no such file: /Project+/pf");
        assert_eq!(fs.read_file_head("/missing.bin", 4).unwrap_err().message, "FAT: no such file: /missing.bin");
    }
}

// "serves as an SD source rooted at /Project+/pf/" is in sources.rs, with the SD source.

// describe: "FAT error handling"

#[test]
fn rejects_images_without_a_fat_volume() {
    assert!(FatImage::from_reader(BufferReader::new(vec![0u8; 4096])).is_err());
}
