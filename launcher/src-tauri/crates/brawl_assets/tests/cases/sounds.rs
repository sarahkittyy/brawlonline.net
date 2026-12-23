//! The launcher's sounds from the game's sound archive.

use ppo_brawl_assets::catalog::{BRSAR_FILE, SOUND_ROLES};
use ppo_brawl_assets::extract::{
    extract_missing_sounds, read_manifest, run_extraction, sounds_outdated, DiscInput, MissingSoundsOptions, RunOptions,
};
use ppo_brawl_assets::formats::brsar::{build_brsar, BuildBrsarFile, BuildBrsarGroup, BuildBrsarSound};
use ppo_brawl_assets::formats::rwsd::{
    build_rwsd, wave_encoding, BuildRwsdChannel, BuildRwsdEntry, BuildRwsdWave, BuiltRwsd,
};
use ppo_brawl_assets::formats::sawnd::build_sawnd;
use ppo_brawl_assets::node_path;
use ppo_brawl_assets::sources::{DiscFolderSource, GameFileSource};
use ppo_brawl_assets::wav::decode_wav;
use serde_json::{json, Value};

use crate::common::{path_text as text, FakeSource, TempDir};

// Synthetic sound archives only: PCM16 ramps under the catalog's symbol names, no game audio.

fn sound_name(role: &str) -> &'static str {
    SOUND_ROLES.iter().find(|r| r.role == role).unwrap().candidates[0].sound
}

fn pcm_rwsd(samples: &[i16], sample_rate: u32) -> BuiltRwsd {
    let data: Vec<u8> = samples.iter().flat_map(|s| s.to_be_bytes()).collect();
    build_rwsd(
        &[BuildRwsdEntry { wave_index: 0, ..Default::default() }],
        &[BuildRwsdWave {
            encoding: wave_encoding::PCM16,
            sample_rate,
            sample_count: samples.len() as u64,
            channels: vec![BuildRwsdChannel { data, ..Default::default() }],
            ..Default::default()
        }],
    )
}

fn ramp(n: i32, step: i32) -> Vec<i16> {
    (0..n).map(|i| (i * step) as i16).collect()
}

/// Group 0 holds the invite, match-found and room-joined sounds, group 1 the chat sound (as the disc's joucyu and Fox groups do).
fn make_archive() -> Vec<u8> {
    let common = pcm_rwsd(&ramp(3200, 3), 32000); // 100 ms
    let fox = pcm_rwsd(&ramp(640, -5), 32000); // 20 ms
    let sound = |name: &str, file_id: i32| BuildBrsarSound { name: name.to_string(), file_id, index: 0, ..Default::default() };
    let group = |name: &str, file_id: i32, rwsd: BuiltRwsd| BuildBrsarGroup {
        name: name.to_string(),
        files: vec![BuildBrsarFile { file_id, header: rwsd.header, wave_data: rwsd.wave_data }],
    };
    build_brsar(
        &[
            sound("snd_se_common_unrelated", 0),
            sound(sound_name("invite"), 0),
            sound(sound_name("chat-message"), 1),
            sound(sound_name("match-found"), 0),
            sound(sound_name("room-joined"), 0),
        ],
        &[group("snd_group_joucyu", 0, common), group("snd_group_chara_Fox", 1, fox)],
    )
}

fn make_disc(root: &std::path::Path) -> String {
    let files = root.join("DATA").join("files");
    let mut file = files.clone();
    file.extend(BRSAR_FILE.split('/'));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::create_dir_all(files.join("system")).unwrap();
    std::fs::write(file, make_archive()).unwrap();
    text(root)
}

fn fake_sd(files: &[(&str, Vec<u8>)]) -> FakeSource {
    FakeSource::sd("fake-sd", files)
}

fn folder(path: &str, cache_dir: &str) -> MissingSoundsOptions {
    MissingSoundsOptions {
        disc: DiscInput::Folder { path: path.to_string() },
        sd_raw_path: None,
        cache_dir: cache_dir.to_string(),
        tmp_dir: None,
    }
}

fn read(cache_dir: &str, parts: &[&str]) -> Vec<u8> {
    let mut all = vec![cache_dir];
    all.extend_from_slice(parts);
    std::fs::read(node_path::join(&all)).unwrap()
}

// describe: "sound extraction (synthetic archive)"

