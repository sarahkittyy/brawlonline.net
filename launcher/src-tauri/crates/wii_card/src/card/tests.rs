use super::*;
use ppo_common::fetch_error::JsError;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
use ppo_dolphin_install::fetch::{AbortController, NodeFetch, WithLocalFiles};
use ppo_skins::card_list::PlayerFiles;
use ppo_skins::card_overlay::{CardFile, VirtualFile};
use serde_json::json;

/// A zip of stored files.
fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let (offset, size, crc) = (out.len() as u32, data.len() as u32, crc32fast::hash(data));
        let tail = [&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0][..], &crc.to_le_bytes(), &size.to_le_bytes(), &size.to_le_bytes(), &(name.len() as u16).to_le_bytes(), &[0, 0]].concat();
        out.extend([b"PK\x03\x04", &tail[..], name.as_bytes(), data].concat());
        dir.extend([b"PK\x01\x02\x14\x00", &tail[..], &[0; 10], &offset.to_le_bytes(), name.as_bytes()].concat());
    }
    let (n, at) = ((files.len() as u16).to_le_bytes(), (out.len() as u32).to_le_bytes());
    [&out[..], &dir, b"PK\x05\x06\0\0\0\0", &n, &n, &(dir.len() as u32).to_le_bytes(), &at, &[0, 0]].concat()
}

/// A GCT with room for the codes, `n` in it.
fn gct(n: u8) -> Vec<u8> {
    [&[0x00, 0xd0, 0xc0, 0xde, 0x00, 0xd0, 0xc0, 0xde][..], &[0x04, 0, 0, n, 0, 0, 0, 0], &[0xf0, 0, 0, 0, 0, 0, 0, 0]].concat()
}

/// Two clusters of a card; Lite's is one.
const SONG: [u8; 40_000] = [7; 40_000];

struct Set {
    dir: PathBuf,
    release: Release,
    lite: Release,
    site: String,
}

fn url(file: &Path) -> String {
    format!("file:///{}", file.to_string_lossy().replace('\\', "/").trim_start_matches('/'))
}

async fn release_of(file: &Path, files: &[(&str, &[u8])]) -> Release {
    std::fs::write(file, zip_of(files)).unwrap();
    let list = open_remote_zip(&url(file), OpenRemoteZip { fetch: Some(&WithLocalFiles(&NodeFetch)), signal: None }).await.unwrap();
    Release { url: url(file), files: list_hash(&list.entries) }
}

