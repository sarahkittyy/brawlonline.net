//! The cases of manual_clips, and the golden file of the
//! names and lengths (tests/golden/clips.json).

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use common::{chunk, header, trailer, Diffs, TempDir};
use ppo_replays::highlights::manual_clips::{
    spectated_name, spectated_name_in, whole_length, ManualClips, ManualClipsDeps, SavedClip, Watching, WholeLength, SPECTATED_FOLDER,
};
use ppo_replays::highlights::types::ManualClip;
use ppo_replays::replay_format::{parse_replay_header, ReplayMeta};
use ppo_common::{js_date, node_path};
use serde_json::{json, Value};

fn info() -> Value {
    json!({
        "v": 1,
        "startTime": "2026-10-12T18:03:12.345Z",
        "mode": "ranked",
        "matchId": "m",
        "gameIndex": 2,
        "isTeams": false,
        "stageId": 2,
        "players": [
            { "port": 1, "uid": "u1", "displayName": "Alice", "connectCode": "ALIC#1", "characterId": 7, "costume": 0, "teamId": null },
            { "port": 2, "uid": "u2", "displayName": "Bob", "connectCode": "BOB#2", "characterId": 0x13, "costume": 1, "teamId": null },
        ],
        "rules": { "stocks": 4, "timeMinutes": 8 },
        "recorder": { "port": 2, "role": "host" },
        "build": { "dolphin": "test", "sim": 1, "game": "RSBE01" },
        "session": { "startFrame": 120 },
    })
}

/// A replay's parts: the header and chunks so far, and (`end`) its ENDG and trailer.
fn replay_parts() -> (Vec<u8>, Vec<u8>) {
    let mut start = header(0xab);
    start.extend(chunk("INFO", info().to_string().as_bytes(), false));
    start.extend(chunk("SETP", b"{}", false));
    start.extend(chunk("FRMS", &[1u8; 300], false));
    let mut end = chunk("ENDG", json!({ "endMethod": "game", "firstFrame": 0, "lastFrame": 5000 }).to_string().as_bytes(), false);
    end.extend(trailer(start.len() as u32, 5000));
    (start, end)
}

fn concat(a: &[u8], b: &[u8]) -> Vec<u8> {
    [a, b].concat()
}

/// A replay's metadata from its INFO.
fn meta_of(info: &Value) -> ReplayMeta {
    let mut file = header(0xab);
    file.extend(chunk("INFO", info.to_string().as_bytes(), false));
    parse_replay_header(&file, &[], file.len() as u64).unwrap().meta
}

mod whole_length_cases {
    use super::*;

    #[test]
    fn takes_a_finished_replay_whole() {
        let (start, end) = replay_parts();
        let file = concat(&start, &end);
        assert_eq!(whole_length(&file), WholeLength { length: file.len(), complete: true });
    }

    #[test]
    fn cuts_a_replay_still_being_written_after_its_last_whole_chunk() {
        let (start, _) = replay_parts();
        let more = chunk("FRMS", &[2u8; 200], false);
        let cut = WholeLength { length: start.len(), complete: false };
        assert_eq!(whole_length(&start), cut);
        assert_eq!(whole_length(&concat(&start, &more[..50])), cut);
        assert_eq!(whole_length(&concat(&start, &more[..10])), cut);
        assert_eq!(whole_length(&start[..20]), WholeLength { length: 0, complete: false });
    }
}

mod spectated_name_cases {
    use super::*;

    #[test]
    fn names_the_game_as_dolphin_names_replays() {
        let tz = js_date::local_zone();
        let at = js_date::local_date(2026.0, 9.0, 24.0, 15.0, 30.0, &tz);
        let mut named = info();
        named["startTime"] = json!(js_date::to_iso_string(at).unwrap());
        assert_eq!(spectated_name(&meta_of(&named), ppo_common::js::date_now()), "2026-10-24 1530 Spectated Ranked G2 - Alice vs Bob");
        let mut other = info();
        other["startTime"] = Value::Null;
        other["mode"] = json!("?");
        other["gameIndex"] = json!(0);
        other["players"] = json!([{ "displayName": "a/b:\"c\"", "connectCode": "", "port": 1 }]);
        assert_eq!(spectated_name(&meta_of(&other), at), "2026-10-24 1530 Spectated Online G1 - abc");
    }
}