#[test]
fn writes_sounds_role_wav_from_the_disc_and_records_them_in_the_manifest() {
    let tmp = TempDir::new("brawl-sounds-test-");
    let mut disc = DiscFolderSource::open(&make_disc(&tmp.join("disc"))).unwrap();
    let cache_dir = text(&tmp.join("cache"));
    let manifest = run_extraction(&mut disc, None, RunOptions::new(&cache_dir)).unwrap();
    ppo_common::assert_json_eq!(
        manifest["sounds"],
        json!({
            "chat-message": {
                "file": "sounds/chat-message.wav",
                "origin": "disc",
                "durationMs": 20,
                "sound": sound_name("chat-message"),
                "soundId": 2,
                "source": BRSAR_FILE,
            },
            "invite": {
                "file": "sounds/invite.wav",
                "origin": "disc",
                "durationMs": 100,
                "sound": sound_name("invite"),
                "soundId": 1,
                "source": BRSAR_FILE,
            },
            "match-found": {
                "file": "sounds/match-found.wav",
                "origin": "disc",
                "durationMs": 100,
                "sound": sound_name("match-found"),
                "soundId": 3,
                "source": BRSAR_FILE,
            },
            "room-joined": {
                "file": "sounds/room-joined.wav",
                "origin": "disc",
                "durationMs": 100,
                "sound": sound_name("room-joined"),
                "soundId": 4,
                "source": BRSAR_FILE,
            },
        })
    );
    let wav = decode_wav(&read(&cache_dir, &["sounds", "invite.wav"])).unwrap();
    assert_eq!(wav.sample_rate, 32000);
    assert_eq!(wav.channels[0][..4], [0, 3, 6, 9]);
    assert!(manifest.missing().iter().all(|m| !m.starts_with("sound:")));
}

#[test]
fn takes_a_sound_from_p_s_group_replacement_on_the_sd_card_else_from_the_disc() {
    let tmp = TempDir::new("brawl-sounds-test-");
    let mut disc = DiscFolderSource::open(&make_disc(&tmp.join("disc2"))).unwrap();
    let replaced = pcm_rwsd(&ramp(1600, 7), 16000);
    let mut sd = fake_sd(&[("sfx/000.sawnd", build_sawnd(0, &[(0, &replaced.header, &replaced.wave_data)]))]);
    let cache_dir = text(&tmp.join("cache2"));
    let manifest =
        run_extraction(&mut disc, Some(&mut sd as &mut dyn GameFileSource), RunOptions::new(&cache_dir)).unwrap();
    let invite = &manifest["sounds"]["invite"];
    assert_eq!((&invite["origin"], &invite["source"], &invite["durationMs"]), (&json!("sd"), &json!("sfx/000.sawnd"), &json!(100)));
    let chat = &manifest["sounds"]["chat-message"];
    ppo_common::assert_json_eq!((&chat["origin"], &chat["source"]), (&json!("disc"), &json!(BRSAR_FILE)));
    let wav = decode_wav(&read(&cache_dir, &["sounds", "invite.wav"])).unwrap();
    assert_eq!(wav.sample_rate, 16000);
    assert_eq!(wav.channels[0][..3], [0, 7, 14]);
}

#[test]
fn falls_back_to_the_disc_with_a_warning_when_the_sd_replacement_is_broken() {
    let tmp = TempDir::new("brawl-sounds-test-");
    let mut disc = DiscFolderSource::open(&make_disc(&tmp.join("disc3"))).unwrap();
    let mut sd = fake_sd(&[("sfx/000.sawnd", vec![2, 0, 0, 0, 7, 0, 0, 0, 0])]);
    let manifest =
        run_extraction(&mut disc, Some(&mut sd as &mut dyn GameFileSource), RunOptions::new(&text(&tmp.join("cache3"))))
            .unwrap();
    assert_eq!(manifest["sounds"]["invite"]["origin"], "disc");
    assert!(manifest.warnings().iter().any(|w| w.starts_with("sound invite (sd:")));
}

#[test]
fn records_missing_sounds_without_failing_the_extraction() {
    let tmp = TempDir::new("brawl-sounds-test-");
    let root = tmp.join("nodisc");
    std::fs::create_dir_all(root.join("system")).unwrap();
    let mut disc = DiscFolderSource::open(&text(&root)).unwrap();
    let manifest = run_extraction(&mut disc, None, RunOptions::new(&text(&tmp.join("c4")))).unwrap();
    ppo_common::assert_json_eq!(manifest["sounds"], json!({}));
    for wanted in ["sound:chat-message", "sound:invite", "sound:match-found", "sound:room-joined"] {
        assert!(manifest.missing().contains(&wanted), "{wanted}");
    }
}

