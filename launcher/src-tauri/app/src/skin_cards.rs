//! The player's skins, stages and music on the Brawl builds' cards: ppo-skins' card lists (card_list.rs) as the
//! Dolphin manager asks for them.

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_dolphin::manager::{BuildCards, CardListUse, DolphinManager};
use ppo_music::setup::{Build, Music};
use ppo_profiles::setup::Profiles;
use ppo_skins::card_list::{BuildCard, ListUse, PlayerFiles};
use ppo_skins::library_setup::BuildsSource;
use ppo_stages::library::For;
use ppo_stages::setup::Stages;
use std::path::PathBuf;
use std::sync::Arc;

/// The other Brawl builds the launcher installed: the games table's, on the card in the games folder.
pub fn brawl_builds(dolphin: &DolphinManager) -> BuildsSource {
    let dolphin = dolphin.clone();
    Arc::new(move || {
        let games = PathBuf::from(dolphin.games_folder());
        let mut out: Vec<BuildCard> = Vec::new();
        for build in ppo_dolphin_mods::plus_family::plus_family_builds().iter().filter(|b| !b.retired()) {
            let Some(id) = build.catalog_id.clone() else { continue };
            let card = games.join(&id).join("sd.raw");
            // (A game's releases of the table are one install: the first listed that has its folder.)
            if out.iter().any(|b| b.id == id) || !ppo_common::fs_stat::is_file(&card) {
                continue;
            }
            out.push(BuildCard { id, name: build.name.clone(), card, folder: build.folder.clone() });
        }
        out
    })
}

const LOG: ppo_core::Scope = ppo_core::Scope::new("skins/cards");

/// The Dolphins' folders and Project+'s card, where they are now: Settings can move the game files while the launcher
/// runs (bug report #1205: skins.json still went to the old folder, and every online game with a skin ended at once).
struct Folders {
    online: PathBuf,
    playback_online: PathBuf,
    render_online: PathBuf,
    pplus_card: PathBuf,
    netplay_user: String,
}

impl Folders {
    fn of(dolphin: &DolphinManager) -> Folders {
        Folders {
            online: PathBuf::from(dolphin.netplay_online_dir()),
            playback_online: PathBuf::from(dolphin.playback_online_dir()),
            render_online: PathBuf::from(dolphin.render_user_folder()).join("Online"),
            pplus_card: PathBuf::from(dolphin.plain_sd_card_image()),
            netplay_user: dolphin.netplay_user_folder(),
        }
    }
}

/// ppo-skins' card lists for the Dolphin manager. One at a time: they write the same files.
pub struct SkinCards {
    user_data: PathBuf,
    /// Asked for each list, never kept.
    folders: Arc<dyn Fn() -> Folders + Send + Sync>,
    builds: BuildsSource,
    music: Arc<Music>,
    stages: Arc<Stages>,
    turn: Arc<std::sync::Mutex<()>>,
}

impl SkinCards {
    pub fn new(user_data: PathBuf, dolphin: &DolphinManager, builds: BuildsSource, music: Arc<Music>, stages: Arc<Stages>) -> SkinCards {
        let dolphin = dolphin.clone();
        SkinCards { user_data, folders: Arc::new(move || Folders::of(&dolphin)), builds, music, stages, turn: Arc::default() }
    }
}

fn pplus(card: PathBuf) -> BuildCard {
    BuildCard { id: ppo_skins::library::PPLUS.into(), name: "Project+".into(), card, folder: "Project+".into() }
}

/// Every build with its card; `card`: one that plays another card than its own.
fn builds_with(pplus: BuildCard, others: Vec<BuildCard>, card: Option<(String, String)>) -> Vec<BuildCard> {
    let mut builds = vec![pplus];
    builds.extend(others);
    if let Some((id, card)) = card {
        if let Some(b) = builds.iter_mut().find(|b| b.id == id) {
            b.card = card.into();
        }
    }
    builds
}