struct Folders {
    _root: TempDir,
    replays: String,
    spectate: String,
    room_watch: String,
    stored: Arc<Mutex<Vec<ManualClip>>>,
    /// "Save Spectated Games".
    save: Arc<AtomicBool>,
}

fn folders() -> Folders {
    let root = TempDir::new("manual-clips-");
    let replays = node_path::join(&[&root.root(), "Replays"]);
    let spectate = node_path::join(&[&root.root(), "User", "Spectate"]);
    let room_watch = node_path::join(&[&root.root(), "Netplay", "Online", "RoomWatch"]);
    std::fs::create_dir_all(&replays).unwrap();
    std::fs::create_dir_all(node_path::join(&[&spectate, "s1"])).unwrap();
    std::fs::create_dir_all(&room_watch).unwrap();
    Folders { _root: root, replays, spectate, room_watch, stored: Arc::new(Mutex::new(Vec::new())), save: Arc::new(AtomicBool::new(true)) }
}

fn new_clips(f: &Folders, with_room_watch: bool) -> ManualClips {
    let (stored, saved) = (f.stored.clone(), f.stored.clone());
    let (spectate, room_watch, replays) = (f.spectate.clone(), f.room_watch.clone(), f.replays.clone());
    let save = f.save.clone();
    ManualClips::new(ManualClipsDeps {
        clips: Box::new(move || stored.lock().unwrap().clone()),
        save: Box::new(move |next| {
            *saved.lock().unwrap() = next;
            Box::pin(async { Ok(()) })
        }),
        spectate_dir: Box::new(move || spectate.clone()),
        room_watch_dir: with_room_watch.then(|| Box::new(move || room_watch.clone()) as Box<dyn Fn() -> String + Send + Sync>),
        replay_dir: Box::new(move || replays.clone()),
        save_spectated: Box::new(move || save.load(Ordering::SeqCst)),
    })
}

fn clip(path: &str, start_frame: f64, end_frame: f64) -> SavedClip {
    SavedClip { path: path.into(), start_frame, end_frame }
}