#[test]
fn fills_the_sounds_into_a_cache_extracted_before_they_existed() {
    let tmp = TempDir::new("brawl-sounds-test-");
    let disc_root = make_disc(&tmp.join("disc5"));
    let cache_dir = text(&tmp.join("cache5"));
    assert_eq!(extract_missing_sounds(&folder(&disc_root, &cache_dir)).unwrap(), None);

    let full =
        run_extraction(&mut DiscFolderSource::open(&disc_root).unwrap(), None, RunOptions::new(&cache_dir)).unwrap();
    let mut old = full.0.clone();
    old.insert("extractedAt".to_string(), json!("2026-10-01T00:00:00.000Z"));
    old.shift_remove("sounds");
    std::fs::remove_dir_all(tmp.join("cache5").join("sounds")).unwrap();
    std::fs::write(tmp.join("cache5").join("manifest.json"), serde_json::to_string(&old).unwrap()).unwrap();

    let filled = extract_missing_sounds(&folder(&disc_root, &cache_dir)).unwrap().unwrap();
    assert_eq!(filled["extractedAt"], "2026-10-01T00:00:00.000Z");
    let mut roles: Vec<&String> = filled["sounds"].as_object().unwrap().keys().collect();
    roles.sort();
    assert_eq!(roles, ["chat-message", "invite", "match-found", "room-joined"]);
    assert!(tmp.join("cache5").join("sounds").join("chat-message.wav").exists());
    assert_eq!(read_manifest(&cache_dir).as_ref(), Some(&filled));
    // Already filled: nothing to do.
    assert_eq!(extract_missing_sounds(&folder(&text(&tmp.join("absent")), &cache_dir)).unwrap(), Some(filled));
}

#[test]
fn extracts_again_a_sound_the_catalog_has_replaced_since_the_chat_sound_was_brawl_s_shared_reflector() {
    let tmp = TempDir::new("brawl-sounds-test-");
    let disc_root = make_disc(&tmp.join("disc6"));
    let cache_dir = text(&tmp.join("cache6"));
    let full =
        run_extraction(&mut DiscFolderSource::open(&disc_root).unwrap(), None, RunOptions::new(&cache_dir)).unwrap();
    assert!(!sounds_outdated(&full.0).unwrap());

    let mut old = full.0.clone();
    let chat = old["sounds"]["chat-message"].as_object_mut().unwrap();
    chat.insert("sound".to_string(), json!("snd_se_fox_Special_L01"));
    chat.insert("durationMs".to_string(), json!(2027));
    old["warnings"].as_array_mut().unwrap().push(json!("sound chat-message (sd:snd_se_fox_Special_L01): stale"));
    std::fs::write(tmp.join("cache6").join("sounds").join("chat-message.wav"), "stale").unwrap();
    std::fs::write(tmp.join("cache6").join("manifest.json"), serde_json::to_string(&old).unwrap()).unwrap();
    assert!(sounds_outdated(&old).unwrap());

    let filled = extract_missing_sounds(&folder(&disc_root, &cache_dir)).unwrap().unwrap();
    let chat = &filled["sounds"]["chat-message"];
    ppo_common::assert_json_eq!((&chat["sound"], &chat["durationMs"]), (&json!(sound_name("chat-message")), &json!(20)));
    ppo_common::assert_json_eq!(filled["sounds"]["invite"], full["sounds"]["invite"]);
    ppo_common::assert_json_eq!(filled["warnings"], full["warnings"]);
    assert_eq!(decode_wav(&read(&cache_dir, &["sounds", "chat-message.wav"])).unwrap().sample_rate, 32000);
    assert!(!sounds_outdated(&filled.0).unwrap());
}

#[test]
fn does_not_count_a_sound_recorded_missing_as_outdated_but_does_count_a_role_added_since() {
    let outdated = |manifest: Value| sounds_outdated(manifest.as_object().unwrap()).unwrap();
    let invite = json!({ "sound": sound_name("invite") });
    let missing = json!(["sound:chat-message", "sound:match-found", "sound:room-joined"]);
    assert!(!outdated(json!({ "sounds": { "invite": invite }, "missing": missing })));
    assert!(outdated(json!({ "sounds": { "invite": invite }, "missing": [] })));
    assert!(outdated(json!({ "missing": [] })));
}