impl BuildCards for SkinCards {
    fn list(&self, for_: CardListUse, card: Option<(String, String)>) -> BoxFuture<'static, Result<String, String>> {
        let for_ = match for_ {
            CardListUse::Play { running } => ListUse::Play { running },
            CardListUse::Offline => ListUse::Offline,
            CardListUse::Training => ListUse::Training,
            CardListUse::Replays { running } => ListUse::Replays { running },
            CardListUse::Renders => ListUse::Renders,
            CardListUse::Snapshot => ListUse::Snapshot,
            CardListUse::Textures => ListUse::Textures,
        };
        let folders = (self.folders)();
        let online_dir = match for_ {
            ListUse::Replays { .. } => folders.playback_online,
            ListUse::Renders => folders.render_online,
            _ => folders.online,
        };
        let (user_data, turn, others) = (self.user_data.clone(), self.turn.clone(), self.builds.clone());
        let (music, stages) = (self.music.clone(), self.stages.clone());
        let pplus = pplus(folders.pplus_card);
        async move {
            tokio::task::spawn_blocking(move || {
                let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
                // (One card plays a replay, and Training Mode has its own.)
                let replay = matches!(for_, ListUse::Replays { .. } | ListUse::Renders);
                let only = card.as_ref().map(|c| c.0.clone()).filter(|_| replay || for_ == ListUse::Training);
                let mut builds = builds_with(pplus, others(), card);
                builds.retain(|b| only.as_ref().is_none_or(|id| b.id == *id));
                let more = |b: &BuildCard| {
                    let build = Build { id: b.id.clone(), name: b.name.clone(), card: b.card.clone(), folder: b.folder.clone() };
                    // (Music that can't be read leaves the game's own. Replays have the player's too: they play the
                    // song the game had, which may be one of those.)
                    let (files, mut hosted) = music.card_files(&build, replay).unwrap_or_else(|e| {
                        LOG.error(format!("{}: the music was left out: {e}", b.name));
                        Default::default()
                    });
                    let mut stage_select = Vec::new();
                    if for_ != ListUse::Textures {
                        // (Online only those that play as the stock stage does.)
                        let of = if matches!(for_, ListUse::Offline | ListUse::Training) { For::Offline } else { For::Online };
                        hosted.extend(stages.card_files(b, of).unwrap_or_else(|e| {
                            LOG.error(format!("{}: the stages were left out: {e}", b.name));
                            Vec::new()
                        }));
                        stage_select = stages.stage_select(b, of).unwrap_or_else(|e| {
                            LOG.error(format!("{}: the stage select's pictures were left out: {e}", b.name));
                            Vec::new()
                        });
                    }
                    PlayerFiles { files, hosted, stage_select }
                };
                ppo_skins::library_setup::card_list(&user_data, &online_dir, &builds, for_, &more).map(|f| f.to_string_lossy().into_owned())
            })
            .await
            .map_err(|e| e.to_string())?
        }
        .boxed()
    }

    fn recomp_list(&self, file: &str) -> String {
        ppo_skins::card_list::recomp_list(std::path::Path::new(file)).to_string_lossy().into_owned()
    }

    fn texture_folders(&self, card: Option<(String, String)>) -> BoxFuture<'static, Result<Option<String>, String>> {
        let Folders { netplay_user: user, pplus_card, .. } = (self.folders)();
        let (user_data, turn, others) = (self.user_data.clone(), self.turn.clone(), self.builds.clone());
        let pplus = pplus(pplus_card);
        async move {
            tokio::task::spawn_blocking(move || {
                let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
                let text = ppo_skins::texture_packs::texture_folders(&user, &builds_with(pplus, others(), card));
                if text.is_empty() {
                    return Ok(None);
                }
                let dir = ppo_skins::card_list::cards_dir(&user_data);
                let file = dir.join("textures.txt");
                ppo_common::fs_stat::create_dir_all(&dir).and_then(|()| std::fs::write(&file, text)).map_err(|e| format!("{}: {e}", file.display()))?;
                Ok(Some(file.to_string_lossy().into_owned()))
            })
            .await
            .map_err(|e| e.to_string())?
        }
        .boxed()
    }

    fn keep_written(&self) -> BoxFuture<'static, ()> {
        let (user_data, turn) = (self.user_data.clone(), self.turn.clone());
        async move {
            let _ = tokio::task::spawn_blocking(move || {
                let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
                ppo_skins::card_list::keep_written(&user_data);
            })
            .await;
        }
        .boxed()
    }

    fn stamp(&self) -> BoxFuture<'static, String> {
        let file = self.user_data.join("skins").join("library.json").to_string_lossy().into_owned();
        let (music, stages) = (self.music.stamp(), self.stages.stamp());
        async move {
            let skins = match ppo_common::fs_stat::is_file(&file) {
                true => ppo_dolphin_base::snapshot_makers::file_stamp(&file).await,
                false => String::new(),
            };
            let skins = if music.is_empty() { skins } else { format!("{skins} music {music}") };
            if stages.is_empty() { skins } else { format!("{skins} stages {stages}") }
        }
        .boxed()
    }
}