fn names_in(folder: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// `/^\d{4}-\d{2}-\d{2} \d{4} Spectated Ranked G2 - Alice vs Bob\.brep$/`
fn is_kept_name(name: &str) -> bool {
    let b = name.as_bytes();
    let digits = |from: usize, to: usize| b[from..to].iter().all(u8::is_ascii_digit);
    name.len() > 15
        && digits(0, 4)
        && b[4] == b'-'
        && digits(5, 7)
        && b[7] == b'-'
        && digits(8, 10)
        && b[10] == b' '
        && digits(11, 15)
        && &name[15..] == " Spectated Ranked G2 - Alice vs Bob.brep"
}

mod manual_clips_cases {
    use super::*;

    #[tokio::test]
    async fn keeps_each_clip_of_a_replay_once_with_its_games_players() {
        let f = folders();
        let clips = new_clips(&f, true);
        let (start, end) = replay_parts();
        let file = node_path::join(&[&f.replays, "2026-10-12 1403 Ranked G2 - Alice (Fox) vs Bob (Marth).brep"]);
        std::fs::write(&file, concat(&start, &end)).unwrap();
        let saved = clip(&file, 600.0, 1800.0);
        clips.on_status(&[saved.clone()]);
        clips.on_status(&[saved.clone(), clip(&file, 900.0, 900.0)]);
        clips.idle().await;
        let stored = f.stored.lock().unwrap().clone();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].path, file);
        assert_eq!((stored[0].start_frame, stored[0].end_frame), (600.0, 1800.0));
        assert_eq!(stored[0].date, "2026-10-12T18:03:12.345Z");
        assert!(!stored[0].is_teams);
        assert_eq!(stored[0].recorder_port, Some(2));
        assert_eq!(stored[0].spectated, None);
        assert_eq!(stored[0].players.iter().map(|p| p.display_name.as_str()).collect::<Vec<_>>(), ["Alice", "Bob"]);
        // The clip as the settings file has it: the keys in their order, nothing for `spectated` and `source`.
        let keys: Vec<String> = serde_json::to_value(&stored[0]).unwrap().as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["path", "startFrame", "endFrame", "savedAt", "date", "players", "isTeams", "recorderPort", "stageId", "gameBuild"]);

        // Another launcher run's Dolphin saving it again: still one.
        let again = new_clips(&f, false);
        again.on_status(&[saved]);
        again.idle().await;
        assert_eq!(f.stored.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn keeps_a_copy_of_a_spectated_game_whole_chunks_only_and_copies_it_again_once_it_ends() {
        let f = folders();
        let clips = new_clips(&f, true);
        let (start, end) = replay_parts();
        let source = node_path::join(&[&f.spectate, "s1", "1.brep"]);
        let half = &chunk("FRMS", &[3u8; 100], false)[..30];
        std::fs::write(&source, concat(&start, half)).unwrap();
        clips.on_status(&[clip(&source, 100.0, 400.0)]);
        clips.idle().await;
        let folder = node_path::join(&[&f.replays, SPECTATED_FOLDER]);
        let kept = names_in(&folder);
        assert_eq!(kept.len(), 1);
        assert!(is_kept_name(&kept[0]), "{}", kept[0]);
        let dest = node_path::join(&[&folder, &kept[0]]);
        assert_eq!(std::fs::read(&dest).unwrap(), start);
        let stored = f.stored.lock().unwrap().clone();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].path, dest);
        assert_eq!((stored[0].start_frame, stored[0].end_frame), (100.0, 400.0));
        assert_eq!(stored[0].spectated, Some(true));
        assert_eq!(stored[0].recorder_port, None);
        let value = serde_json::to_value(&stored[0]).unwrap();
        ppo_common::assert_json_eq!(value["recorderPort"], Value::Null);
        assert_eq!(value.as_object().unwrap().keys().skip(10).collect::<Vec<_>>(), ["spectated", "source"]);

        // The game ended: the next clip of it finds the copy whole.
        std::fs::write(&source, concat(&start, &end)).unwrap();
        clips.on_status(&[clip(&source, 500.0, 700.0)]);
        clips.idle().await;
        assert_eq!(std::fs::read(&dest).unwrap(), concat(&start, &end));
        assert_eq!(names_in(&folder).len(), 1);
        assert_eq!(f.stored.lock().unwrap().iter().map(|c| c.path.clone()).collect::<Vec<_>>(), [dest.clone(), dest]);
    }

    // (The launcher adds what came instead of writing the whole file again, board card 2026-12-15.)
    #[tokio::test]
    async fn adds_only_the_whole_chunks_that_came_to_a_spectated_games_copy_and_copies_another_game_in_its_place_whole() {
        let f = folders();
        let clips = new_clips(&f, true);
        let (start, end) = replay_parts();
        let source = node_path::join(&[&f.spectate, "s1", "1.brep"]);
        std::fs::write(&source, &start).unwrap();
        clips.on_status(&[clip(&source, 100.0, 400.0)]);
        clips.idle().await;
        let folder = node_path::join(&[&f.replays, SPECTATED_FOLDER]);
        let dest = node_path::join(&[&folder, &names_in(&folder)[0]]);
        assert_eq!(std::fs::read(&dest).unwrap(), start);
        // (A mark in the copy that only a write of the whole file would take away.)
        let mut marked = start.clone();
        marked[40] ^= 0xff;
        std::fs::write(&dest, &marked).unwrap();

        let more = chunk("FRMS", &[2u8; 200], false);
        let grown = concat(&concat(&start, &more), &more[..50]);
        std::fs::write(&source, &grown).unwrap();
        clips.on_status(&[clip(&source, 500.0, 600.0)]);
        clips.idle().await;
        assert_eq!(std::fs::read(&dest).unwrap(), concat(&marked, &more));
        std::fs::write(&dest, concat(&start, &more)).unwrap();

        let ended = concat(&concat(&start, &more), &end);
        std::fs::write(&source, &ended).unwrap();
        clips.on_status(&[clip(&source, 700.0, 800.0)]);
        clips.idle().await;
        assert_eq!(std::fs::read(&dest).unwrap(), ended);

        // Another game written in its place (another id in its header) is copied whole, not added to the first.
        let f2 = folders();
        let clips = new_clips(&f2, true);
        let source = node_path::join(&[&f2.spectate, "s1", "1.brep"]);
        std::fs::write(&source, &start).unwrap();
        clips.on_status(&[clip(&source, 100.0, 400.0)]);
        clips.idle().await;
        let folder = node_path::join(&[&f2.replays, SPECTATED_FOLDER]);
        let dest = node_path::join(&[&folder, &names_in(&folder)[0]]);
        let mut other = header(0xcd);
        other.extend(chunk("INFO", info().to_string().as_bytes(), false));
        other.extend(chunk("FRMS", &[4u8; 600], false));
        std::fs::write(&source, &other).unwrap();
        clips.on_status(&[clip(&source, 500.0, 600.0)]);
        clips.idle().await;
        assert_eq!(std::fs::read(&dest).unwrap(), other);
    }

    #[tokio::test]
    async fn keeps_a_room_game_watched_while_sitting_out_as_a_spectated_game_once_also_for_a_later_launcher_run() {
        let f = folders();
        let clips = new_clips(&f, true);
        let (start, end) = replay_parts();
        let source = node_path::join(&[&f.room_watch, "abababababababababababababababab.brep"]);
        std::fs::write(&source, &start).unwrap();
        clips.on_status(&[clip(&source, 100.0, 400.0)]);
        clips.idle().await;
        let folder = node_path::join(&[&f.replays, SPECTATED_FOLDER]);
        let kept = names_in(&folder);
        assert_eq!(kept.len(), 1);
        let dest = node_path::join(&[&folder, &kept[0]]);
        assert_eq!(std::fs::read(&dest).unwrap(), start);
        let stored = f.stored.lock().unwrap().clone();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].path, dest);
        assert_eq!(stored[0].source.as_deref(), Some(source.as_str()));
        assert_eq!((stored[0].start_frame, stored[0].end_frame), (100.0, 400.0));
        assert_eq!(stored[0].spectated, Some(true));
        assert_eq!(stored[0].recorder_port, None);

        // A launcher started while the game still runs reads its clips file again, then a clip more of the same game:
        // the clip is kept once, and the new one goes with the same copy, which takes what came since.
        std::fs::write(&source, concat(&start, &end)).unwrap();
        let again = new_clips(&f, true);
        again.on_status(&[clip(&source, 100.0, 400.0), clip(&source, 900.0, 1300.0)]);
        again.idle().await;
        assert_eq!(names_in(&folder), kept);
        assert_eq!(std::fs::read(&dest).unwrap(), concat(&start, &end));
        assert_eq!(
            f.stored.lock().unwrap().iter().map(|c| (c.path.clone(), c.start_frame)).collect::<Vec<_>>(),
            [(dest.clone(), 100.0), (dest, 900.0)]
        );
    }
}

