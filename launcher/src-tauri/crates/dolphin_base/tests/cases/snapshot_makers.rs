//! `snapshot_makers`'s cases, and the recorded answers of tests/golden/snapshot.json.

use crate::support::{exists, golden, strings, write, TempDir};
use ppo_dolphin_base::node_path;
use ppo_dolphin_base::snapshot_makers::{
    file_stamp, folder_stamp, order_snapshot_targets, save_stamp, settings_stamp, snapshot_key_file, snapshot_settings,
    target_stamp, SettingsFile, SnapshotEngine, SnapshotMakers, SnapshotMakersOptions, SnapshotTarget, SNAPSHOT_IDLE_MS,
    SNAPSHOT_REMAKE_MS,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn cobalt() -> SnapshotTarget {
    SnapshotTarget {
        engine: SnapshotEngine::Dolphin,
        key: "Cobalt:ee8a6422b0cd2077861a51574b09e742".into(),
        name: "Cobalt X".into(),
        card: String::new(),
        boot: String::new(),
        folder: None,
    }
}

// game switch snapshots made ahead

#[derive(Default)]
struct State {
    busy: bool,
    inputs: String,
    made: Vec<String>,
    ok: bool,
    hold: bool,
    /// The clock (ms).
    now: i64,
    /// SNAPSHOT_IDLE_MS's stand-in: none unless given.
    idle_ms: Option<i64>,
    /// Keep the parts file (SnapshotMakersOptions::parts_file).
    parts: bool,
    logged: Vec<String>,
}

type Shared = Arc<Mutex<State>>;

fn state(busy: bool, inputs: &str, ok: bool) -> Shared {
    Arc::new(Mutex::new(State { busy, inputs: inputs.into(), ok, ..Default::default() }))
}

fn makers(dir: &str, state: &Shared) -> SnapshotMakers {
    let sav = {
        let dir = dir.to_string();
        move |t: &SnapshotTarget| node_path::join(&[&dir, t.engine.as_str(), &format!("{}.sav", snapshot_key_file(&t.key))])
    };
    let (idle_ms, parts) = {
        let state = state.lock().unwrap();
        (state.idle_ms, state.parts)
    };
    SnapshotMakers::new(SnapshotMakersOptions {
        busy: {
            let state = state.clone();
            Box::new(move || state.lock().unwrap().busy)
        },
        targets: Box::new(|| Box::pin(async { Ok(vec![cobalt()]) })),
        inputs: {
            let state = state.clone();
            Box::new(move |_| {
                let inputs = state.lock().unwrap().inputs.clone();
                Box::pin(async move { Ok(vec![inputs]) })
            })
        },
        snapshot_path: Box::new(sav.clone()),
        make: {
            let state = state.clone();
            Box::new(move |t, signal| {
                let (state, sav) = (state.clone(), sav.clone());
                Box::pin(async move {
                    let (hold, ok) = {
                        let mut state = state.lock().unwrap();
                        state.made.push(t.key.clone());
                        (state.hold, state.ok)
                    };
                    if hold {
                        signal.cancelled().await;
                        return Ok(false);
                    }
                    if ok {
                        let file = sav(&t);
                        std::fs::create_dir_all(node_path::dirname(&file)).unwrap();
                        write(&file, "sav");
                        write(&file.replace(".sav", ".json"), "{}");
                    }
                    Ok(ok)
                })
            })
        },
        record_file: {
            let dir = dir.to_string();
            Box::new(move || node_path::join(&[&dir, "made.json"]))
        },
        parts_file: parts.then(|| {
            let dir = dir.to_string();
            Box::new(move || node_path::join(&[&dir, "made-from.json"])) as Box<dyn Fn() -> String + Send + Sync>
        }),
        input_names: &["Brawl save"],
        log: {
            let state = state.clone();
            Box::new(move |message| state.lock().unwrap().logged.push(message.to_string()))
        },
        interval_ms: None,
        fingerprint: None,
        idle_ms: Some(idle_ms.unwrap_or(0)),
        now: Some({
            let state = state.clone();
            Arc::new(move || state.lock().unwrap().now)
        }),
    })
}

async fn pass(m: &SnapshotMakers) {
    m.kick();
    m.look_ended().await;
    // (A launch after it: the next makers wait for the idle time again.)
    m.stop().await;
}

fn made(state: &Shared) -> Vec<String> {
    state.lock().unwrap().made.clone()
}

#[test]
fn names_a_snapshots_file_as_the_core_does() {
    assert_eq!(snapshot_key_file("Project+:bc29 x/y"), "Project+_bc29_x_y");
}

#[tokio::test]
async fn makes_a_missing_snapshot_once_and_again_when_what_went_into_it_changes() {
    let tmp = TempDir::new("snapshot-makers-");
    let state = state(false, "save 1", true);
    let m = makers(&tmp.str(), &state);
    pass(&m).await;
    pass(&m).await;
    assert_eq!(made(&state), vec![cobalt().key]);
    state.lock().unwrap().inputs = "save 2".into();
    state.lock().unwrap().now = SNAPSHOT_REMAKE_MS;
    pass(&m).await;
    assert_eq!(made(&state), vec![cobalt().key, cobalt().key]);
}

#[tokio::test]
async fn the_log_says_what_changed_when_a_snapshot_is_made_again() {
    // Bug report #747: every snapshot was made again now and then, and the log could not say why.
    let tmp = TempDir::new("snapshot-makers-");
    let state = state(false, "save 1", true);
    state.lock().unwrap().parts = true;
    let m = makers(&tmp.str(), &state);
    pass(&m).await;
    state.lock().unwrap().inputs = "save 2".into();
    state.lock().unwrap().now = SNAPSHOT_REMAKE_MS;
    pass(&m).await;
    std::fs::remove_file(node_path::join(&[&tmp.str(), "dolphin", &format!("{}.sav", snapshot_key_file(&cobalt().key))])).unwrap();
    state.lock().unwrap().now = 2 * SNAPSHOT_REMAKE_MS;
    pass(&m).await;
    let logged = state.lock().unwrap().logged.clone();
    let whys: Vec<&str> = logged.iter().map(|l| l.split_once(" ms ").map_or(l.as_str(), |(_, why)| why)).collect();
    assert_eq!(whys, ["(the first one)", "(made again: Brawl save changed)", "(made again: its files were gone)"], "{logged:?}");
    assert!(logged[0].starts_with("Game switch snapshot of Cobalt X (dolphin) made in "), "{logged:?}");
}

#[tokio::test]
async fn makes_one_snapshot_at_most_every_ten_minutes_whatever_keeps_changing() {
    let tmp = TempDir::new("snapshot-makers-");
    let state = state(false, "save 1", true);
    let m = makers(&tmp.str(), &state);
    pass(&m).await;
    state.lock().unwrap().inputs = "save 2".into();
    state.lock().unwrap().now = SNAPSHOT_REMAKE_MS - 1;
    pass(&m).await;
    assert_eq!(made(&state), vec![cobalt().key]);
    // A failed one too, its inputs changed meanwhile.
    state.lock().unwrap().ok = false;
    state.lock().unwrap().now = SNAPSHOT_REMAKE_MS;
    pass(&m).await;
    state.lock().unwrap().inputs = "save 3".into();
    state.lock().unwrap().now = 2 * SNAPSHOT_REMAKE_MS - 1;
    pass(&m).await;
    assert_eq!(made(&state), vec![cobalt().key, cobalt().key]);
    state.lock().unwrap().now = 2 * SNAPSHOT_REMAKE_MS;
    pass(&m).await;
    assert_eq!(made(&state), vec![cobalt().key, cobalt().key, cobalt().key]);
}

#[tokio::test]
async fn waits_two_minutes_after_a_game_before_a_maker_starts() {
    let tmp = TempDir::new("snapshot-makers-");
    // The launcher opened at 0.
    let state = state(false, "x", true);
    state.lock().unwrap().idle_ms = Some(SNAPSHOT_IDLE_MS);
    let m = makers(&tmp.str(), &state);
    state.lock().unwrap().now = SNAPSHOT_IDLE_MS - 1;
    m.kick();
    m.stop().await;
    assert!(made(&state).is_empty());
    // A game ran until 10 s later; a launch (stop) counts as one too.
    state.lock().unwrap().now = SNAPSHOT_IDLE_MS;
    state.lock().unwrap().busy = true;
    m.kick();
    state.lock().unwrap().now += 10_000;
    m.kick();
    state.lock().unwrap().busy = false;
    state.lock().unwrap().now += SNAPSHOT_IDLE_MS - 1;
    m.kick();
    assert!(made(&state).is_empty());
    state.lock().unwrap().now += 1;
    m.kick();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(made(&state), vec![cobalt().key]);
}

#[tokio::test]
async fn makes_nothing_while_a_game_runs() {
    let tmp = TempDir::new("snapshot-makers-");
    let state = state(true, "x", true);
    pass(&makers(&tmp.str(), &state)).await;
    assert!(made(&state).is_empty());
}

#[tokio::test]
async fn does_not_try_a_failed_one_again_for_the_same_inputs() {
    let tmp = TempDir::new("snapshot-makers-");
    let state = state(false, "x", false);
    let m = makers(&tmp.str(), &state);
    pass(&m).await;
    pass(&m).await;
    assert_eq!(made(&state), vec![cobalt().key]);
}

#[tokio::test]
async fn stops_the_maker_running_when_a_game_starts() {
    let tmp = TempDir::new("snapshot-makers-");
    let state = state(false, "x", true);
    state.lock().unwrap().hold = true;
    let m = makers(&tmp.str(), &state);
    m.kick();
    for _ in 0..50 {
        if !made(&state).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    m.stop().await;
    assert_eq!(made(&state), vec![cobalt().key]);
    assert!(!exists(&tmp.join(&["made.json"])));
}

/// (The record file's text, which the next launcher run reads.)
#[tokio::test]
async fn writes_the_record_as_recorded() {
    let tmp = TempDir::new("snapshot-makers-");
    write(&tmp.join(&["made.json"]), r#"{"emissary/Old":"abc","n":1.0}"#);
    let state = state(false, "save 1", true);
    pass(&makers(&tmp.str(), &state)).await;
    let stamp = target_stamp(&cobalt(), &["save 1".to_string()]).await;
    assert_eq!(
        crate::support::read(&tmp.join(&["made.json"])),
        format!("{{\n \"emissary/Old\": \"abc\",\n \"n\": 1,\n \"dolphin/{}\": \"{stamp}\"\n}}", cobalt().key)
    );
}

// the Brawl save as a snapshot holds it

async fn save(dir: &TempDir, edit: impl FnOnce(&mut Vec<u8>)) -> String {
    let mut b = vec![0x11u8; 0xc680];
    edit(&mut b);
    write(&dir.join(&["autosv0.bin"]), &b);
    write(&dir.join(&["autosv1.bin"]), &b);
    save_stamp(&dir.str()).await
}

fn write_u32_be(b: &mut [u8], value: u32, at: usize) {
    b[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

#[tokio::test]
async fn stays_the_same_over_what_a_session_writes_counters_play_time_online_rules_padding_the_checksum() {
    let dir = TempDir::new("snapshot-save-");
    write(&dir.join(&["collect.vff"]), "album");
    let before = save(&dir, |_| {}).await;
    let same = save(&dir, |b| {
        write_u32_be(b, 0x398, 0x2bc); // the boots
        write_u32_be(b, 0x3b673, 0x2dc);
        write_u32_be(b, 0x7c604, 0x800); // play time
        b[0x821] = 6; // the rules an online game set
        b[0xc660..0xc67c].fill(0xcc); // EmissaryRecomp's padding
        write_u32_be(b, 0xf6f95114, 0xc67c); // the checksum
    })
    .await;
    assert_eq!(same, before);
}

#[tokio::test]
async fn changes_with_a_name_tag_an_option_or_the_saves_other_files() {
    let dir = TempDir::new("snapshot-save-");
    write(&dir.join(&["collect.vff"]), "album");
    let before = save(&dir, |_| {}).await;
    // b.write("ｋ", 0x44b0, "utf16le")
    assert_ne!(save(&dir, |b| b[0x44b0..0x44b2].copy_from_slice(&0xff4bu16.to_le_bytes())).await, before);
    assert_ne!(save(&dir, |b| b[0x82c] = 0).await, before); // a pad's rumble
    assert_eq!(save(&dir, |_| {}).await, before);
    write(&dir.join(&["collect.vff"]), "album 2");
    assert_ne!(save(&dir, |_| {}).await, before);
}

#[tokio::test]
async fn is_none_without_a_save() {
    let dir = TempDir::new("snapshot-save-");
    assert_eq!(save_stamp(&dir.join(&["nothing"])).await, "none");
}

// the settings a snapshot holds

fn dolphin_ini() -> String {
    [
        "[General]",
        "ISOPaths = 1",
        "ISOPath0 = C:\\Games",
        "WirelessMac = 00:17:ab:fa:df:93",
        "[Core]",
        "MMU = False",
        "GFXBackend = D3D12",
        "SIDevice0 = 12",
        "[DSP]",
        "DSPHLE = True",
        "Volume = 100",
        "[Online]",
        "InputDelay = 1",
        "OfflineInputDelay = 0",
        "Music = True",
        "ChatWindow = 2 273 396 1375 972 0",
        "[Analytics]",
        "ID = abc",
    ]
    .join("\r\n")
}

fn dolphin(text: &str) -> String {
    snapshot_settings(SettingsFile::DolphinIni, text).unwrap()
}

fn gfx(text: &str) -> String {
    snapshot_settings(SettingsFile::GfxIni, text).unwrap()
}

#[test]
fn leaves_out_the_launchers_own_settings_the_chat_window_the_game_list_and_what_the_maker_sets_itself() {
    let changed = dolphin_ini()
        .replace("InputDelay = 1", "InputDelay = 3")
        .replace("OfflineInputDelay = 0", "OfflineInputDelay = 2")
        .replace("ChatWindow = 2 273 396 1375 972 0", "ChatWindow = 2 10 10 800 600 1")
        .replace("ISOPath0 = C:\\Games", "ISOPath0 = D:\\Games")
        .replace("GFXBackend = D3D12", "GFXBackend = Vulkan")
        .replace("SIDevice0 = 12", "SIDevice0 = 6")
        .replace("Volume = 100", "Volume = 0")
        .replace("ID = abc", "ID = def");
    assert_eq!(dolphin(&changed), dolphin(&dolphin_ini()));
}

#[test]
fn keeps_the_engines_settings_and_the_music_switch() {
    let ini = dolphin_ini();
    let base = dolphin(&ini);
    assert_ne!(dolphin(&ini.replace("MMU = False", "MMU = True")), base);
    assert_ne!(dolphin(&ini.replace("DSPHLE = True", "DSPHLE = False")), base);
    assert_ne!(dolphin(&ini.replace("Music = True", "Music = False")), base);
    assert_ne!(dolphin(&format!("{ini}\n[Core]\nCPUCore = 0")), base);
}

#[test]
fn is_the_same_in_another_order() {
    let ini = dolphin_ini();
    let lines: Vec<&str> = ini.split("\r\n").collect();
    let reordered = [&lines[4..8], &lines[0..4], &lines[8..]].concat().join("\n");
    assert_eq!(dolphin(&reordered), dolphin(&ini));
}

#[test]
fn keeps_gfx_inis_copies_to_ram_not_how_the_game_draws() {
    let text = "[Settings]\nInternalResolution = 4\n[Enhancements]\nPostProcessingShader = \n[Hacks]\nEFBToTextureEnable = False";
    let base = gfx(text);
    assert_eq!(gfx(&text.replace("InternalResolution = 4", "InternalResolution = 2")), base);
    assert_ne!(gfx(&text.replace("EFBToTextureEnable = False", "EFBToTextureEnable = True")), base);
}

// the order snapshots are made in

fn t(engine: SnapshotEngine, key: &str) -> SnapshotTarget {
    SnapshotTarget { engine, key: key.into(), name: key.into(), card: String::new(), boot: String::new(), folder: None }
}

fn ids(ts: &[SnapshotTarget]) -> Vec<String> {
    ts.iter().map(|x| format!("{}/{}", x.engine.as_str(), x.key)).collect()
}

#[test]
fn makes_the_last_searchs_games_first_the_engine_play_plays_with_first_among_them() {
    use SnapshotEngine::{Dolphin, Emissary};
    let targets = vec![
        t(Dolphin, "Project+"),
        t(Emissary, "Project+"),
        t(Dolphin, "rex_"),
        t(Emissary, "rex_"),
        t(Dolphin, "Cobalt"),
        t(Emissary, "Cobalt"),
        t(Dolphin, "vBrawl"),
        t(Emissary, "vBrawl"),
    ];
    let searched = ["Project+".to_string(), "vBrawl".to_string(), "Cobalt".to_string()];
    assert_eq!(
        ids(&order_snapshot_targets(targets, &searched, Emissary)),
        vec![
            "emissary/Project+",
            "emissary/Cobalt",
            "emissary/vBrawl",
            "dolphin/Project+",
            "dolphin/Cobalt",
            "dolphin/vBrawl",
            "emissary/rex_",
            "dolphin/rex_",
        ]
    );
}

#[test]
fn keeps_the_given_order_with_no_search_and_dolphin_playing() {
    use SnapshotEngine::Dolphin;
    let targets = vec![t(Dolphin, "Project+"), t(Dolphin, "rex_"), t(Dolphin, "Cobalt")];
    assert_eq!(ids(&order_snapshot_targets(targets.clone(), &[], Dolphin)), ids(&targets));
}

// The golden file.

fn engine(value: &serde_json::Value) -> SnapshotEngine {
    serde_json::from_value(value.clone()).unwrap()
}

#[tokio::test]
async fn golden_settings_a_snapshot_holds() {
    let g = golden("snapshot");
    let tmp = TempDir::new("snapshot-golden-");
    let file = tmp.join(&["settings.ini"]);
    let cases = g["settings"].as_array().unwrap();
    assert!(cases.len() > 50);
    for case in cases {
        let name = if case["name"] == "GFX.ini" { SettingsFile::GfxIni } else { SettingsFile::DolphinIni };
        let text = case["text"].as_str().unwrap();
        match snapshot_settings(name, text) {
            Ok(out) => assert_eq!(out, case["out"].as_str().unwrap_or("(an error)"), "{case}"),
            Err(err) => assert_eq!(err.message, case["error"].as_str().unwrap_or("(no error)"), "{case}"),
        }
        write(&file, text);
        assert_eq!(settings_stamp(name, &file).await, case["stamp"].as_str().unwrap(), "{case}");
    }
    assert_eq!(settings_stamp(SettingsFile::DolphinIni, &tmp.join(&["missing.ini"])).await, g["missingStamp"].as_str().unwrap());
    write(&file, [0x5b, 0x41, 0x5d, 0x0a, 0x6b, 0xff, 0x20, 0x3d, 0x20, 0xc3, 0x28, 0x0a]);
    assert_eq!(settings_stamp(SettingsFile::DolphinIni, &file).await, g["bytesStamp"].as_str().unwrap());
    for case in g["keyFiles"].as_array().unwrap() {
        assert_eq!(snapshot_key_file(case["key"].as_str().unwrap()), case["out"].as_str().unwrap());
    }
}

#[tokio::test]
async fn golden_stamps_of_files_folders_and_saves() {
    let g = golden("snapshot");
    let tmp = TempDir::new("snapshot-golden-");
    for (i, case) in g["saves"].as_array().unwrap().iter().enumerate() {
        let folder = tmp.join(&[&format!("save-{i}")]);
        std::fs::create_dir(&folder).unwrap();
        for f in case["files"].as_array().unwrap() {
            let (size, seed) = (f["size"].as_u64().unwrap() as usize, f["seed"].as_u64().unwrap() as usize);
            let bytes: Vec<u8> = (0..size).map(|b| ((b * 7 + seed) & 0xff) as u8).collect();
            let file = node_path::join(&[&folder, f["name"].as_str().unwrap()]);
            write(&file, bytes);
            // The time the recorded file had (its `mtimeMs`).
            let nanos = (f["mtimeMs"].as_f64().unwrap() * 1e6).round() as u64;
            let modified = std::time::UNIX_EPOCH + Duration::from_nanos(nanos);
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(modified).unwrap();
            assert_eq!(file_stamp(&file).await, f["fileStamp"].as_str().unwrap(), "{f}");
        }
        assert_eq!(folder_stamp(&folder).await, case["folderStamp"].as_str().unwrap(), "save {i}");
        assert_eq!(save_stamp(&folder).await, case["saveStamp"].as_str().unwrap(), "save {i}");
        let mut target = SnapshotTarget {
            engine: SnapshotEngine::Dolphin,
            key: "Project+:abc".into(),
            name: "Project+".into(),
            card: node_path::join(&[&folder, "autosv0.bin"]),
            boot: node_path::join(&[&folder, "collect.vff"]),
            folder: None,
        };
        let extra = ["engine 1".to_string(), "settings".to_string()];
        assert_eq!(target_stamp(&target, &extra).await, case["targetStamp"].as_str().unwrap(), "save {i}");
        target.engine = SnapshotEngine::Emissary;
        target.key = "k|ey".into();
        assert_eq!(target_stamp(&target, &[]).await, case["targetStampEmissary"].as_str().unwrap(), "save {i}");
    }
    let nothing = tmp.join(&["nothing"]);
    assert_eq!(file_stamp(&nothing).await, g["none"]["fileStamp"].as_str().unwrap());
    assert_eq!(folder_stamp(&nothing).await, g["none"]["folderStamp"].as_str().unwrap());
    assert_eq!(save_stamp(&nothing).await, g["none"]["saveStamp"].as_str().unwrap());
    let no_files = SnapshotTarget { key: "Cobalt:ee8a".into(), ..cobalt() };
    assert_eq!(target_stamp(&no_files, &["x".to_string()]).await, g["none"]["targetStamp"].as_str().unwrap());
}

#[test]
fn golden_order() {
    let g = golden("snapshot");
    for case in g["orders"].as_array().unwrap() {
        // (Each target named by its place, to tell equal ones apart.)
        let targets: Vec<SnapshotTarget> = case["targets"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, target)| SnapshotTarget { name: i.to_string(), ..t(engine(&target["engine"]), target["key"].as_str().unwrap()) })
            .collect();
        let ordered = order_snapshot_targets(targets, &strings(&case["searched"]), engine(&case["playsWith"]));
        let out: Vec<String> = ordered.iter().map(|x| format!("{}/{}/{}", x.engine.as_str(), x.key, x.name)).collect();
        assert_eq!(out, strings(&case["out"]), "{case}");
    }
}