/// The Wii page's cards for a real Wii (docs/wii.md): Project+'s, with the player's skins, stages and music.
/// `profiles`: those of the Skins page, one of which the card is made of.
pub fn wii_card(dolphin: &DolphinManager, user_data: PathBuf, music: Arc<Music>, stages: Arc<Stages>, profiles: Arc<Profiles>, website: String) -> ppo_wii_card::setup::WiiCardSetup {
    // (Where the card is when it is asked for: Settings can move the game files.)
    let (cards, user) = (dolphin.clone(), dolphin.clone());
    let card = Arc::new(move || PathBuf::from(cards.plain_sd_card_image()));
    let card_now = card.clone();
    ppo_wii_card::setup::WiiCardSetup {
        player: Arc::new(move |to, profile| {
            let build = Build { id: ppo_skins::library::PPLUS.into(), name: "Project+".into(), card: card_now(), folder: "Project+".into() };
            let (user_data, music, stages, profiles) = (user_data.clone(), music.clone(), stages.clone(), profiles.clone());
            let build = Build { id: build.id.clone(), name: build.name.clone(), card: build.card.clone(), folder: build.folder.clone() };
            async move {
                // (None: what is on now is what the card gets.)
                let other = match profile {
                    Some(id) => profiles.choices_of_other(&id).await?,
                    None => None,
                };
                let made = tokio::task::spawn_blocking(move || {
                    if !ppo_common::fs_stat::is_file(&build.card) {
                        return Ok(Default::default());
                    }
                    let skins = ppo_skins::library_setup::console_files(&user_data, &build.card, to, other.as_ref().map(|c| c.skins.as_slice()))?;
                    let (mut files, mut hosted) = match &other {
                        Some(c) => music.card_files_of(&build, &c.music)?,
                        None => music.card_files(&build, false)?,
                    };
                    let build = BuildCard { id: build.id, name: build.name, card: build.card, folder: build.folder };
                    let for_ = if to.online { For::Online } else { For::Offline };
                    hosted.extend(match &other {
                        Some(c) => stages.card_files_of(&build, for_, &c.stages)?,
                        None => stages.card_files(&build, for_)?,
                    });
                    files.extend(skins.files);
                    hosted.extend(skins.hosted);
                    // (The stage select keeps Project+'s pictures: a PC paints its own as it makes its card.)
                    let files = PlayerFiles { files, hosted, stage_select: Vec::new() };
                    Ok(ppo_wii_card::setup::Player { files, skins: skins.on, left_out: skins.left_out })
                });
                made.await.map_err(|e| e.to_string())?
            }
            .boxed()
        }),
        card,
        user: Arc::new(move || {
            let installation = user.get_installation(ppo_dolphin_base::types::DolphinLaunchType::Netplay);
            async move {
                let file = installation.find_play_key().await.ok()?;
                serde_json::from_slice(&tokio::fs::read(file).await.ok()?).ok()
            }
            .boxed()
        }),
        website,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Bug report #1205: the game files moved while the launcher runs.
    #[tokio::test]
    async fn the_game_hears_of_its_skins_where_its_files_are_now() {
        let dir = std::env::temp_dir().join(format!("brawl-online-skin-cards-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let user_data = dir.join("data");
        let music = Music::new(ppo_music::setup::MusicSetup { user_data: user_data.clone(), assets: dir.join("assets"), builds: Arc::new(Vec::new), disc: Arc::new(|_| None) });
        let stages = Stages::new(ppo_stages::setup::StagesSetup {
            user_data: user_data.clone(),
            assets: dir.join("assets"),
            builds: Arc::new(Vec::new),
            website: String::new(),
        });
        let root = Arc::new(Mutex::new(dir.join("before")));
        let now = root.clone();
        let folders = move || {
            let user = now.lock().unwrap().join("User");
            Folders {
                online: user.join("Online"),
                playback_online: user.join("playback"),
                render_online: user.join("render"),
                pplus_card: user.join("sd.raw"),
                netplay_user: user.to_string_lossy().into_owned(),
            }
        };
        let cards = SkinCards { user_data, folders: Arc::new(folders), builds: Arc::new(Vec::new), music, stages, turn: Arc::default() };
        for name in ["before", "after"] {
            let folder = dir.join(name);
            *root.lock().unwrap() = folder.clone();
            std::fs::create_dir_all(folder.join("User")).unwrap();
            std::fs::write(folder.join("User/sd.raw"), [0; 512]).unwrap();
            let list = cards.list(CardListUse::Play { running: false }, None).await.unwrap();
            assert!(folder.join("User/Online/skins.json").is_file(), "{name}");
            let list: serde_json::Value = serde_json::from_slice(&std::fs::read(list).unwrap()).unwrap();
            assert_eq!(list["cards"][0]["card"], folder.join("User").join("sd.raw").to_string_lossy().into_owned());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
