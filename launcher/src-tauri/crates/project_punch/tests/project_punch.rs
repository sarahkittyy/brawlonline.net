//! The helpers and the `ProjectPunch` store.

use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, pattern, EmptyFat32};
use ppo_common::download::{Body, FetchResponse, Transport};
use ppo_common::fetch_error::JsError;
use ppo_dolphin_install::paths::PLUGIN_SD_PATH;
use ppo_project_punch::project_punch::*;
use ppo_project_punch::types::{JobKind, JobPhase, ProjectPunchRelease, ProjectPunchState};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::sync::{Arc, Mutex};

fn sha256(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

// A codeset with BootToCSS v5.4's default case somewhere in it, ending as a codeset does.
const BOOT: [u32; 6] = [0x41a0ff84, 0x38951b54, 0x38a00000, 0x48000038, 0x38951c94, 0x38a00014];
const GCT_END: [u8; 8] = [0xf0, 0, 0, 0, 0, 0, 0, 0];

fn codeset(seed: u32) -> Vec<u8> {
    let mut b = pattern(4096, seed);
    for (i, w) in BOOT.iter().enumerate() {
        b[0x400 + i * 4..0x404 + i * 4].copy_from_slice(&w.to_be_bytes());
    }
    let n = b.len();
    b[n - 8..].copy_from_slice(&GCT_END);
    b
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn includes(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn has_menu_pad_codes(b: Option<&[u8]>) -> bool {
    b.is_some_and(|b| includes(b, menu_pad_codes_bytes()) && b[b.len() - 8..] == GCT_END)
}

/// yazl's ZipFile with `addBuffer` of each file (deflated), as a plain zip.
fn zip_of(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut parts: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for (name, data) in files {
        let offset = parts.len() as u32;
        let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(data).unwrap();
        let packed = e.finish().unwrap();
        let crc = ppo_dolphin_install::remote_zip::crc32(data, 0);
        let name = name.as_bytes();
        let mut local = vec![0u8; 30];
        local[0..4].copy_from_slice(&0x0403_4b50u32.to_le_bytes());
        local[4..6].copy_from_slice(&20u16.to_le_bytes());
        local[8..10].copy_from_slice(&8u16.to_le_bytes());
        local[14..18].copy_from_slice(&crc.to_le_bytes());
        local[18..22].copy_from_slice(&(packed.len() as u32).to_le_bytes());
        local[22..26].copy_from_slice(&(data.len() as u32).to_le_bytes());
        local[26..28].copy_from_slice(&(name.len() as u16).to_le_bytes());
        let mut header = vec![0u8; 46];
        header[0..4].copy_from_slice(&0x0201_4b50u32.to_le_bytes());
        header[4..6].copy_from_slice(&20u16.to_le_bytes());
        header[6..8].copy_from_slice(&20u16.to_le_bytes());
        header[10..12].copy_from_slice(&8u16.to_le_bytes());
        header[16..20].copy_from_slice(&crc.to_le_bytes());
        header[20..24].copy_from_slice(&(packed.len() as u32).to_le_bytes());
        header[24..28].copy_from_slice(&(data.len() as u32).to_le_bytes());
        header[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
        header[42..46].copy_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(&header);
        central.extend_from_slice(name);
        parts.extend_from_slice(&local);
        parts.extend_from_slice(name);
        parts.extend_from_slice(&packed);
    }
    let offset = parts.len() as u32;
    let mut end = vec![0u8; 22];
    end[0..4].copy_from_slice(&0x0605_4b50u32.to_le_bytes());
    end[8..10].copy_from_slice(&(files.len() as u16).to_le_bytes());
    end[10..12].copy_from_slice(&(files.len() as u16).to_le_bytes());
    end[12..16].copy_from_slice(&(central.len() as u32).to_le_bytes());
    end[16..20].copy_from_slice(&offset.to_le_bytes());
    parts.extend_from_slice(&central);
    parts.extend_from_slice(&end);
    parts
}

fn read_on_card(image: &str, p: &str) -> Option<Vec<u8>> {
    let mut fat = FatImage::open(image).unwrap();
    let out = if fat.exists(p).unwrap() { Some(fat.read_file(p).unwrap()) } else { None };
    fat.close().unwrap();
    out
}

fn write_on_card(image: &str, files: &[(&str, Vec<u8>)]) {
    let mut vol = Fat32Volume::open_with(image, true).unwrap();
    for (p, d) in files {
        vol.write_file(p, d).unwrap();
    }
    vol.close().unwrap();
}

#[derive(Clone)]
struct FakeRelease {
    tag: String,
    zip: Vec<u8>,
    digest: Option<String>,
}

struct VecBody(Option<Vec<u8>>);

impl Body for VecBody {
    fn chunk(&mut self) -> futures::future::BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        let p = self.0.take();
        Box::pin(async move {
            // A piece at a time, so a Cancel finds the download under way.
            tokio::task::yield_now().await;
            Ok(p)
        })
    }
}

fn answer(status: u16, body: Vec<u8>) -> FetchResponse {
    FetchResponse { status, status_text: String::new(), headers: vec![], body: Some(Box::new(VecBody(Some(body)))) }
}

const HOST: &str = "https://example.test/training/";

/// The pinned build's host: the zip at `HOST<tag>.zip`.
struct FakeHost {
    release: Arc<Mutex<FakeRelease>>,
    calls: Mutex<Vec<String>>,
}

impl Transport for FakeHost {
    fn fetch<'a>(&'a self, url: &'a str, _headers: &'a [(&'static str, String)]) -> ppo_common::download::BoxFuture<'a, Result<FetchResponse, JsError>> {
        self.calls.lock().unwrap().push(url.to_owned());
        let r = self.release.lock().unwrap().clone();
        let res = if url == format!("{HOST}{}.zip", r.tag) { answer(200, r.zip.clone()) } else { answer(404, Vec::new()) };
        Box::pin(async move { Ok(res) })
    }
}

/// The catalog's pin of `r`: its sha256 the zip's own unless the test says otherwise.
fn pin_of(r: &FakeRelease) -> ProjectPunchRelease {
    let sha = r.digest.clone().unwrap_or_else(|| sha256(&r.zip));
    pinned_release(&r.tag, &format!("{HOST}{}.zip", r.tag), r.zip.len() as f64, &sha).unwrap()
}

mod helpers {
    use super::*;

    #[test]
    fn points_boot_to_css_s_default_case_at_training() {
        let data = codeset(1);
        let out = patch_boot_to_training(&data).unwrap();
        assert_eq!(word(&out, 0x404), 0x38951870);
        assert_eq!(out[..0x404], data[..0x404]);
        assert_eq!(out[0x408..], data[0x408..]);
        assert_eq!(word(&data, 0x404), 0x38951b54);
        assert_eq!(patch_boot_to_training(&pattern(4096, 2)), None);
        // Patched already (an update of the kept card): found, unchanged.
        assert_eq!(patch_boot_to_training(&out), Some(out.clone()));
    }

    #[test]
    fn gives_boot_to_css_its_versus_default_back_for_training_mode_to_turn_into_training() {
        let data = codeset(1);
        let patched = patch_boot_to_training(&data).unwrap();
        assert_eq!(restore_boot_to_versus(&patched), Some(data.clone()));
        assert_eq!(restore_boot_to_versus(&data), Some(data.clone()));
        assert_eq!(restore_boot_to_versus(&pattern(4096, 2)), None);
    }

    #[test]
    fn adds_the_training_controller_codes_before_the_codeset_s_end_once() {
        let codes = menu_pad_codes_bytes();
        let data = codeset(1);
        let out = add_menu_pad_codes(&data).unwrap();
        assert_eq!(out.len(), data.len() + codes.len());
        assert_eq!(out[..data.len() - 8], data[..data.len() - 8]);
        assert!(has_menu_pad_codes(Some(&out)));
        assert_eq!(add_menu_pad_codes(&out), Some(out.clone()));
        // Not a codeset's end: left alone.
        assert_eq!(add_menu_pad_codes(&pattern(4096, 2)), None);
        // Port 1's block (decision pad 0, its pad error at 0x805BAD38): Wii Remote 4's pad (7) first,
        // port 2 the last written.
        let words: Vec<u32> = (0..codes.len() / 4).map(|i| word(codes, i * 4)).collect();
        assert_eq!(words[..12], [0x48000000, 0x805a00e0, 0xde000000, 0x80009400, 0x58010000, 0x1c, 0xde000000, 0x80009400, 0x30000024, 0, 0x285bad38, 0x00ffff00]);
        assert_eq!(words[12..18], [0x2a5baef8, 0x00ffff00, 0x14000024, 7, 0xe2000001, 0]);
        assert_eq!(words[48..54], [0x2a5bad78, 0x00ffff00, 0x14000024, 1, 0xe2000001, 0]);
        assert_eq!(words[54..56], [0xe0000000, 0x80008000]);
        assert_eq!(words.iter().filter(|w| **w == 0xe0000000).count(), 5);
        assert_eq!(words[words.len() - 2..], [0xe0000000, 0x80008000]);
    }

    #[test]
    fn lets_a_port_that_presses_a_button_take_training_s_character_select_bug_report_727() {
        let codes = menu_pad_codes_bytes();
        let all: Vec<u32> = (0..codes.len() / 4).map(|i| word(codes, i * 4)).collect();
        // After the first-port codes (4 decision pads, 8 pads each): the scene manager's pointer.
        assert_eq!(all[4 * 56..4 * 56 + 2], [0x48000000, 0x805a0060]);
        let words = &all[4 * 56..];
        // Only on sqTraining's scSelctCharacter, names compared as text.
        assert_eq!(words[12..16], [0x30000000, 0x73715472, 0x30000004, 0x61696e69]);
        assert_eq!(words[28..32], [0x30000000, 0x73635365, 0x30000004, 0x6c637443]);
        // Port 4 first (the first port holding a button wins): area 0's port and its key repeat's pad
        // mask (bug report #933), then the decision pad, then area 0 again, with no pointer check in
        // the branch, which one endif closes.
        let port4 = words.iter().position(|w| *w == 0x2a5badc2).unwrap();
        assert_eq!(
            words[port4..port4 + 22],
            [
                0x2a5badc2, 0xe0800000, 0x140001dc, 3, 0x10000008, 0x08, 0x48000000, 0x805a00e0, 0x58010000, 0x1c, 0x14000024, 3, 0x48000000, 0x805a0060, 0x58010000, 4,
                0x58010000, 0x400, 0x58010000, 0x44, 0xe2000001, 0,
            ]
        );
        // Wii Remote 4 (pad 7, gfPadStatus 0x805BAEC0) is the first branch.
        let branches = &words[48..];
        assert_eq!(branches[..6], [0x2a5baec2, 0xe0800000, 0x140001dc, 7, 0x10000008, 0x80]);
        assert_eq!(branches.iter().filter(|w| **w == 0xde000000).count(), 0);
        assert_eq!(branches.iter().filter(|w| **w == 0xe2000001).count(), 8);
        assert_eq!(words[words.len() - 2..], [0xe0000000, 0x80008000]);
    }

    #[test]
    fn lets_a_wii_remote_s_pad_play_training_bug_report_749() {
        let codes = menu_pad_codes_bytes();
        let words: Vec<u32> = (0..codes.len() / 4).map(|i| word(codes, i * 4)).collect();
        // Port 1 has no controller: Wii Remote 1 (pad 4, its pad error at 0x805BAE38) may take the
        // decision pad, before Wii Remotes 2-4 and after every GameCube port.
        assert_eq!(words[30..36], [0x2a5bae38, 0x00ffff00, 0x14000024, 4, 0xe2000001, 0]);
        // Wii Remote 1 holding a button (pad 4's +0x2) takes area 0's port and the decision pad.
        let at = words.iter().position(|w| *w == 0x2a5bae02).unwrap();
        assert_eq!(words[at..at + 12], [0x2a5bae02, 0xe0800000, 0x140001dc, 4, 0x10000008, 0x10, 0x48000000, 0x805a00e0, 0x58010000, 0x1c, 0x14000024, 4]);
        // Every pad's error and buttons are checked; nothing past pad 7.
        for pad in 0..8u32 {
            assert!(words.contains(&(0x2a5bad38 + 0x40 * pad)), "pad {pad}'s error");
            assert!(words.contains(&(0x2a5bad02 + 0x40 * pad)), "pad {pad}'s buttons");
        }
        assert!(!words.contains(&0x2a5baf38) && !words.contains(&0x2a5baf02));
        // Older launchers' codes are not in these.
        for older in older_menu_pad_codes() {
            assert!(!includes(codes, older));
        }
    }

    #[test]
    fn replaces_an_older_launcher_s_training_controller_codes_and_keeps_boost_gct_in_its_memory() {
        let codes = menu_pad_codes_bytes();
        let data = codeset(1);
        let body = &data[..data.len() - 8];
        // #749's (no tag list pad), #727's (GameCube ports only) and #613's (the first port only).
        assert_eq!(older_menu_pad_codes().len(), 3);
        for older in older_menu_pad_codes() {
            let old = [body, older, &GCT_END].concat();
            assert_eq!(add_menu_pad_codes(&old), Some([body, codes, &GCT_END].concat()));
        }
        assert!(older_menu_pad_codes()[1].starts_with(&older_menu_pad_codes()[2]));
        assert_eq!(codes.len(), older_menu_pad_codes()[0].len() + 8 * 8);
        // A codeset the codes would push past 0x80560000 is left as it is.
        let big = [pattern(MAX_BOOST_CODESET - codes.len(), 5), GCT_END.to_vec()].concat();
        assert_eq!(add_menu_pad_codes(&big), None);
        let fits = [pattern(MAX_BOOST_CODESET - codes.len() - 8, 5), GCT_END.to_vec()].concat();
        assert_eq!(add_menu_pad_codes(&fits).unwrap().len(), MAX_BOOST_CODESET);
    }

    #[test]
    fn maps_zip_entries_under_project_plus_to_the_card() {
        assert_eq!(card_path_of("Project+/pf/plugins/TrainingMode.rel").as_deref(), Some("/Project+/pf/plugins/TrainingMode.rel"));
        assert_eq!(card_path_of("ProjectPunch-1.3.1/Project+/ppunch/actions.bin").as_deref(), Some("/Project+/ppunch/actions.bin"));
        assert_eq!(card_path_of("README.md"), None);
        assert_eq!(card_path_of("Project+/../evil.rel"), None);
        assert_eq!(card_path_of("Project+/"), None);
    }

    #[test]
    fn takes_a_pinned_build_only_over_https_with_its_size_and_sha256() {
        let sha = "a".repeat(64);
        let r = pinned_release("v1.0.1-pre4", "https://example.test/t/TrainingMode.zip", 1000.0, &sha).unwrap();
        assert_eq!((r.version.as_str(), r.asset_name.as_str(), r.size, r.sha256.as_deref()), ("v1.0.1-pre4", "TrainingMode.zip", 1000.0, Some(sha.as_str())));
        assert!(pinned_release("v1", "http://192.168.0.2:18095/training/t.zip", 1000.0, &sha).is_some());
        assert!(pinned_release("v1", "file:///C:/t.zip", 1000.0, &sha).is_none());
        assert!(pinned_release("v 1", "https://example.test/t.zip", 1000.0, &sha).is_none());
        assert!(pinned_release("v1", "https://example.test/t.zip", 0.0, &sha).is_none());
        assert!(pinned_release("v1", "https://example.test/t.zip", 17.0 * 1024.0 * 1024.0, &sha).is_none());
        assert!(pinned_release("v1", "https://example.test/t.zip", 1000.0, &"A".repeat(64)).is_none());
        assert!(pinned_release("v1", "https://example.test/t.zip", 1000.0, "abc").is_none());
        // The launcher's own pin: P+TMM's SD card files.
        let own = default_release();
        assert!(own.url.starts_with("https://github.com/skierrz/pplus-training-mode/releases/download/"));
        assert!(own.asset_name.ends_with("SD-card-files.zip"));
    }

    #[test]
    fn names_a_practiced_replay_on_the_card_by_its_own_file_name() {
        assert_eq!(practice_name("C:\\replays\\2026-12\\g42 vs Roy.brep").as_deref(), Some("g42_vs_Roy.brep"));
        assert_eq!(practice_name("/home/a/b/x.BREP").as_deref(), Some("x.brep"));
        assert_eq!(practice_name("C:\\r\\x.bin"), None);
        assert_eq!(practice_name("C:\\r\\.brep"), None);
        assert_eq!(practice_name("C:\\r\\autoplay.brep"), None);
        assert_eq!(practice_name(&format!("{}.brep", "n".repeat(100))).unwrap().len(), 64);
    }
}

mod project_punch {
    use super::*;
    /// The platform's path separator, as the code under test joins paths (on Linux a backslash is part of a name).
    const S: char = std::path::MAIN_SEPARATOR;

    struct Ctx {
        _dir: TempDir,
        dir: String,
        source: String,
        release: Arc<Mutex<FakeRelease>>,
        pplus_release: Arc<Mutex<String>>,
        states: Arc<Mutex<Vec<ProjectPunchState>>>,
        /// The replay folder (settings' root): its month folder 2026-12.
        replays: String,
    }

    struct TempDir(std::path::PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn v1() -> Vec<u8> {
        zip_of(&[
            ("Project+/pf/plugins/TrainingMode.rel", pattern(5000, 11)),
            ("Project+/tm/extra.bin", pattern(300, 12)),
            ("TrainingMode-Brawlback-config.json", pattern(100, 13)),
            ("README.txt", b"readme".to_vec()),
        ])
    }

    fn ctx() -> Ctx {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!("project-punch-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
        std::fs::create_dir_all(&path).unwrap();
        let dir = path.to_string_lossy().into_owned();
        let source = format!("{dir}{S}sd.raw");
        make_empty_fat32_image(&source, EmptyFat32 { clusters: 70000, ..EmptyFat32::default() }).unwrap();
        write_on_card(
            &source,
            &[
                ("/Project+/BOOST.GCT", codeset(3)),
                ("/Project+/NETBOOST.GCT", codeset(4)),
                ("/Project+/pf/plugins/AsyncRSP.rel", pattern(700, 5)),
                // Should never be there, and never reach Project Punch's card if it is.
                (PLUGIN_SD_PATH, pattern(900, 6)),
            ],
        );
        Ctx {
            _dir: TempDir(path),
            replays: format!("{dir}{S}Brawl Online"),
            dir,
            source,
            release: Arc::new(Mutex::new(FakeRelease { tag: "v1.0.1-pre4".into(), zip: v1(), digest: None })),
            pplus_release: Arc::new(Mutex::new("v3.2.1".into())),
            states: Arc::default(),
        }
    }

    impl Ctx {
        fn options(&self, fetch: Arc<dyn Transport + Send + Sync>) -> ProjectPunchOptions {
            let (s, p, st, r) = (self.source.clone(), self.pplus_release.clone(), self.states.clone(), self.release.clone());
            ProjectPunchOptions {
                root: format!("{}{S}project-punch", self.dir),
                source_card: Arc::new(move || s.clone()),
                pplus_release: Arc::new(move || p.lock().unwrap().clone()),
                other_pplus_build: Arc::new(|_, _| Box::pin(async { None })),
                pinned: Arc::new(move || {
                    let pin = pin_of(&r.lock().unwrap());
                    Box::pin(async move { Some(pin) })
                }),
                replay_folders: {
                    let r = self.replays.clone();
                    Arc::new(move || vec![r.clone()])
                },
                fetch: Some(fetch),
                log: None,
                on_change: Some(Arc::new(move |s| st.lock().unwrap().push(s))),
                clone: Some(Arc::new(|_, _| Box::pin(async { Err(ppo_common::node_error::NodeError::from_io_call(&std::io::Error::other("no clone"), "copyfile")) }))),
            }
        }
        fn make(&self) -> ProjectPunch {
            ProjectPunch::new(self.options(Arc::new(FakeHost { release: self.release.clone(), calls: Mutex::default() })))
        }
        fn set_release(&self, tag: &str, zip: Vec<u8>, digest: Option<String>) {
            *self.release.lock().unwrap() = FakeRelease { tag: tag.into(), zip, digest };
        }
        fn states(&self) -> Vec<ProjectPunchState> {
            self.states.lock().unwrap().clone()
        }
    }

    async fn settle() {
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }

    #[tokio::test]
    async fn makes_its_own_card_from_p_plus_s_the_release_s_files_training_boot_no_online_plugin() {
        let c = ctx();
        let before = sha256(&std::fs::read(&c.source).unwrap());
        let pp = c.make();
        assert!(pp.state(true).await.installed.is_none());
        let s = pp.install().await.unwrap();
        let installed = s.installed.clone().unwrap();
        assert_eq!(installed.version, "v1.0.1-pre4");
        ppo_common::assert_json_eq!(installed.pack, json!("tmm"));
        assert!(s.up_to_date);
        ppo_common::assert_json_eq!(installed.boots_to_training, json!(true));
        assert_eq!(sha256(&std::fs::read(&c.source).unwrap()), before);
        let card = pp.card_image();
        assert_eq!(read_on_card(&card, "/Project+/pf/plugins/TrainingMode.rel"), Some(pattern(5000, 11)));
        assert_eq!(read_on_card(&card, "/Project+/tm/extra.bin"), Some(pattern(300, 12)));
        assert_eq!(read_on_card(&card, "/Project+/pf/plugins/AsyncRSP.rel"), Some(pattern(700, 5)));
        assert_eq!(read_on_card(&card, PLUGIN_SD_PATH), None);
        assert_eq!(read_on_card(&card, "/README.txt"), None);
        assert_eq!(word(&read_on_card(&card, "/Project+/BOOST.GCT").unwrap(), 0x404), 0x38951b54);
        assert_eq!(word(&read_on_card(&card, "/Project+/NETBOOST.GCT").unwrap(), 0x404), 0x38951b54);
        assert!(has_menu_pad_codes(read_on_card(&card, "/Project+/BOOST.GCT").as_deref()));
        assert!(has_menu_pad_codes(read_on_card(&card, "/Project+/NETBOOST.GCT").as_deref()));
        settle().await;
        let states = c.states();
        assert!(states.iter().any(|x| x.job.as_ref().is_some_and(|j| j.phase == JobPhase::Card)));
        assert!(states.last().unwrap().job.is_none());
        assert_eq!(pp.card_for_play(None, None).await.unwrap(), card);
    }

    /// Remove's `rm(root, { recursive: true, force: true })` is libuv's (ppo-common's `node_fs::rm`): a
    /// card another program holds open shared for delete is left pending, the folder's rmdir fails
    /// with ENOTEMPTY and Remove with it. Closed, Remove deletes it.
    #[cfg(windows)]
    #[tokio::test]
    async fn does_not_remove_project_punch_while_another_program_holds_its_card_open() {
        use std::os::windows::fs::OpenOptionsExt;
        let c = ctx();
        let pp = c.make();
        pp.install().await.unwrap();
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
        let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2 | 4).open(pp.card_image()).unwrap();
        let err = pp.remove().await.unwrap_err();
        assert!(err.message.starts_with("ENOTEMPTY: directory not empty, rmdir '"), "{}", err.message);
        drop(held);
        pp.remove().await.unwrap();
        assert!(!std::path::Path::new(&format!("{}{S}project-punch", c.dir)).exists());
    }

    #[tokio::test]
    async fn updates_in_place_new_files_written_files_the_release_dropped_deleted_the_card_kept() {
        let c = ctx();
        let pp = c.make();
        pp.install().await.unwrap();
        // Something the game wrote on the card (Project Punch's settings) survives an update.
        write_on_card(&pp.card_image(), &[("/Project+/tm/settings.bin", pattern(64, 20))]);
        let zip = zip_of(&[("Project+/pf/plugins/TrainingMode.rel", pattern(5200, 21))]);
        c.set_release("v1.0.1-pre5", zip.clone(), None);
        let s1 = pp.state(true).await;
        assert!(!s1.up_to_date);
        assert!(!s1.needs_card);
        assert_eq!(s1.download_bytes, zip.len() as f64);
        settle().await;
        c.states.lock().unwrap().clear();
        let s2 = pp.install().await.unwrap();
        let installed = s2.installed.unwrap();
        assert_eq!(installed.version, "v1.0.1-pre5");
        ppo_common::assert_json_eq!(installed.boots_to_training, json!(true));
        assert!(c.states().iter().any(|x| x.job.as_ref().is_some_and(|j| j.kind == JobKind::Update)));
        let card = pp.card_image();
        assert_eq!(read_on_card(&card, "/Project+/pf/plugins/TrainingMode.rel"), Some(pattern(5200, 21)));
        assert_eq!(read_on_card(&card, "/Project+/tm/extra.bin"), None);
        assert_eq!(read_on_card(&card, "/Project+/tm/settings.bin"), Some(pattern(64, 20)));
        let boost = read_on_card(&card, "/Project+/BOOST.GCT").unwrap();
        assert_eq!(word(&boost, 0x404), 0x38951b54);
        // Added once, not again by the update.
        assert_eq!(boost.len(), codeset(3).len() + menu_pad_codes_bytes().len());
    }

    #[tokio::test]
    async fn gives_a_card_from_an_older_launcher_the_training_controller_codes_at_play_bug_report_613() {
        let c = ctx();
        let pp = c.make();
        pp.install().await.unwrap();
        let card = pp.card_image();
        // The card as launchers before these codes made it: Training boot only.
        write_on_card(
            &card,
            &[("/Project+/BOOST.GCT", patch_boot_to_training(&codeset(3)).unwrap()), ("/Project+/NETBOOST.GCT", patch_boot_to_training(&codeset(4)).unwrap())],
        );
        assert!(!has_menu_pad_codes(read_on_card(&card, "/Project+/BOOST.GCT").as_deref()));
        assert_eq!(pp.card_for_play(None, None).await.unwrap(), card);
        let boost = read_on_card(&card, "/Project+/BOOST.GCT").unwrap();
        assert!(has_menu_pad_codes(Some(&boost)));
        assert_eq!(word(&boost, 0x404), 0x38951b54);
        assert!(has_menu_pad_codes(read_on_card(&card, "/Project+/NETBOOST.GCT").as_deref()));
        assert_eq!(read_on_card(&card, "/Project+/pf/plugins/TrainingMode.rel"), Some(pattern(5000, 11)));
        // Up to date: the next Play leaves it as it is.
        pp.card_for_play(None, None).await.unwrap();
        assert_eq!(read_on_card(&card, "/Project+/BOOST.GCT"), Some(boost));
    }

    #[tokio::test]
    async fn gives_a_card_with_613_s_codes_the_button_take_over_at_play_bug_report_727() {
        let c = ctx();
        let pp = c.make();
        pp.install().await.unwrap();
        let card = pp.card_image();
        let training = patch_boot_to_training(&codeset(3)).unwrap();
        let body = &training[..training.len() - 8];
        write_on_card(&card, &[("/Project+/BOOST.GCT", [body, &older_menu_pad_codes()[2], &GCT_END].concat())]);

        pp.card_for_play(None, None).await.unwrap();
        let versus = codeset(3);
        assert_eq!(read_on_card(&card, "/Project+/BOOST.GCT"), Some([&versus[..versus.len() - 8], menu_pad_codes_bytes(), &GCT_END].concat()));
    }

    #[tokio::test]
    async fn gives_a_card_with_727_s_codes_the_wii_remote_pads_at_play_bug_report_749() {
        let c = ctx();
        let pp = c.make();
        pp.install().await.unwrap();
        let card = pp.card_image();
        let training = patch_boot_to_training(&codeset(3)).unwrap();
        let body = &training[..training.len() - 8];
        write_on_card(&card, &[("/Project+/BOOST.GCT", [body, &older_menu_pad_codes()[1], &GCT_END].concat())]);

        pp.card_for_play(None, None).await.unwrap();
        let versus = codeset(3);
        assert_eq!(read_on_card(&card, "/Project+/BOOST.GCT"), Some([&versus[..versus.len() - 8], menu_pad_codes_bytes(), &GCT_END].concat()));
    }

    #[tokio::test]
    async fn gives_a_card_with_749_s_codes_the_tag_list_s_pad_at_play_bug_report_933() {
        let c = ctx();
        let pp = c.make();
        pp.install().await.unwrap();
        let card = pp.card_image();
        let versus = codeset(3);
        let body = &versus[..versus.len() - 8];
        write_on_card(&card, &[("/Project+/BOOST.GCT", [body, &older_menu_pad_codes()[0], &GCT_END].concat())]);

        pp.card_for_play(None, None).await.unwrap();
        assert_eq!(read_on_card(&card, "/Project+/BOOST.GCT"), Some([body, menu_pad_codes_bytes(), &GCT_END].concat()));
    }

    #[tokio::test]
    async fn makes_the_card_again_for_a_new_project_plus_release() {
        let c = ctx();
        let pp = c.make();
        pp.install().await.unwrap();
        write_on_card(&pp.card_image(), &[("/marker.bin", pattern(10, 30))]);
        *c.pplus_release.lock().unwrap() = "v3.2.2".into();
        let s = pp.state(false).await;
        assert!(s.needs_card);
        assert!(!s.up_to_date);
        let err = pp.card_for_play(None, None).await.unwrap_err();
        assert!(err.message.contains("another Project+ version"), "{err}");
        assert_eq!(s.download_bytes, c.release.lock().unwrap().zip.len() as f64);
        pp.install().await.unwrap();
        assert_eq!(read_on_card(&pp.card_image(), "/marker.bin"), None);
        ppo_common::assert_json_eq!(pp.state(false).await.installed.unwrap().pplus_release, json!("v3.2.2"));
    }

    #[tokio::test]
    async fn refuses_a_download_whose_sha256_is_not_the_pinned_one() {
        let c = ctx();
        c.set_release("v1.0.1-pre4", v1(), Some("0".repeat(64)));
        let pp = c.make();
        let err = pp.install().await.unwrap_err();
        assert!(err.message.contains("damaged"), "{err}");
        let s = pp.state(false).await;
        assert!(s.installed.is_none());
        assert!(s.error.unwrap().contains("damaged"));
        assert!(!std::path::Path::new(&pp.card_image()).exists());
    }

    #[tokio::test]
    async fn stops_on_cancel_while_the_card_is_copied_leaving_nothing_behind() {
        let c = ctx();
        let pp = c.make();
        let p2 = pp.clone();
        let done = tokio::spawn(async move { p2.install().await });
        // Cancel once the copy is under way.
        for _ in 0..5000 {
            if c.states().iter().any(|s| s.job.as_ref().is_some_and(|j| j.phase == JobPhase::Card)) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        pp.cancel();
        let err = done.await.unwrap().unwrap_err();
        assert!(err.is_cancelled(), "{err}");
        let s = pp.state(false).await;
        assert!(s.installed.is_none());
        assert!(s.error.is_none());
        assert!(s.job.is_none());
        assert!(!std::path::Path::new(&pp.card_image()).exists());
        assert!(!std::path::Path::new(&format!("{}.partial", pp.card_image())).exists());
        assert!(!std::path::Path::new(&format!("{}{S}project-punch{S}download", c.dir)).exists());
    }

    struct Offline;
    impl Transport for Offline {
        fn fetch<'a>(&'a self, _url: &'a str, _h: &'a [(&'static str, String)]) -> ppo_common::download::BoxFuture<'a, Result<FetchResponse, JsError>> {
            Box::pin(async { Err(JsError::error("getaddrinfo ENOTFOUND example.test")) })
        }
    }

    #[tokio::test]
    async fn plays_what_it_has_with_no_network_and_takes_the_launcher_s_own_pin_without_a_catalog() {
        let c = ctx();
        // The catalog pins a build other than the launcher's own.
        c.set_release("v1.0.2", v1(), None);
        let pp = c.make();
        pp.install().await.unwrap();
        let mut opts = c.options(Arc::new(Offline));
        opts.on_change = None;
        opts.clone = None;
        let offline = ProjectPunch::new(opts);
        let s = offline.state(true).await;
        assert!(s.up_to_date);
        assert_eq!(offline.card_for_play(None, None).await.unwrap(), pp.card_image());
        // No catalog pin: the launcher's own build, which this card is not.
        let mut opts = c.options(Arc::new(Offline));
        opts.on_change = None;
        opts.pinned = Arc::new(|| Box::pin(async { None }));
        let own = ProjectPunch::new(opts).state(true).await;
        assert_eq!(own.latest, Some(default_release()));
        assert!(!own.up_to_date);
    }

    /// Practice in Training and the lab button's Play went straight to card_for_play: a card a build
    /// behind the catalog's pin played the older build until Update was pressed in the popup.
    #[tokio::test]
    async fn updates_a_card_behind_the_pin_before_a_play_and_plays_the_old_one_when_that_fails() {
        let c = ctx();
        let pp = c.make();
        pp.install().await.unwrap();
        // Up to date: nothing is downloaded.
        assert!(pp.update_for_play().await.unwrap());
        assert_eq!(pp.state(false).await.installed.unwrap().version, "v1.0.1-pre4");
        c.set_release("v1.0.1-bo2", zip_of(&[("Project+/pf/plugins/TrainingMode.rel", pattern(5100, 30))]), None);
        assert!(pp.update_for_play().await.unwrap());
        let s = pp.state(false).await;
        assert_eq!(s.installed.unwrap().version, "v1.0.1-bo2");
        assert!(s.up_to_date);
        assert_eq!(read_on_card(&pp.card_image(), "/Project+/pf/plugins/TrainingMode.rel"), Some(pattern(5100, 30)));
        // A newer pin whose download fails (its sha256 is not the zip's): the card there plays.
        c.set_release("v1.0.1-bo3", v1(), Some("a".repeat(64)));
        assert!(pp.update_for_play().await.unwrap());
        assert_eq!(pp.state(false).await.installed.unwrap().version, "v1.0.1-bo2");
        assert_eq!(pp.card_for_play(None, None).await.unwrap(), pp.card_image());
    }

    #[tokio::test]
    async fn updates_a_project_punch_card_before_a_play() {
        let c = ctx();
        let pp = c.make();
        pp.install().await.unwrap();
        let manifest = format!("{}{S}project-punch{S}manifest.json", c.dir);
        let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
        m.as_object_mut().unwrap().remove("pack");
        std::fs::write(&manifest, serde_json::to_vec(&m).unwrap()).unwrap();
        assert!(pp.card_for_play(None, None).await.is_err());
        assert!(pp.update_for_play().await.unwrap());
        assert_eq!(pp.card_for_play(None, None).await.unwrap(), pp.card_image());
    }

    #[tokio::test]
    async fn turns_a_project_punch_card_into_training_mode_s_at_its_update() {
        let c = ctx();
        let pp = c.make();
        pp.install().await.unwrap();
        let card = pp.card_image();
        // The card and manifest as an older launcher left them for Project Punch v1.3.1.
        let manifest_path = format!("{}{S}project-punch{S}manifest.json", c.dir);
        let mut m: Value = serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
        m.as_object_mut().unwrap().remove("pack");
        m["version"] = json!("v1.3.1");
        m["files"] = json!([{ "path": "/Project+/pf/plugins/ProjectPunch.rel" }, { "path": "/Project+/ppunch/actions.bin" }]);
        std::fs::write(&manifest_path, m.to_string()).unwrap();
        write_on_card(
            &card,
            &[
                ("/Project+/pf/plugins/ProjectPunch.rel", pattern(4000, 40)),
                ("/Project+/ppunch/actions.bin", pattern(200, 41)),
                ("/Project+/BOOST.GCT", add_menu_pad_codes(&patch_boot_to_training(&codeset(3)).unwrap()).unwrap()),
            ],
        );
        let s = pp.state(false).await;
        ppo_common::assert_json_eq!(s.installed.as_ref().unwrap().pack, json!(null));
        assert!(!s.up_to_date);
        assert!(!s.needs_card);
        let err = pp.card_for_play(None, None).await.unwrap_err();
        assert!(err.message.contains("replaces Project Punch"), "{err}");
        let s = pp.install().await.unwrap();
        assert!(s.up_to_date);
        assert_eq!(read_on_card(&card, "/Project+/pf/plugins/ProjectPunch.rel"), None);
        assert_eq!(read_on_card(&card, "/Project+/ppunch/actions.bin"), None);
        assert_eq!(read_on_card(&card, "/Project+/pf/plugins/TrainingMode.rel"), Some(pattern(5000, 11)));
        let boost = read_on_card(&card, "/Project+/BOOST.GCT").unwrap();
        assert_eq!(word(&boost, 0x404), 0x38951b54);
        assert_eq!(boost.len(), codeset(3).len() + menu_pad_codes_bytes().len());
        assert_eq!(pp.card_for_play(None, None).await.unwrap(), card);
    }

    /// A .brep with an INFO chunk naming its build (`gameBuild`, `pplus`), then `extra` bytes.
    fn brep(game_build: &str, pplus: &str, extra: usize, deflate: bool) -> Vec<u8> {
        let info = json!({ "build": { "gameBuild": game_build, "pplus": pplus, "sim": 4 }, "players": [] }).to_string().into_bytes();
        let stored = if deflate {
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            z.write_all(&info).unwrap();
            z.finish().unwrap()
        } else {
            info.clone()
        };
        let mut out = vec![0x89, b'B', b'R', b'P', 0x0D, 0x0A, 0x1A, 0x0A, 1, 0, 0, 0, 32, 0, 0, 0];
        out.extend_from_slice(&[0u8; 16]);
        out.extend_from_slice(b"INFO");
        for v in [u32::from(deflate), stored.len() as u32, info.len() as u32, 0] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&stored);
        out.extend(pattern(extra, 9));
        out
    }

    /// A whole replay of one player whose frames have the checksums `sums` (equal ones: the game stood still).
    fn whole_brep(sums: &[u32]) -> Vec<u8> {
        let chunk = |kind: &[u8; 4], raw: &[u8]| {
            let mut out = kind.to_vec();
            for v in [0, raw.len() as u32, raw.len() as u32, crc32fast::hash(raw)] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(raw);
            out
        };
        let mut out = vec![0x89, b'B', b'R', b'P', 0x0D, 0x0A, 0x1A, 0x0A, 1, 0, 0, 0, 32, 0, 0, 0];
        out.extend_from_slice(&[0u8; 16]);
        out.extend(chunk(b"INFO", json!({ "build": { "gameBuild": "Project+:x", "pplus": "v3.2.1", "sim": 4 }, "players": [] }).to_string().as_bytes()));
        let mut frames = [0u32.to_le_bytes().to_vec(), (sums.len() as u16).to_le_bytes().to_vec(), vec![1, 0], vec![0u8; sums.len() * 0x40]].concat();
        frames.extend(sums.iter().flat_map(|s| s.to_le_bytes()));
        frames.extend_from_slice(&[0, 0]);
        out.extend(chunk(b"FRMS", &frames));
        let at = out.len() as u32;
        out.extend(chunk(b"ENDG", json!({ "lastFrame": sums.len() - 1 }).to_string().as_bytes()));
        let trailer = [b"BRPT".to_vec(), at.to_le_bytes().to_vec(), (sums.len() as u32 - 1).to_le_bytes().to_vec()].concat();
        out.extend_from_slice(&trailer);
        out.extend_from_slice(&crc32fast::hash(&trailer).to_le_bytes());
        out
    }

    #[test]
    fn reads_a_replays_project_plus_release_and_leaves_out_mods_replays() {
        let c = ctx();
        let f = |name: &str, data: Vec<u8>| {
            let p = format!("{}{S}{name}", c.dir);
            std::fs::write(&p, data).unwrap();
            p
        };
        assert_eq!(replay_pplus_release(&f("a.brep", brep("Project+:bc29", "v3.2.1", 10, true))).as_deref(), Some("v3.2.1"));
        assert_eq!(replay_pplus_release(&f("b.brep", brep("Project+:bc29", "v3.2.0", 10, false))).as_deref(), Some("v3.2.0"));
        assert_eq!(replay_pplus_release(&f("c.brep", brep("vBrawl:674a", "v3.2.1", 10, true))), None);
        assert_eq!(replay_pplus_release(&f("d.brep", b"not a replay at all, just some text".to_vec())), None);
        assert_eq!(replay_pplus_release(&format!("{}{S}missing.brep", c.dir)), None);
    }

    /// Writes a replay into the replay folder's `sub` folder, a little newer than the last one.
    fn save_replay(c: &Ctx, sub: &str, name: &str, data: Vec<u8>) -> String {
        let dir = if sub.is_empty() { c.replays.clone() } else { format!("{}{S}{sub}", c.replays) };
        std::fs::create_dir_all(&dir).unwrap();
        let p = format!("{dir}{S}{name}");
        std::fs::write(&p, data).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(15));
        p
    }

    #[test]
    fn picks_the_newest_project_plus_replays_of_the_release_from_the_folder_and_its_month_folders() {
        let c = ctx();
        save_replay(&c, "2026-11", "old.brep", brep("Project+:x", "v3.2.1", 100, true));
        save_replay(&c, "2026-12", "mod.brep", brep("Cobalt:x", "v3.2.1", 100, true));
        save_replay(&c, "2026-12", "other release.brep", brep("Project+:x", "v3.2.0", 100, true));
        save_replay(&c, "Spectated", "watched.brep", brep("Project+:x", "v3.2.1", 100, true));
        save_replay(&c, "2026-12", "new.brep", brep("Project+:x", "v3.2.1", 100, true));
        save_replay(&c, "", "loose.brep", brep("Project+:x", "v3.2.1", 100, true));
        let names = |v: Vec<(String, u64)>| v.into_iter().map(|(p, _)| node_path_basename(&p)).collect::<Vec<_>>();
        let folders = vec![c.replays.clone()];
        assert_eq!(names(recent_replays(&folders, "v3.2.1", 40, 1 << 30)), ["loose.brep", "new.brep", "old.brep"]);
        assert_eq!(names(recent_replays(&folders, "v3.2.1", 2, 1 << 30)), ["loose.brep", "new.brep"]);
        let one = std::fs::metadata(format!("{}{S}loose.brep", c.replays)).unwrap().len();
        assert_eq!(names(recent_replays(&folders, "v3.2.1", 40, one)), ["loose.brep"]);
        assert!(recent_replays(&[format!("{}{S}nowhere", c.dir)], "v3.2.1", 40, 1 << 30).is_empty());
    }

    #[test]
    fn reads_where_to_play_from() {
        let read = |v: Value| PracticeStart::from_value(&v);
        assert_eq!(read(json!({ "frame": 5000, "port": 2 })), Some(PracticeStart { frame: 5000, port: 2 }));
        assert_eq!(read(json!({ "frame": 0.0, "port": 4.0 })), Some(PracticeStart { frame: 0, port: 4 }));
        for odd in [json!(null), json!({}), json!({ "frame": 1 }), json!({ "frame": -1, "port": 1 }), json!({ "frame": 1.5, "port": 1 }), json!({ "frame": 1, "port": 0 }), json!({ "frame": 1, "port": 5 }), json!({ "frame": "1", "port": 1 })] {
            assert_eq!(read(odd.clone()), None, "{odd}");
        }
    }

    fn node_path_basename(p: &str) -> String {
        p.rsplit(['\\', '/']).next().unwrap().to_owned()
    }

    #[tokio::test]
    async fn keeps_the_newest_replays_and_a_practiced_one_on_the_card_and_deletes_only_its_own() {
        let c = ctx();
        let pp = c.make();
        pp.install().await.unwrap();
        let card = pp.card_image();
        let a = save_replay(&c, "2026-12", "2026-12-17 0212 Room G1 - a (Lucas) vs b (Roy).brep", brep("Project+:x", "v3.2.1", 3000, true));
        save_replay(&c, "2026-12", "mod game.brep", brep("vBrawl:x", "v3.2.1", 3000, true));
        let b = save_replay(&c, "2026-12", "b.brep", brep("Project+:x", "v3.2.1", 2000, true));
        write_on_card(&card, &[("/Project+/replays/mine.brep", pattern(10, 2))]);
        pp.card_for_play(None, None).await.unwrap();
        let first = "/Project+/replays/2026-12-17_0212_Room_G1_-_a__Lucas__vs_b__Roy_.brep";
        assert_eq!(read_on_card(&card, first), Some(std::fs::read(&a).unwrap()));
        assert_eq!(read_on_card(&card, "/Project+/replays/b.brep"), Some(std::fs::read(&b).unwrap()));
        assert_eq!(read_on_card(&card, "/Project+/replays/mod_game.brep"), None);
        assert_eq!(read_on_card(&card, LIST_MARKER_PATH), Some(b"1\n".to_vec()));
        assert!(read_on_card(&card, AUTOPLAY_PATH).unwrap_or_default().is_empty());
        // Practice: the replay from anywhere, its request; the newest stay.
        let elsewhere = format!("{}{S}game 7.brep", c.dir);
        std::fs::write(&elsewhere, brep("Project+:x", "v3.2.1", 500, false)).unwrap();
        pp.card_for_play(Some(elsewhere.clone()), None).await.unwrap();
        assert_eq!(read_on_card(&card, "/Project+/replays/game_7.brep"), Some(std::fs::read(&elsewhere).unwrap()));
        assert_eq!(read_on_card(&card, AUTOPLAY_PATH), Some(b"/Project+/replays/game_7.brep\n".to_vec()));
        assert!(read_on_card(&card, "/Project+/replays/b.brep").is_some());
        assert!(read_on_card(&card, AUTOPLAY_AT_PATH).unwrap_or_default().is_empty());
        // Play from here: also where it stops, and as whom; the next Practice plays from the start again.
        let start = PracticeStart { frame: 5123, port: 2 };
        pp.card_for_play(Some(elsewhere.clone()), Some(start)).await.unwrap();
        assert_eq!(read_on_card(&card, AUTOPLAY_PATH), Some(b"/Project+/replays/game_7.brep\n".to_vec()));
        assert_eq!(read_on_card(&card, AUTOPLAY_AT_PATH), Some(b"5123 2\n".to_vec()));
        pp.card_for_play(Some(elsewhere.clone()), None).await.unwrap();
        assert_eq!(read_on_card(&card, AUTOPLAY_AT_PATH), Some(Vec::new()));
        // (Without a replay there is nothing to stop in.)
        pp.card_for_play(None, Some(start)).await.unwrap();
        assert_eq!(read_on_card(&card, AUTOPLAY_AT_PATH), Some(Vec::new()));
        // The lab button: no request left behind; a replay gone from the folder goes from the card; the
        // practiced one (not among the newest) goes too; the player's own file stays.
        std::fs::remove_file(&b).unwrap();
        pp.card_for_play(None, None).await.unwrap();
        assert_eq!(read_on_card(&card, AUTOPLAY_PATH), Some(Vec::new()));
        assert_eq!(read_on_card(&card, "/Project+/replays/b.brep"), None);
        assert_eq!(read_on_card(&card, "/Project+/replays/game_7.brep"), None);
        assert!(read_on_card(&card, first).is_some());
        assert_eq!(read_on_card(&card, "/Project+/replays/mine.brep"), Some(pattern(10, 2)));
        let bad = format!("{}{S}x.bin", c.dir);
        std::fs::write(&bad, b"x").unwrap();
        assert!(pp.card_for_play(Some(bad), None).await.unwrap_err().message.contains("not a .brep"));
        let empty = format!("{}{S}empty.brep", c.dir);
        std::fs::write(&empty, b"").unwrap();
        assert!(pp.card_for_play(Some(empty), None).await.unwrap_err().message.contains("empty"));
    }

    // The pack counts a replay's frames by the game's own counter, which stands still in a pause.
    #[tokio::test]
    async fn a_replay_with_a_pause_goes_onto_the_card_without_it() {
        let c = ctx();
        let pp = c.make();
        pp.install().await.unwrap();
        let card = pp.card_image();
        let whole = whole_brep(&[1, 2, 2, 2, 3, 4]);
        let file = save_replay(&c, "2027-01", "paused.brep", whole.clone());
        let (cut, _) = ppo_project_punch::without_pauses::without_pauses(&whole).unwrap();
        pp.card_for_play(None, None).await.unwrap();
        let there = "/Project+/replays/paused.brep";
        assert_eq!(read_on_card(&card, there), Some(cut.clone()));
        assert_eq!(std::fs::read(&file).unwrap(), whole);
        // Play from here: the frame as the copy counts it.
        pp.card_for_play(Some(file.clone()), Some(PracticeStart { frame: 5, port: 1 })).await.unwrap();
        assert_eq!(read_on_card(&card, AUTOPLAY_AT_PATH), Some(b"3 1\n".to_vec()));
        assert_eq!(read_on_card(&card, there), Some(cut.clone()));
        // A card whose copy is not ours (one an older launcher wrote, pause and all) gets ours.
        write_on_card(&card, &[(there, whole.clone())]);
        pp.card_for_play(None, None).await.unwrap();
        assert_eq!(read_on_card(&card, there), Some(cut));
    }

    #[tokio::test]
    async fn on_a_full_card_keeps_the_reserve_free_and_newer_replays_push_out_older_ones() {
        let c = ctx();
        let pp = c.make();
        pp.install().await.unwrap();
        let card = pp.card_image();
        let free = |card: &str| {
            let vol = Fat32Volume::open(card).unwrap();
            u64::from(vol.free_clusters()) * vol.cluster_size() as u64
        };
        // Room for two replays of 300 KB past the reserve, not three.
        let filler = free(&card) - CARD_RESERVE - 750 * 1024;
        write_on_card(&card, &[("/filler.bin", vec![0u8; filler as usize])]);
        let r1 = save_replay(&c, "2026-12", "r1.brep", brep("Project+:x", "v3.2.1", 300 * 1024, false));
        let r2 = save_replay(&c, "2026-12", "r2.brep", brep("Project+:x", "v3.2.1", 300 * 1024, false));
        let r3 = save_replay(&c, "2026-12", "r3.brep", brep("Project+:x", "v3.2.1", 300 * 1024, false));
        pp.card_for_play(None, None).await.unwrap();
        assert!(read_on_card(&card, "/Project+/replays/r1.brep").is_none());
        assert_eq!(read_on_card(&card, "/Project+/replays/r2.brep"), Some(std::fs::read(&r2).unwrap()));
        assert_eq!(read_on_card(&card, "/Project+/replays/r3.brep"), Some(std::fs::read(&r3).unwrap()));
        assert!(free(&card) >= CARD_RESERVE);
        // A newer game: it goes on, the oldest of the two gives way; the reserve stays (it no longer shrank
        // with the free space, filling the card a bit more on each play).
        let r4 = save_replay(&c, "2026-12", "r4.brep", brep("Project+:x", "v3.2.1", 300 * 1024, false));
        pp.card_for_play(None, None).await.unwrap();
        assert!(read_on_card(&card, "/Project+/replays/r2.brep").is_none());
        assert!(read_on_card(&card, "/Project+/replays/r3.brep").is_some());
        assert_eq!(read_on_card(&card, "/Project+/replays/r4.brep"), Some(std::fs::read(&r4).unwrap()));
        assert!(free(&card) >= CARD_RESERVE);
        pp.card_for_play(None, None).await.unwrap();
        assert!(free(&card) >= CARD_RESERVE);
        // Practicing the oldest: it goes on first, the newest stays with it.
        pp.card_for_play(Some(r1.clone()), None).await.unwrap();
        assert_eq!(read_on_card(&card, "/Project+/replays/r1.brep"), Some(std::fs::read(&r1).unwrap()));
        assert!(read_on_card(&card, "/Project+/replays/r4.brep").is_some());
        assert!(read_on_card(&card, "/Project+/replays/r3.brep").is_none());
        assert!(free(&card) >= CARD_RESERVE);
    }

    #[tokio::test]
    async fn refuses_to_update_or_remove_while_its_game_runs_then_removes_everything() {
        let c = ctx();
        let pp = c.make();
        pp.install().await.unwrap();
        pp.set_running(true);
        assert!(pp.remove().await.unwrap_err().message.contains("Close"));
        assert!(pp.install().await.unwrap_err().message.contains("Close"));
        pp.set_running(false);
        pp.remove().await.unwrap();
        assert!(!std::path::Path::new(&format!("{}{S}project-punch", c.dir)).exists());
        assert!(pp.state(false).await.installed.is_none());
        let _: Value = json!(null);
    }
}
