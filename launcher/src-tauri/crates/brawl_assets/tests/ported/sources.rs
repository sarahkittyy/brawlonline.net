//! sources.test.ts, and the case of fat32.test.ts that reads a FAT image as an SD source.

use std::cell::RefCell;
use std::rc::Rc;

use ppo_brawl_assets::fat32::{BufferReader, FatImage};
use ppo_brawl_assets::node_path;
use ppo_brawl_assets::sources::{
    read_layered, resolve_disc_root, sd_name_variants, DiscFolderSource, DiscIsoOptions, DiscIsoSource, ExecError,
    ExecOutput, GameFileSource, SdSource,
};
use ppo_brawl_assets::testing::fat_image::{build_fat, pattern, BuildFat, Node};

use crate::common::{path_text as text, write_under, FakeSource, TempDir};

fn rev1(tmp: &TempDir) -> String {
    let disc = tmp.join("rev1");
    write_under(&disc.join("DATA").join("files").join("system").join("x.bin"), b"x");
    write_under(&disc.join("DATA").join("files").join("menu2").join("a_en.pac"), b"disc");
    text(&disc)
}

// describe: "sources"

#[test]
fn maps_disc_names_to_p_sd_names() {
    assert_eq!(sd_name_variants("menu2/mu_menumain_en.pac"), ["menu2/mu_menumain.pac", "menu2/mu_menumain_en.pac"]);
    assert_eq!(sd_name_variants("/menu/common/StockFaceTex_en.brres")[0], "menu/common/StockFaceTex.brres");
    assert_eq!(sd_name_variants("system/font/font_latin1.arc"), ["system/font/font_latin1.arc"]);
}

#[test]
fn finds_the_files_root_of_an_extracted_disc() {
    let tmp = TempDir::new("brawl-sources-test-");
    let disc = rev1(&tmp);
    assert_eq!(resolve_disc_root(&disc).unwrap(), node_path::join(&[&disc, "DATA", "files"]));
    assert_eq!(
        resolve_disc_root(&node_path::join(&[&disc, "DATA"])).unwrap(),
        node_path::join(&[&disc, "DATA", "files"])
    );
    assert!(resolve_disc_root(&text(&tmp.join("nothing"))).is_err());
    let mut src = DiscFolderSource::open(&disc).unwrap();
    assert_eq!(src.read("menu2/a_en.pac").unwrap().unwrap().as_slice(), b"disc");
    assert_eq!(src.read("menu2/missing.pac").unwrap(), None);
}

#[test]
fn prefers_the_sd_copy_over_the_disc_copy() {
    let tmp = TempDir::new("brawl-sources-test-");
    let disc = rev1(&tmp);
    let mut src = DiscFolderSource::open(&disc).unwrap();
    let mut sd = FakeSource::sd("fake", &[("menu2/a.pac", b"pplus".to_vec())]);
    let hits = read_layered(&mut src, Some(&mut sd), "menu2/a_en.pac").unwrap();
    let shown: Vec<String> =
        hits.iter().map(|h| format!("{}:{}:{}", h.origin, h.path, String::from_utf8_lossy(&h.data))).collect();
    assert_eq!(shown, ["sd:menu2/a.pac:pplus", "disc:menu2/a_en.pac:disc"]);
    assert_eq!(read_layered(&mut src, None, "menu2/a_en.pac").unwrap().len(), 1);
}