mod watched_games_cases {
    use super::*;

    fn at(command_id: &str, index: f64, path: &str, at_end: bool) -> Watching {
        Watching { instance: "playback".into(), command_id: command_id.into(), index, path: path.into(), at_end }
    }

    /// The set's game `n` as the stream wrote it.
    fn game(n: i64, whole: bool) -> Vec<u8> {
        let mut named = info();
        named["gameIndex"] = json!(n);
        let mut file = header(0xab);
        file.extend(chunk("INFO", named.to_string().as_bytes(), false));
        file.extend(chunk("FRMS", &[1u8; 300], false));
        if whole {
            let start = file.len() as u32;
            file.extend(chunk("ENDG", json!({ "endMethod": "game", "firstFrame": 0, "lastFrame": 5000 }).to_string().as_bytes(), false));
            file.extend(trailer(start, 5000));
        }
        file
    }

    fn write(f: &Folders, name: &str, data: &[u8]) -> String {
        let path = node_path::join(&[&f.spectate, "s1", name]);
        std::fs::write(&path, data).unwrap();
        path
    }

    /// The kept games, by their number in the set.
    fn kept(f: &Folders) -> Vec<String> {
        let folder = node_path::join(&[&f.replays, SPECTATED_FOLDER]);
        if std::fs::metadata(&folder).is_err() {
            return Vec::new();
        }
        names_in(&folder).iter().map(|name| name[name.find(" G").unwrap() + 1..].to_string()).collect()
    }

