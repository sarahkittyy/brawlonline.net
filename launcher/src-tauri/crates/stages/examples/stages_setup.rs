//! What Project+ starts with when the player has stages of their own, for a harness test (harness/tests/test_stages.py):
//! the files imported into a library in `<user_data>` and turned on, each with the picture drawn of it picked for the
//! stage select, then the launcher's own card list.
//!
//!     cargo run -p ppo-stages --example stages_setup -- <user_data> <online_dir> <play|offline> <card> <file>...
//!
//! The card is Project+'s, or `<id>=<folder on it>=<card>` for another build's ("vbrawl=vBrawl=D:/sd.raw").
//!
//! Prints JSON: the list's file, the stages with their checks, the files that go on the card, and the stage select's
//! textures with pictures of the stages.

use ppo_skins::card_list::{BuildCard, ListUse, PlayerFiles};
use ppo_stages::art::ArtFrom;
use ppo_stages::library::For;
use ppo_stages::setup::{PageStages, Stages, StagesSetup};
use std::path::PathBuf;
use std::sync::Arc;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [user_data, online_dir, use_, card, files @ ..] = &args[..] else {
        return Err("usage: stages_setup <user_data> <online_dir> <play|offline> <card> <file>...".into());
    };
    let user_data = PathBuf::from(user_data);
    let build = match card.splitn(3, '=').collect::<Vec<_>>()[..] {
        [id, folder, card] => BuildCard { id: id.into(), name: folder.into(), card: card.into(), folder: folder.into() },
        _ => BuildCard { id: "pplus".into(), name: "Project+".into(), card: card.into(), folder: "Project+".into() },
    };
    let of = build.clone();
    let stages = Stages::new(StagesSetup { user_data: user_data.clone(), assets: user_data.join("assets"), builds: Arc::new(move || vec![of.clone()]), website: String::new() });
    let mut added = Vec::new();
    for f in files {
        added.extend(ppo_skins::bring_in::Stages::import(&PageStages(stages.clone()), &build.id, f.as_ref())?);
    }
    let mut lib = stages.read();
    for s in lib.all().to_vec() {
        lib.choose_art(&s.sha256, ArtFrom::Auto)?;
    }
    let (use_, for_) = if use_ == "play" { (ListUse::Play { running: false }, For::Online) } else { (ListUse::Offline, For::Offline) };
    let hosted = stages.card_files(&build, for_)?;
    let paths: Vec<String> = hosted.iter().map(|f| f.path.clone()).collect();
    let stage_select = stages.stage_select(&build, for_)?;
    let builds = [build];
    let more = |_: &BuildCard| PlayerFiles { files: Vec::new(), hosted: hosted.clone(), stage_select: stage_select.clone() };
    let list = ppo_skins::library_setup::card_list(&user_data, &PathBuf::from(online_dir), &builds, use_, &more)?;
    let pictures: Vec<&String> = stage_select.iter().map(|t| &t.0).collect();
    println!("{}", serde_json::json!({ "list": list, "stages": added, "files": paths, "pictures": pictures }));
    Ok(())
}
