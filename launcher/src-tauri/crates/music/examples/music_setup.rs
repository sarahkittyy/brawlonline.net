//! What a build starts with when the player changed its music, for a harness test (harness/tests/test_music.py): songs
//! imported into a library in `<user_data>`, the changes made, then the launcher's own card list.
//!
//!     cargo run -p ppo-music --example music_setup -- <user_data> <online_dir> <use> <id> <folder> <card> <step>...
//!
//! `<use>`: play, offline, replays or textures. A step: `import:<file>`, or a change as the page sends it (JSON) where "$1" is
//! the first imported song's id. Prints JSON: the list's file, the songs' ids, and `[seconds, loop]` of each.

use ppo_music::setup::{Build, Music, MusicSetup};
use ppo_skins::card_list::{BuildCard, ListUse, PlayerFiles};
use std::path::PathBuf;
use std::sync::Arc;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [user_data, online_dir, use_, id, folder, card, steps @ ..] = &args[..] else {
        return Err("usage: music_setup <user_data> <online_dir> <use> <id> <folder> <card> <step>...".into());
    };
    let user_data = PathBuf::from(user_data);
    let build = Build { id: id.clone(), name: id.clone(), card: card.into(), folder: folder.clone() };
    let listed = build.clone();
    let music = Music::new(MusicSetup {
        user_data: user_data.clone(),
        assets: user_data.join("assets"),
        builds: Arc::new(move || vec![listed.clone()]),
        disc: Arc::new(|_| None),
    });
    let mut songs: Vec<serde_json::Value> = Vec::new();
    for step in steps {
        if let Some(file) = step.strip_prefix("import:") {
            let got = music.import(&[file.to_owned()])?;
            songs.extend(got["added"].as_array().cloned().unwrap_or_default());
            if let Some(why) = got["refused"].as_array().and_then(|r| r.first()) {
                return Err(format!("{file}: {why}"));
            }
            continue;
        }
        let step = songs.iter().enumerate().fold(step.clone(), |s, (i, song)| s.replace(&format!("${}", i + 1), song["id"].as_str().unwrap_or_default()));
        music.change(id, Some(serde_json::from_str(&step).map_err(|e| format!("{step}: {e}"))?))?;
    }
    let use_ = match use_.as_str() {
        "play" => ListUse::Play { running: false },
        "offline" => ListUse::Offline,
        "replays" => ListUse::Replays { running: false },
        _ => ListUse::Textures,
    };
    let builds = [BuildCard { id: id.clone(), name: id.clone(), card: build.card.clone(), folder: folder.clone() }];
    let more = |_: &BuildCard| {
        let (files, hosted) = music.card_files(&build, use_ == (ListUse::Replays { running: false })).unwrap_or_default();
        PlayerFiles { files, hosted, ..Default::default() }
    };
    let list = ppo_skins::library_setup::card_list(&user_data, &PathBuf::from(online_dir), &builds, use_, &more)?;
    let about: Vec<_> = songs.iter().map(|s| serde_json::json!([s["id"], s["seconds"], s["loop"]])).collect();
    println!("{}", serde_json::json!({ "list": list, "songs": about }));
    Ok(())
}