/// A release of eight files, its Lite with a shorter song, and a PC card with two of them, one changed.
async fn set_up(name: &str) -> Set {
    let dir = std::env::temp_dir().join(format!("wii-card-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("downloads")).unwrap();
    let codes = gct(1);
    let mut files: [(&str, &[u8]); 9] = [
        ("P (Wii)/Project+/", b""),
        ("P (Wii)/Project+/RSBE01.GCT", &codes),
        ("P (Wii)/Project+/pf/fighter/mario/FitMario00.pac", b"mario"),
        ("P (Wii)/Project+/pf/sound/strm/Song.brstm", &SONG),
        ("P (Wii)/Project+/pf/menu/Changed.pac", b"stock!"),
        ("P (Wii)/Project+/saves/adventure/AdvEx00.sav", b"blank"),
        ("P (Wii)/Project+/launcher/loader.cfg", b"default"),
        ("P (Wii)/apps/project+/boot.dol", b"loader"),
        ("P (Wii)/Project+/pf/plugins/AsyncRSP.rel", b"AsyncRSP.rel"),
    ];
    let release = release_of(&dir.join("release.zip"), &files).await;
    files[3].1 = b"lite";
    let lite = release_of(&dir.join("lite.zip"), &files).await;
    for (stock, lag) in [("", b"ON 1"), ("-Stock-Lag", b"OFF1")] {
        let zip = zip_of(&[(PLUGIN, b"plugin"), ("apps/brawl-wii-check/lag.bin", lag)]);
        std::fs::write(dir.join(format!("downloads/BrawlOnline-Wii{stock}.zip")), zip).unwrap();
    }
    let card = dir.join("sd.raw");
    make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
    let mut vol = Fat32Volume::open_with(&card, true).unwrap();
    for (path, data) in [("/Project+/pf/fighter/mario/FitMario00.pac", &b"mario"[..]), ("/Project+/pf/sound/strm/Song.brstm", &SONG), ("/Project+/pf/menu/Changed.pac", b"mine!!"), ("/Project+/NETPLAY.GCT", b"pc")] {
        vol.write_file(path, data).unwrap();
    }
    vol.close().unwrap();
    Set { release, lite, site: url(&dir), dir }
}

impl Set {
    async fn make(&self, kind: Kind, player: PlayerFiles, user: Option<Value>, signal: Option<&AbortSignal>) -> InstallResult<Made> {
        self.make_with(None, kind, player, user, signal).await
    }

    /// On a card with room for so many files of a cluster.
    async fn make_with(&self, room: Option<u64>, kind: Kind, player: PlayerFiles, user: Option<Value>, signal: Option<&AbortSignal>) -> InstallResult<Made> {
        let free = room.map(|n| (n * CLUSTER + MARGIN) as f64);
        let free_bytes = move |_: &str| -> ppo_dolphin_install::BoxFuture<'static, Option<f64>> { Box::pin(async move { free }) };
        make(Make {
            release: &self.release,
            lite: &self.lite,
            website: &self.site,
            fetch: &WithLocalFiles(&NodeFetch),
            card: &self.dir.join("sd.raw"),
            player,
            kind,
            user,
            to: &self.dir.join("to"),
            signal,
            free_bytes: room.is_some().then_some(&free_bytes),
            progress: &|_| {},
        })
        .await
    }

    fn read(&self, path: &str) -> Vec<u8> {
        std::fs::read(self.dir.join("to").join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn has(&self, path: &str) -> bool {
        self.dir.join("to").join(path).exists()
    }
}

impl Drop for Set {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const SAVE: &str = "Project+/saves/adventure/AdvEx00.sav";
const SETTINGS: &str = "Project+/launcher/loader.cfg";
const PLAIN: Kind = Kind { online: false, less_lag: false };

#[tokio::test]
async fn the_release_comes_from_the_pc_card_and_the_rest_is_downloaded() {
    let set = set_up("plain").await;
    let made = set.make(PLAIN, PlayerFiles::default(), None, None).await.unwrap();
    // The codes, the loader, the save, the settings and the file the player's card has otherwise.
    assert_eq!(made, Made { written: 8, downloaded: 6, signed_in: false, lite: false });
    assert_eq!((set.read(SAVE), set.read(SETTINGS)), (b"blank".to_vec(), b"default".to_vec()));
    assert_eq!((set.read(CODES), set.read("Project+/pf/menu/Changed.pac"), set.read("apps/project+/boot.dol")), (gct(1), b"stock!".to_vec(), b"loader".to_vec()));
    assert!(!set.has("Project+/NETPLAY.GCT") && !set.has(PLUGIN));
    // Again: nothing to do.
    assert_eq!(set.make(PLAIN, PlayerFiles::default(), None, None).await.unwrap(), Made::default());
}

#[tokio::test]
async fn the_four_kinds_follow_each_other_on_one_card() {
    let set = set_up("kinds").await;
    let user = json!({ "uid": "u", "playKey": "k", "connectCode": "WEND#1", "displayName": "Wendy" });
    let lag = "apps/brawl-wii-check/lag.bin";
    let made = set.make(Kind { online: true, less_lag: true }, PlayerFiles::default(), Some(user.clone()), None).await.unwrap();
    assert!(made.signed_in);
    // (The app adds the codes itself, so the file stays Project+'s.)
    assert_eq!((set.read(PLUGIN), set.read(lag), set.read(CODES)), (b"plugin".to_vec(), b"ON 1".to_vec(), gct(1)));
    assert_eq!(set.read(PROFILE).len(), profile::SIZE);

    set.make(Kind { online: true, less_lag: false }, PlayerFiles::default(), None, None).await.unwrap();
    assert_eq!(set.read(lag), b"OFF1");
    // (Who was signed in stays so.)
    assert!(set.has(PROFILE));

    set.make(Kind { online: false, less_lag: true }, PlayerFiles::default(), Some(user), None).await.unwrap();
    assert!(!set.has(PLUGIN));
    assert_eq!(set.read(CODES), lag_codes::add_to(&gct(1)).unwrap());

    set.make(PLAIN, PlayerFiles::default(), None, None).await.unwrap();
    assert_eq!(set.read(CODES), gct(1));
}

#[cfg(windows)]
#[tokio::test]
async fn a_plugin_windows_unpacked_without_the_archive_flag_gets_it() {
    use std::os::windows::fs::MetadataExt;
    let set = set_up("flag").await;
    let online = Kind { online: true, less_lag: true };
    set.make(online, PlayerFiles::default(), None, None).await.unwrap();
    let plugin = on(&set.dir.join("to"), PLUGIN);
    let flag = || std::fs::metadata(&plugin).unwrap().file_attributes() & 0x20;
    assert!(std::process::Command::new("attrib").arg("-A").arg(&plugin).status().unwrap().success());
    assert_eq!(flag(), 0);
    set.make(online, PlayerFiles::default(), None, None).await.unwrap();
    assert_eq!((flag(), set.read(PLUGIN)), (0x20, b"plugin".to_vec()));
}

#[tokio::test]
async fn other_mods_plugins_make_room_for_brawl_onlines() {
    let set = set_up("others").await;
    let dir = on(&set.dir.join("to"), "Project+/pf/plugins");
    let put = |name: &str, data: &[u8]| std::fs::write(dir.join(name), data).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["TrainingMode.rel", "ponline.REL", "AsyncRSP.rel", "._PPOnline.rel", "bo-player.bin"] {
        put(name, name.as_bytes());
    }
    let there = || {
        let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    };
    // Without Brawl Online they are the player's business.
    set.make(PLAIN, PlayerFiles::default(), None, None).await.unwrap();
    assert!(there().contains(&"TrainingMode.rel".to_owned()) && !dir.join("Old").exists());

    let online = Kind { online: true, less_lag: true };
    set.make(online, PlayerFiles::default(), None, None).await.unwrap();
    assert_eq!(there(), ["._PPOnline.rel", "AsyncRSP.rel", "Old", "PPOnline.rel", "bo-player.bin"]);
    assert_eq!(set.read("Project+/pf/plugins/Old/TrainingMode.rel"), b"TrainingMode.rel");
    assert!(set.has("Project+/pf/plugins/Old/ponline.REL"));
    assert_eq!(set.read("Project+/pf/plugins/Old/README.txt"), b"Moved to make room for BrawlOnline's In-Game plugin\r\n");

    // Put back, and moved again: the first one stays.
    put("TrainingMode.rel", b"newer");
    set.make(online, PlayerFiles::default(), None, None).await.unwrap();
    assert_eq!((set.read("Project+/pf/plugins/Old/TrainingMode.rel"), set.read("Project+/pf/plugins/Old/TrainingMode (2).rel")), (b"TrainingMode.rel".to_vec(), b"newer".to_vec()));
}

#[tokio::test]
async fn the_players_files_go_over_the_releases_and_off_again() {
    let set = set_up("player").await;
    let song = set.dir.join("mine.brstm");
    std::fs::write(&song, b"my song").unwrap();
    // (Its case is the PC card's: the file stays one.)
    let player = PlayerFiles {
        files: vec![CardFile { path: "/Project+/pf/Fighter/Mario/fitmario00.pac".into(), data: b"skin".to_vec() }],
        hosted: vec![VirtualFile { path: "/Project+/pf/sound/strm/Mine.brstm".into(), host: song, size: 7 }],
        stage_select: Vec::new(),
    };
    set.make(PLAIN, player, None, None).await.unwrap();
    assert_eq!((set.read("Project+/pf/fighter/mario/FitMario00.pac"), set.read("Project+/pf/sound/strm/Mine.brstm")), (b"skin".to_vec(), b"my song".to_vec()));
    let names: Vec<_> = std::fs::read_dir(set.dir.join("to/Project+/pf")).unwrap().map(|f| f.unwrap().file_name()).collect();
    assert_eq!(names.iter().filter(|n| n.eq_ignore_ascii_case("fighter")).collect::<Vec<_>>(), ["fighter"]);
    set.make(PLAIN, PlayerFiles::default(), None, None).await.unwrap();
    assert_eq!(set.read("Project+/pf/fighter/mario/FitMario00.pac"), b"mario");
}

#[tokio::test]
async fn extra_slots_need_a_plugin_that_knows_them_and_go_with_the_skins() {
    let set = set_up("slots").await;
    let fetch = WithLocalFiles(&NodeFetch);
    assert!(!knows_slots(&set.site, true, &fetch, None).await.unwrap());
    std::fs::write(set.dir.join("downloads/BrawlOnline-Wii.zip"), zip_of(&[(PLUGIN, b"new: plugins/bo-skins.bin")])).unwrap();
    assert!(knows_slots(&set.site, true, &fetch, None).await.unwrap());
    let online = Kind { online: true, less_lag: true };
    let player = PlayerFiles { files: vec![CardFile { path: WII_SLOTS.into(), data: b"BOSK".to_vec() }], ..Default::default() };
    set.make(online, player, None, None).await.unwrap();
    assert!(set.has(&WII_SLOTS[1..]));
    // Without skins the lists are Project+'s again, and no slot is told of.
    set.make(online, PlayerFiles::default(), None, None).await.unwrap();
    assert!(!set.has(&WII_SLOTS[1..]));
}

#[tokio::test]
async fn the_players_files_and_brawl_onlines_are_part_of_the_progress() {
    let set = set_up("progress").await;
    let mine: Vec<PathBuf> = (0..4).map(|i| set.dir.join("to").join(format!("Project+/pf/sound/strm/Mine{i}.brstm"))).collect();
    let files = (0..4).map(|i| CardFile { path: format!("/Project+/pf/sound/strm/Mine{i}.brstm"), data: vec![i; 100] }).collect();
    let plugin = set.dir.join("to").join(PLUGIN);
    // What was on the card each time the bar moved.
    let told = std::sync::Mutex::new(Vec::new());
    let progress = |now: f64| told.lock().unwrap().push((now, mine.iter().filter(|f| f.exists()).count(), plugin.exists()));
    make(Make {
        release: &set.release,
        lite: &set.lite,
        website: &set.site,
        fetch: &WithLocalFiles(&NodeFetch),
        card: &set.dir.join("sd.raw"),
        player: PlayerFiles { files, ..Default::default() },
        kind: Kind { online: true, less_lag: true },
        user: None,
        to: &set.dir.join("to"),
        signal: None,
        free_bytes: None,
        progress: &progress,
    })
    .await
    .unwrap();
    let told = told.into_inner().unwrap();
    assert!(told.windows(2).all(|w| w[0].0 <= w[1].0 + 1e-9), "{told:?}");
    for count in 1..=4 {
        assert!(told.iter().any(|(now, mine, online)| *mine == count && !online && *now < 1.0), "{count}: {told:?}");
    }
    assert!(told.iter().all(|(now, mine, online)| *now < 1.0 - 1e-9 || (*mine == 4 && *online)), "{told:?}");
    assert_eq!(told.last().unwrap().0, 1.0);
}

#[tokio::test]
async fn saves_settings_and_other_files_on_the_card_stay() {
    let set = set_up("kept").await;
    let theirs = [(SAVE, "played"), (SETTINGS, "mine"), ("Project+/saves/adventure/Mine.sav", "more"), ("apps/other/boot.dol", "an app")];
    for (path, data) in theirs {
        write(&set.dir.join("to").join(path), data.as_bytes()).unwrap();
    }
    for online in [true, false] {
        set.make(Kind { online, less_lag: true }, PlayerFiles::default(), None, None).await.unwrap();
        for (path, data) in theirs {
            assert_eq!(set.read(path), data.as_bytes(), "{path}");
        }
        assert_eq!(set.read("Project+/pf/menu/Changed.pac"), b"stock!");
    }
    // An empty one is what a card pulled out half way leaves.
    std::fs::write(set.dir.join("to").join(SAVE), b"").unwrap();
    set.make(PLAIN, PlayerFiles::default(), None, None).await.unwrap();
    assert_eq!((set.read(SAVE), set.read(SETTINGS)), (b"blank".to_vec(), b"mine".to_vec()));
}

#[tokio::test]
async fn another_release_or_a_stop_makes_nothing() {
    let mut set = set_up("other").await;
    let abort = AbortController::new();
    abort.abort();
    assert!(set.make(PLAIN, PlayerFiles::default(), None, Some(&abort.signal())).await.is_err());
    set.release.files = "0".repeat(64);
    let err = set.make(PLAIN, PlayerFiles::default(), None, None).await.unwrap_err();
    assert!(err.message.contains("has changed"), "{}", err.message);
    assert!(!set.has(CODES));
}

#[test]
fn a_card_a_wii_cant_read_is_told() {
    let wrong = |format: &str, drive| is_wrong(format.into(), drive);
    assert_eq!((wrong("exFAT", true), wrong("exfat", false), wrong("NTFS", true)), (Some("exFAT".into()), Some("exFAT".into()), Some("NTFS".into())));
    for (format, drive) in [("FAT32", true), ("FAT", true), ("NTFS", false), ("apfs", false), ("msdos", false)] {
        assert_eq!(wrong(format, drive), None, "{format} {drive}");
    }
    // The real question, of this PC's disk.
    let here = ppo_dolphin_install::disk_space::disk_format(&std::env::temp_dir());
    assert!(cfg!(target_os = "linux") || here.is_some_and(|f| !f.is_empty()));
}

#[test]
fn a_card_goes_in_a_folder_of_its_own_or_on_the_drive() {
    let dir = std::env::temp_dir().join(format!("wii-card-root-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sd/Project+")).unwrap();
    assert_eq!(root_in(&dir), dir.join(FOLDER));
    assert_eq!(root_in(&dir.join(FOLDER)), dir.join(FOLDER));
    assert_eq!(root_in(&dir.join("sd")), dir.join("sd"));
    #[cfg(windows)]
    assert_eq!(root_in(Path::new("F:\\")), Path::new("F:\\"));
    #[cfg(not(windows))]
    assert_eq!(root_in(Path::new("/")), Path::new("/"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn a_card_without_the_room_gets_wii_lite() {
    let set = set_up("lite").await;
    let online = Kind { online: true, less_lag: true };
    let on_a_card = |room| set.make_with(Some(room), online, PlayerFiles::default(), None, None);
    let song = "Project+/pf/sound/strm/Song.brstm";
    // Eight files, one of two clusters, and ours, which are two.
    assert!(on_a_card(9).await.is_err());
    assert!(!set.has(song));
    assert!(on_a_card(10).await.unwrap().lite);
    assert_eq!((set.read(song), set.read(CODES), set.read(PLUGIN)), (b"lite".to_vec(), gct(1), b"plugin".to_vec()));
    // Made again with nothing left, it stays Lite; with room it gets the release's song.
    assert!(on_a_card(0).await.unwrap().lite);
    assert!(!on_a_card(1).await.unwrap().lite);
    assert_eq!(set.read(song), SONG);
}

/// Answers that break off after `gives` bytes, but for those of the lists.
struct Breaks {
    gives: usize,
    asked: std::sync::atomic::AtomicU32,
}

struct Broken(Option<Vec<u8>>);

impl ppo_dolphin_install::fetch::Body for Broken {
    fn chunk(&mut self) -> ppo_dolphin_install::BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move { self.0.take().map(Some).ok_or_else(|| JsError::error("terminated")) })
    }
}

impl Fetch for Breaks {
    fn fetch<'a>(&'a self, request: ppo_dolphin_install::fetch::Request<'a>) -> ppo_dolphin_install::BoxFuture<'a, InstallResult<ppo_dolphin_install::fetch::Response>> {
        Box::pin(async move {
            self.asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let mut answer = WithLocalFiles(&NodeFetch).fetch(request).await?;
            let mut body = answer.body.take().unwrap();
            let mut data = Vec::new();
            while let Some(piece) = body.chunk().await.unwrap() {
                data.extend(piece);
            }
            data.truncate(self.gives);
            answer.body = Some(Box::new(Broken(Some(data))));
            Ok(answer)
        })
    }
}

#[tokio::test]
async fn a_download_goes_on_where_it_broke_off() {
    let set = set_up("breaks").await;
    let zip = open_remote_zip(&set.release.url, OpenRemoteZip { fetch: Some(&WithLocalFiles(&NodeFetch)), signal: None }).await.unwrap();
    let to = set.dir.join("to");
    let items: Vec<ExtractItem> = entries_of(&zip, true).unwrap().into_iter().map(|(p, entry)| ExtractItem { entry, file: on(&to, &p).to_string_lossy().into_owned() }).collect();
    let fetch = |gives| Breaks { gives, asked: Default::default() };
    // Never the whole song: given up after a few tries.
    let short = fetch(20_000);
    let err = download(&zip, &items, &short, None, &mut |_, _| {}).await.unwrap_err();
    assert_eq!((err.message.as_str(), short.asked.into_inner() > 1), ("terminated", true));
    assert!(set.has("Project+/pf/fighter/mario/FitMario00.pac") && !set.has("Project+/pf/sound/strm/Song.brstm"));
    // The song and no more, then the rest.
    let long = fetch(40_200);
    let mut told = Vec::new();
    download(&zip, &items, &long, None, &mut |now, of| told.push((now, of))).await.unwrap();
    assert_eq!(set.read("Project+/pf/sound/strm/Song.brstm"), SONG);
    assert!(long.asked.into_inner() > 1 && told.windows(2).all(|w| w[0].0 < w[1].0), "{told:?}");
    assert!(told.last().is_some_and(|(now, of)| now == of));
}

#[test]
fn a_card_too_small_is_told_how_much_is_needed() {
    let to = std::env::temp_dir();
    let told = ensure_room(&to, 1_900_000_000, Some(9.7e8)).unwrap_err().message;
    assert!(told.starts_with("Not enough disk space on ") && told.ends_with(" for the Wii SD card: 1.9 GB needed, 970 MB free."), "{told}");
    // A card that has it all already, one of 2 GB, and one that can't be asked.
    assert_eq!(ensure_room(&to, 0, Some(1e6)), Ok(()));
    assert_eq!(ensure_room(&to, 1_900_000_000, Some(1.97e9)), Ok(()));
    assert_eq!(ensure_room(&to, 1_900_000_000, None), Ok(()));
}