    #[tokio::test]
    async fn keeps_a_set_s_games_watched_to_their_end_and_not_one_left_before_it() {
        let f = folders();
        let clips = new_clips(&f, true);
        let first = write(&f, "1.brep", &game(1, true));
        let second = write(&f, "2.brep", &game(2, true));
        let third = write(&f, "3.brep", &game(3, true));
        // The whole game is there before it is watched (an ended stream's): not kept yet.
        clips.on_watching(at("a", 0.0, &first, false));
        clips.idle().await;
        assert!(kept(&f).is_empty());
        // On to the set's next game: the first was watched to its end.
        clips.on_watching(at("a", 1.0, &second, false));
        clips.idle().await;
        assert_eq!(kept(&f), ["G1 - Alice vs Bob.brep"]);
        // Held at the second's end, which every status says while it counts down.
        clips.on_watching(at("a", 1.0, &second, true));
        clips.on_watching(at("a", 1.0, &second, true));
        clips.idle().await;
        assert_eq!(kept(&f), ["G1 - Alice vs Bob.brep", "G2 - Alice vs Bob.brep"]);
        let folder = node_path::join(&[&f.replays, SPECTATED_FOLDER]);
        assert_eq!(std::fs::read(node_path::join(&[&folder, &names_in(&folder)[1]])).unwrap(), game(2, true));
        // Left for another stream before its end.
        clips.on_watching(at("a", 2.0, &third, false));
        clips.on_watching(at("b", 3.0, &first, false));
        clips.idle().await;
        assert_eq!(kept(&f).len(), 2);
        assert!(f.stored.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn keeps_no_game_that_was_cut_none_of_another_folder_and_none_with_the_setting_off() {
        let f = folders();
        let clips = new_clips(&f, true);
        let cut = write(&f, "1.brep", &game(1, false));
        clips.on_watching(at("a", 0.0, &cut, true));
        let own = node_path::join(&[&f.replays, "own.brep"]);
        std::fs::write(&own, game(1, true)).unwrap();
        clips.on_watching(at("b", 0.0, &own, true));
        f.save.store(false, Ordering::SeqCst);
        let whole = write(&f, "2.brep", &game(2, true));
        clips.on_watching(at("c", 0.0, &whole, true));
        clips.idle().await;
        assert!(kept(&f).is_empty());
        // A clip of a game keeps it whatever the setting.
        clips.on_status(&[clip(&whole, 100.0, 400.0)]);
        clips.idle().await;
        assert_eq!(kept(&f), ["G2 - Alice vs Bob.brep"]);
    }

    #[tokio::test]
    async fn keeps_a_game_once_with_its_clip_in_a_later_launcher_run_and_in_multiview() {
        let f = folders();
        let clips = new_clips(&f, true);
        let source = write(&f, "1.brep", &game(1, true));
        clips.on_status(&[clip(&source, 100.0, 400.0)]);
        clips.on_watching(at("a", 0.0, &source, true));
        clips.idle().await;
        assert_eq!(kept(&f), ["G1 - Alice vs Bob.brep"]);
        let again = new_clips(&f, true);
        let cell = write(&f, "cell.brep", &game(1, true));
        again.on_watching(at("a", 0.0, &source, true));
        again.on_watching(Watching { instance: "multiview-1".into(), ..at("b", 0.0, &cell, true) });
        again.idle().await;
        assert_eq!(kept(&f), ["G1 - Alice vs Bob.brep"]);
        // Another game of that name (another match in the same minute) has a file of its own.
        let mut other = info();
        other["gameIndex"] = json!(1);
        other["matchId"] = json!("n");
        let mut file = header(0xcd);
        file.extend(chunk("INFO", other.to_string().as_bytes(), false));
        let start = file.len() as u32;
        file.extend(trailer(start, 5000));
        let other = write(&f, "other.brep", &file);
        again.on_watching(at("c", 0.0, &other, true));
        again.idle().await;
        assert_eq!(kept(&f), ["G1 - Alice vs Bob (2).brep", "G1 - Alice vs Bob.brep"]);
    }

    /// A player's own recording of a game (150 frames), what a spectator's stream has of it, and what the playback game
    /// writes beside it.
    fn recorded() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let frames: Vec<common::Frame> =
            (0..150).map(|i| common::Frame { fighters: [common::idle(i as f32), common::idle(0.0)], buttons: [common::L_R_Z, 0] }).collect();
        let mut named = info();
        named["recorder"]["port"] = json!(1);
        let own = common::encode_info(&frames, &named.to_string(), false, false);
        let (mut streamed, mut fighters) = (own[..32].to_vec(), own[..32].to_vec());
        let mut at = 32;
        while at < own.len() {
            let next = at + 20 + u32::from_le_bytes(own[at + 8..at + 12].try_into().unwrap()) as usize;
            let memory = matches!(&own[at..at + 4], b"FTSP" | b"FTRM");
            if memory { &mut fighters } else { &mut streamed }.extend_from_slice(&own[at..next]);
            at = next;
        }
        let ended = |mut file: Vec<u8>| {
            let start = file.len() as u32;
            file.extend(chunk("ENDG", json!({ "endMethod": "game", "firstFrame": 0, "lastFrame": 149 }).to_string().as_bytes(), false));
            file.extend(trailer(start, 149));
            file
        };
        (ended(own), ended(streamed), fighters)
    }

    fn only_kept(f: &Folders) -> (String, Vec<u8>) {
        let folder = node_path::join(&[&f.replays, SPECTATED_FOLDER]);
        let names = names_in(&folder);
        assert_eq!(names.len(), 1, "{names:?}");
        let path = node_path::join(&[&folder, &names[0]]);
        let data = std::fs::read(&path).unwrap();
        (path, data)
    }

    #[tokio::test]
    async fn a_game_watched_to_its_end_gets_its_fighter_memory_and_is_nobodys_own() {
        use ppo_replays::highlights::analyze_replay::{analyze_replay, AnalyzeOptions, ClipPlayers};
        let (own, streamed, fighters) = recorded();
        let f = folders();
        let clips = new_clips(&f, true);
        // A Multiview cell's game, whose last frames are still being written as it ends.
        let source = write(&f, "1.brep", &streamed);
        let unfinished = write(&f, "1.brep.fighters.part", &fighters);
        clips.on_watching(Watching { instance: "multiview-2".into(), ..at("a", 0.0, &source, true) });
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        std::fs::rename(&unfinished, format!("{source}.fighters")).unwrap();
        clips.idle().await;
        // What its player's own recording has, byte for byte.
        let (path, data) = only_kept(&f);
        assert!(data == own, "{} bytes, the player's own has {}", data.len(), own.len());
        // (Their hotkey clip is not ours: the same file among our own replays has it.)
        let options = AnalyzeOptions { highlights: true, clips: true, clip_players: ClipPlayers::Local, clip_buttons: None };
        let found = analyze_replay(&path, &options).unwrap();
        assert_eq!((found.players.len(), found.clips.len(), found.recorder_port), (2, 0, Some(None)));
        let mine = node_path::join(&[&f.replays, "2026-10-12 1403 Ranked G2 - Alice (Fox) vs Bob (Marth).brep"]);
        std::fs::write(&mine, &own).unwrap();
        let found = analyze_replay(&mine, &options).unwrap();
        assert_eq!((found.clips.len(), found.recorder_port), (1, Some(Some(1))));
    }

    #[tokio::test]
    async fn a_clipped_game_gets_its_fighter_memory_at_its_end_with_the_setting_off() {
        let (own, streamed, fighters) = recorded();
        let f = folders();
        f.save.store(false, Ordering::SeqCst);
        let clips = new_clips(&f, true);
        let source = write(&f, "1.brep", &streamed);
        clips.on_status(&[clip(&source, 10.0, 60.0)]);
        clips.idle().await;
        assert!(only_kept(&f).1 == streamed);
        write(&f, "1.brep.fighters", &fighters);
        clips.on_watching(at("a", 0.0, &source, true));
        clips.on_watching(at("a", 0.0, &source, true));
        clips.idle().await;
        assert!(only_kept(&f).1 == own);
    }

    #[tokio::test]
    async fn fighter_memory_of_another_game_or_of_other_frames_is_left_out() {
        let (_, streamed, fighters) = recorded();
        let mut other_game = fighters.clone();
        other_game[20] ^= 1;
        let mut damaged = fighters.clone();
        *damaged.last_mut().unwrap() ^= 1;
        // (Its last chunk missing: the playback game never got there.)
        let mut ends = vec![32];
        while *ends.last().unwrap() < fighters.len() {
            let at = *ends.last().unwrap();
            ends.push(at + 20 + u32::from_le_bytes(fighters[at + 8..at + 12].try_into().unwrap()) as usize);
        }
        let short = fighters[..ends[ends.len() - 2]].to_vec();
        for (what, memory) in [("none", None), ("another game's", Some(other_game)), ("damaged", Some(damaged)), ("short", Some(short))] {
            let f = folders();
            let clips = new_clips(&f, true);
            let source = write(&f, "1.brep", &streamed);
            if let Some(memory) = memory {
                write(&f, "1.brep.fighters", &memory);
            }
            clips.on_watching(at("a", 0.0, &source, true));
            clips.idle().await;
            assert!(only_kept(&f).1 == streamed, "{what}");
        }
    }
}

/// tests/golden/clips.json: `names` (a kept game's name for seeded metadata, in four time
/// zones) and `lengths` (how much of seeded files is whole).
#[test]
fn golden_clips() {
    let golden = common::golden("clips");
    let mut diffs = Diffs::default();
    for case in golden["names"].as_array().unwrap() {
        let tz: chrono_tz::Tz = case["zone"].as_str().unwrap().parse().unwrap();
        let meta = meta_of(&case["info"]);
        let ours = spectated_name_in(&meta, case["now"].as_f64().unwrap(), &tz);
        diffs.check(&format!("name {}", case["name"]), &json!(ours), &case["output"]);
    }
    for case in golden["lengths"].as_array().unwrap() {
        let whole = whole_length(&common::base64(case["bytes"].as_str().unwrap()));
        diffs.check(&format!("length {}", case["name"]), &json!({ "length": whole.length, "complete": whole.complete }), &case["output"]);
    }
    diffs.finish("clips.json");
}