#[test]
fn drives_dolphintool_to_extract_single_files_from_an_iso() {
    let tmp = TempDir::new("brawl-sources-test-");
    let iso = text(&tmp.join("game.iso"));
    let tool = text(&tmp.join("DolphinTool.exe"));
    write_under(tmp.join("game.iso").as_path(), b"iso");
    write_under(tmp.join("DolphinTool.exe").as_path(), b"");
    let calls: Rc<RefCell<Vec<Vec<String>>>> = Rc::default();
    let seen = Rc::clone(&calls);
    let exec = move |_file: &str, args: &[String]| {
        seen.borrow_mut().push(args.to_vec());
        let out = &args[args.iter().position(|a| a == "-o").unwrap() + 1];
        let single = &args[args.iter().position(|a| a == "-s").unwrap() + 1];
        if single == "/menu2/missing.pac" {
            return Err(ExecError {
                message: "exit 1".to_string(),
                stdout: Some(String::new()),
                stderr: Some(
                    "Error: No file/folder was extracted. Maybe you misspelled your specified partition?".to_string(),
                ),
            });
        }
        let mut parts = vec![out.as_str(), "DATA", "files"];
        parts.extend(single.split('/').filter(|s| !s.is_empty()));
        write_under(std::path::Path::new(&node_path::join(&parts)), format!("content of {single}").as_bytes());
        Ok(ExecOutput::default())
    };
    let mut src = DiscIsoSource::open(DiscIsoOptions {
        iso_path: iso.clone(),
        dolphin_tool_path: tool,
        tmp_dir: None,
        exec: Some(Box::new(exec)),
    })
    .unwrap();
    assert_eq!(src.read("menu2/sc_title_en.pac").unwrap().unwrap().as_slice(), b"content of /menu2/sc_title_en.pac");
    // Cached: a second read does not run DolphinTool again.
    src.read("menu2/sc_title_en.pac").unwrap();
    assert_eq!(src.read("menu2/missing.pac").unwrap(), None);
    let calls = calls.borrow();
    assert_eq!(calls.len(), 2);
    for wanted in ["extract", "-i", iso.as_str(), "-p", "DATA", "-s", "/menu2/sc_title_en.pac", "-q"] {
        assert!(calls[0].iter().any(|a| a == wanted), "{wanted} in {:?}", calls[0]);
    }
    src.close().unwrap();
}

#[test]
fn reports_dolphintool_failures_other_than_a_missing_file() {
    let tmp = TempDir::new("brawl-sources-test-");
    write_under(tmp.join("game2.iso").as_path(), b"iso");
    write_under(tmp.join("DolphinTool2.exe").as_path(), b"");
    let exec = |_file: &str, _args: &[String]| {
        Err(ExecError {
            message: "boom".to_string(),
            stdout: Some(String::new()),
            stderr: Some("Error: unable to open disc image".to_string()),
        })
    };
    let mut src = DiscIsoSource::open(DiscIsoOptions {
        iso_path: text(&tmp.join("game2.iso")),
        dolphin_tool_path: text(&tmp.join("DolphinTool2.exe")),
        tmp_dir: None,
        exec: Some(Box::new(exec)),
    })
    .unwrap();
    let err = src.read("menu2/x.pac").unwrap_err();
    assert!(err.message.contains("unable to open disc image"), "{}", err.message);
    src.close().unwrap();
}

// fat32.test.ts, describe.each: "FAT$fat image (partitioned: $partitioned)"

#[test]
fn serves_as_an_sd_source_rooted_at_project_pf() {
    // three clusters, stored out of order
    let big = pattern(1300, 7);
    for (fat, partitioned) in [(32, true), (32, false), (16, true)] {
        let mut tree = vec![
            Node::dir(
                "Project+",
                vec![Node::dir(
                    "pf",
                    vec![Node::dir(
                        "menu2",
                        vec![
                            Node::file("old_file.pac", b"deleted".to_vec()).deleted(),
                            Node::file("mu_menumain.pac", big.clone()).fragment(),
                            Node::file("A.BIN", b"small file".to_vec()),
                            Node::file("empty.dat", Vec::new()),
                        ],
                    )],
                )],
            ),
            Node::file("readme.txt", b"lower".to_vec()).lower_case(),
        ];
        tree.extend((0..20).map(|i| Node::file(&format!("file number {i}.dat"), format!("#{i}").into_bytes())));
        let img = build_fat(&BuildFat { fat, partitioned, tree });
        let mut sd = SdSource::from_fat(FatImage::from_reader(BufferReader::new(img)).unwrap());
        assert_eq!(sd.read("menu2/mu_menumain.pac").unwrap().unwrap().as_slice(), big.as_slice());
        assert_eq!(sd.read("menu2/missing.pac").unwrap(), None);
        assert_eq!(sd.read("menu2").unwrap(), None);
        sd.close().unwrap();
    }
}
