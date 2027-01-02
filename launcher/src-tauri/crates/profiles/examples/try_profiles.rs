//! The Skins page's endpoints from the command line, for a launcher's data that is a copy: profiles, and what they turn on.
//!
//!     cargo run -p ppo-profiles --example try_profiles -- <user_data> <netplay User> <save to> [<endpoint> <JSON>]...
//!
//! The netplay User's card is `Wii/sd.raw`. `<save to>`: where an export goes, without its ending. Each endpoint's answer
//! is a line, cut off when it is long; `profiles_progress` isn't shown.

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_dolphin_base::netplay_args::CardOverlay;
use ppo_dolphin_base::render_queue::RenderDolphin;
use ppo_music::setup::{Build, Music, MusicSetup, PageSongs};
use ppo_skins::card_list::BuildCard;
use ppo_skins::setup::{SkinsDolphin, SkinsSetup};
use ppo_stages::setup::{PageStages, Stages, StagesSetup};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

struct NoDolphin(String);

impl SkinsDolphin for NoDolphin {
    fn netplay_user_folder(&self) -> String {
        self.0.clone()
    }
    fn launch_skin_preview_dolphin(&self, _: Option<CardOverlay>) -> Arc<dyn RenderDolphin> {
        unreachable!()
    }
    fn launch_skin_thumbs_dolphin(&self, _: CardOverlay, _: u32) -> Arc<dyn RenderDolphin> {
        unreachable!()
    }
    /// (So no thumbnail is made.)
    fn render_busy(&self) -> bool {
        true
    }
    fn custom_textures_on(&self) -> BoxFuture<'static, bool> {
        Box::pin(async { true })
    }
    fn set_custom_textures(&self, _: bool) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [user_data, user, save, calls @ ..] = args.as_slice() else { return Err("see the top of try_profiles.rs".into()) };
    let run = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    let _in = run.enter();
    let mut registry = ppo_ipc::Registry::new();
    let events = || ppo_ipc::Events::new(ppo_ipc::RecordedEvents::new());
    let (data, card) = (PathBuf::from(user_data), PathBuf::from(user).join("Wii").join("sd.raw"));
    let (c1, c2) = (card.clone(), card);
    let music = Music::new(MusicSetup {
        user_data: data.clone(),
        assets: data.join("assets"),
        builds: Arc::new(move || vec![Build { id: "pplus".into(), name: "Project+".into(), card: c1.clone(), folder: "Project+".into() }]),
        disc: Arc::new(|_| None),
    });
    ppo_music::setup::setup(&mut registry, events(), &music);
    let stages = Stages::new(StagesSetup {
        user_data: data.clone(),
        assets: data.join("assets"),
        builds: Arc::new(move || vec![BuildCard { id: "pplus".into(), name: "Project+".into(), card: c2.clone(), folder: "Project+".into() }]),
        website: String::new(),
    });
    let dolphin = Arc::new(NoDolphin(user.clone()));
    let skins = SkinsSetup {
        dolphin: dolphin.clone(),
        user_data: user_data.clone(),
        builds: Arc::new(Vec::new),
        website: String::new(),
        api: "https://brawlonline.net".into(),
        games: String::new(),
        songs: Some(Arc::new(PageSongs(music.clone()))),
        stages: Some(Arc::new(PageStages(stages.clone()))),
    };
    let (preview, shelf) = ppo_skins::setup::setup(&mut registry, events(), skins);
    ppo_stages::setup::setup(&mut registry, events(), &stages, preview);
    let save = save.clone();
    let setup = ppo_profiles::setup::ProfilesSetup {
        user_data: data,
        dolphin,
        shelf,
        stages,
        music,
        save_as: Arc::new(move |_, ending| {
            let to = PathBuf::from(format!("{save}.{ending}"));
            async move { Some(to) }.boxed()
        }),
        show: Arc::new(|_| ()),
    };
    ppo_profiles::setup::setup(&mut registry, events(), setup);
    for call in calls.chunks(2) {
        let [name, payload] = call else { return Err("an endpoint needs its JSON".into()) };
        // (`cancel_after` 5000: stops the import after it by then.)
        if name == "cancel_after" {
            let (ms, stop) = (payload.parse().map_err(|_| "cancel_after needs milliseconds")?, registry.invoke("profiles_cancel", serde_json::json!({})));
            run.spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                if let Some(stop) = stop {
                    let _ = stop.await;
                }
            });
            continue;
        }
        let payload = serde_json::from_str(payload).map_err(|e| format!("{payload}: {e}"))?;
        let at = Instant::now();
        let answer = run.block_on(registry.invoke(name, payload).ok_or_else(|| format!("no {name}"))?);
        let text: String = answer.map_or_else(|e| format!("error: {e}"), |v| v.to_string());
        println!("{name} ({:.1} s): {}", at.elapsed().as_secs_f32(), text.chars().take(6000).collect::<String>());
    }
    Ok(())
}
