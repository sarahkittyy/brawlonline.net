//! Project+'s own card and its releases for replays (manager.ts `removeProjectPlus`, `getProjectPlus`,
//! `removeCardWithEmissaryLinks`, `_emissaryCardLinks`, `pplusVersionStates`, `_takeFilesFromAsideCard`,
//! `preparePPlusRelease`, `_resolveReplayTarget`, `decideReplayRelease`, `decideRenderReleases`,
//! `removePPlusRelease`).

use super::moving::file_id;
use super::{error_text, map_get, DolphinManager, ManagerResult, LOG};
use futures::future::BoxFuture;
use ppo_common::file_exists::file_exists;
use ppo_common::node_path;
use ppo_common::pplus_releases::pplus_release_label;
use ppo_dolphin_base::js::JsNumber;
use ppo_dolphin_base::types::{DolphinLaunchType, ReplayPlayChoice, ReplayPlayResult};
use ppo_dolphin_install::disk_space::as_disk_space_error;
use ppo_dolphin_install::error::PPlusVersionErrorCode;
use ppo_dolphin_install::paths::{patched_sd_card_folder, project_plus_store_folder};
use ppo_dolphin_install::pplus_release::{aside_project_plus_cards, mark_project_plus_removed, AsideProjectPlusCard};
use ppo_dolphin_install::pplus_versions::{
    find_project_plus_card, pplus_version_error, KeptNote, KeptReason, PPlusVersionState, PrepareProgress, PreparePhase, PLAYABLE_PPLUS_RELEASES,
};
use ppo_dolphin_install::sd_card_in_place::forget_card_in_place;
use ppo_dolphin_install::InstallError;
use ppo_dolphin_mods::plus_family::{mod_id_from_release, mod_release_key, replay_mod_build, replay_plays_on};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;

/// `pplusVersionStates`' answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PPlusVersionStates {
    pub current: String,
    pub states: Vec<PPlusVersionState>,
    pub current_card_bytes: JsNumber,
    pub aside_cards: Vec<AsideProjectPlusCard>,
}

/// `decideReplayRelease`'s answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayReleaseDecision {
    pub result: ReplayPlayResult,
    pub paths: Vec<String>,
    pub release: Option<String>,
    pub play_anyway: bool,
}

/// `decideRenderReleases`' answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderReleaseDecision {
    pub result: Option<ReplayPlayResult>,
    pub releases: Vec<Option<String>>,
    pub play_anyway: bool,
}

/// `_resolveReplayTarget`'s answer.
#[derive(Debug, Clone)]
struct ReplayTarget {
    release: Option<String>,
    unplayable_mod: Option<String>,
    unplayable_game: Option<String>,
}

/// `fs.promises.rm(file, { force: true })` of a file.
async fn rm_file_force(file: &str) -> ManagerResult<()> {
    Ok(ppo_common::node_fs::rm(file, ppo_common::node_fs::RmOptions { force: true, ..Default::default() }).await.map_err(InstallError::from)?)
}

/// `new Date().toISOString()`.
fn iso_now() -> String {
    ppo_common::js_date::to_iso_string(ppo_common::js::date_now()).unwrap_or_default()
}

/// A preparation's progress (`onProgress?.(...)`).
pub type PrepareProgressFn = Arc<dyn Fn(PrepareProgress) + Send + Sync>;

impl DolphinManager {
    /// Settings > Mod Versions' Remove on Project+'s own release: deletes its SD card (`<User>/Wii/sd.raw`, what the game
    /// wrote to it with it) and the copy Play boots (`pponline-sd`, and EmissaryRecomp's links to it). What the other
    /// games need of its release stays (its launcher files, the Brawl save template), and so do the older releases kept
    /// for replays (their own rows). The launcher's look keeps the card's part of it (projectPlusLook). Start-up then no
    /// longer gets the card; anything that plays Project+ gets it again (_ensureProjectPlusFiles).
    pub async fn remove_project_plus(&self) -> ManagerResult<()> {
        if self.state().netplay_dolphin_instance.is_some() {
            return Err(InstallError::new(self.netplay_open_message()));
        }
        self.assert_not_moving()?;
        {
            let _turn = self.0.sd_card_starts.lock().await;
            // A download of it running finishes first (its files would come back after).
            let running = self.state().project_plus_install.clone();
            if let Some(running) = running {
                let _ = running.await;
            }
            // Replays and spectated games on its card close (an older release's replay card is its own).
            let instances = self.state().playback_dolphin_instances.clone();
            for (id, instance) in instances {
                let release = map_get(&self.state().playback_releases, &id).cloned().flatten();
                let current = self.pplus_versions()?.current_release().to_owned();
                if release.is_none() || release.as_deref() == Some(current.as_str()) {
                    self.stop_playback(&id, &instance).await;
                }
            }
            let installation = self.get_installation(DolphinLaunchType::Netplay);
            let card = installation.sd_card_image();
            let store_dir = project_plus_store_folder(&self.netplay_folder());
            if file_exists(&card).await {
                let look = self.state().project_plus_look.clone();
                if let Some(look) = look {
                    if let Err(err) = (look.keep)(card.clone()).await {
                        // The look then has Brawl's own parts where it had the card's: not a reason to keep 2 GB.
                        LOG.warn(format!("Could not keep the launcher's look from {card}: {}", err.message));
                    }
                }
            }
            mark_project_plus_removed(&store_dir, &self.pplus_release()?.version).await?;
            let copy = patched_sd_card_folder(&self.netplay_folder());
            let cards = [card.clone(), node_path::join(&[&copy, "sd.raw"])];
            let mut ids = Vec::new();
            for c in &cards {
                ids.push(file_id(c).await);
            }
            for link in self.emissary_card_links() {
                let id = file_id(&link).await;
                if id.is_some() && ids.contains(&id) {
                    rm_file_force(&link).await?;
                    LOG.info(format!("Removed EmissaryRecomp's link to Project+'s card: {link}"));
                }
            }
            ppo_common::node_fs::rm(&copy, ppo_common::node_fs::RmOptions { recursive: true, force: true, ..Default::default() }).await.map_err(InstallError::from)?;
            rm_file_force(&card).await?;
            forget_card_in_place(&card).await?;
            LOG.info(format!("Removed Project+ {}: {card} and {copy}", self.pplus_release()?.version));
        }
        let look = self.state().project_plus_look.clone();
        if let Some(look) = look {
            if let Err(err) = (look.refresh)().await {
                LOG.warn(error_text(&err));
            }
        }
        Ok(())
    }

    /// Mod Versions' Download on Project+ after it was removed: its files, as start-up gets them.
    pub async fn get_project_plus(&self) -> ManagerResult<()> {
        self.assert_not_moving()?;
        let _turn = self.0.sd_card_starts.lock().await;
        let result = match self.ensure_project_plus_files(&self.get_installation(DolphinLaunchType::Netplay)).await {
            Ok(()) => Ok(()),
            Err(err) => Err(as_disk_space_error(err, &self.netplay_folder(), "Project+'s game files", None, None).await),
        };
        self.on_complete(DolphinLaunchType::Netplay, self.cached_version(DolphinLaunchType::Netplay));
        result
    }

    /// Runs `remove` (Project Punch's Remove), then takes away EmissaryRecomp's links to `image`, the card it
    /// deleted: a recomp that played it keeps it as `UserData/sd.raw` (a hard link), which would keep its bytes.
    pub async fn remove_card_with_emissary_links(&self, image: &str, remove: BoxFuture<'_, ManagerResult<()>>) -> ManagerResult<()> {
        let id = file_id(image).await;
        remove.await?;
        let links = if id.is_some() { self.emissary_card_links() } else { Vec::new() };
        for link in links {
            if file_id(&link).await == id {
                if let Err(err) = rm_file_force(&link).await {
                    LOG.warn(format!("Could not remove {link}: {}", error_text(&err)));
                }
                LOG.info(format!("Removed EmissaryRecomp's link to {image}: {link}"));
            }
        }
        Ok(())
    }

    /// EmissaryRecomp's SD card links (its play and playback User data): links of the card it last started on.
    pub(crate) fn emissary_card_links(&self) -> Vec<String> {
        match self.emissary() {
            Some(emissary) => [emissary.user_data(), emissary.playback_user_data()].iter().map(|dir| node_path::join(&[dir, "sd.raw"])).collect(),
            None => Vec::new(),
        }
    }

    /// Every Project+ release Brawl Online knows and what of it is on this PC, the player's card's size, and the cards of
    /// other releases put aside next to it. A card put aside on a release the store keeps gives that release its files
    /// (once a run): its replays then need no download.
    pub async fn pplus_version_states(&self) -> ManagerResult<PPlusVersionStates> {
        let versions = self.pplus_versions()?;
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        let aside_cards = aside_project_plus_cards(installation.user_folder()).await;
        let mut states = versions.states().await;
        let mut took = false;
        for aside in &aside_cards {
            let Some(state) = states.iter().find(|s| s.release == aside.release) else {
                continue;
            };
            if state.current || state.files_ready {
                continue;
            }
            if !self.state().aside_cards_read.insert(aside.path.clone()) {
                continue;
            }
            took = self.take_files_from_aside_card(&aside.release, &aside.path).await || took;
        }
        if took {
            states = versions.states().await;
        }
        // P+'s one card (the plugin written into it), which removeProjectPlus deletes.
        let current_card_bytes = tokio::fs::metadata(installation.sd_card_image()).await.map_or(0.0, |m| m.len() as f64);
        Ok(PPlusVersionStates { current: versions.current_release().to_owned(), states, current_card_bytes: JsNumber(current_card_bytes), aside_cards })
    }

    /// Takes `release`'s files from a card of it put aside; whether any were found. Failures are only logged.
    async fn take_files_from_aside_card(&self, release: &str, card: &str) -> bool {
        let result: ManagerResult<bool> = async {
            let versions = self.pplus_versions()?;
            let imported = versions.import_from_card(release, card).await?;
            if imported.found > 0 && imported.missing == 0 {
                versions.note_kept(release, &KeptNote { reason: KeptReason::Import, at: iso_now(), to: None }).await?;
            }
            Ok(imported.found > 0)
        }
        .await;
        match result {
            Ok(found) => found,
            Err(err) => {
                LOG.warn(format!("Project+ {release}'s files could not be read from {card}: {}", err.message));
                false
            }
        }
    }

    /// Gets `release` ready for replays: its files (from `import_from`, a card or a Project+ folder of
    /// that release on this PC, else downloaded), then its card. Progress through `on_progress`.
    /// `reason`: "replay" (the default) or "download".
    pub async fn prepare_pplus_release(
        &self,
        release: &str,
        import_from: Option<&str>,
        on_progress: Option<PrepareProgressFn>,
        reason: Option<KeptReason>,
    ) -> ManagerResult<PPlusVersionState> {
        let versions = self.pplus_versions()?;
        let netplay_installation = self.get_installation(DolphinLaunchType::Netplay);
        // The player's card first: an older release is made from it.
        self.ensure_project_plus_files(&netplay_installation).await?;
        let report = |phase: PreparePhase, current: f64, total: f64| {
            if let Some(on_progress) = &on_progress {
                on_progress(PrepareProgress { phase, current, total });
            }
        };
        report(PreparePhase::Index, 0.0, 1.0);
        versions.index(true).await;
        let import_from = import_from.filter(|i| !i.is_empty());
        if let Some(import_from) = import_from {
            let Some(card) = find_project_plus_card(import_from).await else {
                return Err(pplus_version_error(PPlusVersionErrorCode::Damaged, format!("No Project+ SD card (sd.raw) was found in {import_from}.")));
            };
            let imported = versions.import_from_card(release, &card).await?;
            if imported.missing > 0 {
                return Err(pplus_version_error(
                    PPlusVersionErrorCode::CardUnknown,
                    format!("That card is not Project+ {}: {} of its files are missing or different.", pplus_release_label(release), imported.missing),
                ));
            }
        } else {
            // A card of that release put aside here has its files: only what it lacks is downloaded.
            for aside in aside_project_plus_cards(netplay_installation.user_folder()).await {
                if aside.release == release {
                    self.take_files_from_aside_card(release, &aside.path).await;
                }
            }
            let progress = on_progress.clone().map(|on_progress| {
                Arc::new(move |current: f64, total: f64| on_progress(PrepareProgress { phase: PreparePhase::Download, current, total }))
                    as Arc<dyn Fn(f64, f64) + Send + Sync>
            });
            versions.download(release, progress, None).await?;
        }
        let reason = if import_from.is_some() { KeptReason::Import } else { reason.unwrap_or(KeptReason::Replay) };
        versions.note_kept(release, &KeptNote { reason, at: iso_now(), to: None }).await?;
        // The card now (2 GB copied once), unless a playback Dolphin has it open.
        let running = self.state().playback_releases.iter().any(|(_, r)| r.as_deref() == Some(release));
        if !running {
            let _turn = self.0.sd_card_starts.lock().await;
            let progress = on_progress.clone().map(|on_progress| {
                Arc::new(move |current: f64, total: f64| on_progress(PrepareProgress { phase: PreparePhase::Card, current, total }))
                    as Arc<dyn Fn(f64, f64) + Send + Sync>
            });
            self.release_card(&netplay_installation, release, progress).await?;
        }
        Ok(versions.state(release).await)
    }

    /// Resolves a replay header's target playback key: `None` for the launcher's own Project+ release,
    /// `mod:<id>` when a configured Brawl Mods card matches the recorded mod, a Project+ release
    /// string for older P+ releases, or `unplayable_mod` when the replay is from a mod
    /// whose card isn't configured on this PC (`unplayable_game`: a listed mod's id).
    async fn resolve_replay_target(&self, p: &str, current: &str, mod_cache: &std::sync::Mutex<HashMap<String, bool>>) -> ReplayTarget {
        let file = p.to_owned();
        let header = tokio::task::spawn_blocking(move || ppo_replays::replay_format::read_replay_header(&file).ok()).await.ok().flatten();
        let Some(header) = header else {
            return ReplayTarget { release: None, unplayable_mod: None, unplayable_game: None };
        };
        let play = replay_plays_on(header.meta.game_build.as_deref(), header.meta.pplus_release.as_deref(), current);
        if !play.is_mod {
            return ReplayTarget { release: play.release, unplayable_mod: None, unplayable_game: None };
        }
        let build = replay_mod_build(header.meta.game_build.as_deref());
        if let Some(build) = build {
            // (Looked up, then set after the wait: replays resolved at the same time each miss it.)
            let cached = mod_cache.lock().unwrap().get(&build.id).copied();
            let has_card = match cached {
                Some(has) => has,
                None => {
                    let has = self.find_plus_family_card(&build.id).await.is_some();
                    mod_cache.lock().unwrap().insert(build.id.clone(), has);
                    has
                }
            };
            if has_card {
                return ReplayTarget { release: Some(mod_release_key(&build.id)), unplayable_mod: None, unplayable_game: None };
            }
        }
        ReplayTarget { release: play.release.clone(), unplayable_mod: play.release, unplayable_game: build.map(|b| b.id.clone()) }
    }

    /// `Promise.all(paths.map((p) => this._resolveReplayTarget(p, current, modCache)))`: all at once,
    /// one cache shared.
    async fn resolve_replay_targets(&self, paths: &[String], current: &str) -> Vec<ReplayTarget> {
        let mod_cache = std::sync::Mutex::new(HashMap::new());
        futures::future::join_all(paths.iter().map(|p| self.resolve_replay_target(p, current, &mod_cache))).await
    }

    /// Which Project+ release or supported mod replays play on (docs/design/pplus-versions.md,
    /// docs/design/pplus-mods.md): their own when it is ready (`playing`, with the paths of the first
    /// replay's release/mod: a request mixing builds plays those only), else what it needs first.
    /// `current` plays older Project+ replays on the launcher's release anyway (`playAnyway`).
    pub async fn decide_replay_release(&self, paths: &[String], choice: ReplayPlayChoice) -> ManagerResult<ReplayReleaseDecision> {
        let versions = self.pplus_versions()?;
        let current = versions.current_release().to_owned();
        let targets = self.resolve_replay_targets(paths, &current).await;
        let releases: Vec<Option<String>> = targets.iter().map(|t| t.release.clone()).collect();
        let first = releases.first().cloned().flatten();
        let group: Vec<String> = paths.iter().zip(&releases).filter(|(_, r)| **r == first).map(|(p, _)| p.clone()).collect();
        let skipped_at = releases.iter().position(|r| *r != first);
        let skipped = paths.len() - group.len();
        let skipped_release = skipped_at.map(|at| releases[at].clone().unwrap_or_else(|| current.clone()));
        let playing = |release: Option<String>, play_anyway: bool| ReplayReleaseDecision {
            result: ReplayPlayResult::Playing { release: release.clone(), skipped: JsNumber(skipped as f64), skipped_release: Some(skipped_release.clone()) },
            paths: group.clone(),
            release,
            play_anyway,
        };
        let Some(first) = first else {
            return Ok(playing(None, false));
        };
        if let Some(unplayable) = targets.first().and_then(|t| t.unplayable_mod.clone()) {
            // A mod replay whose card isn't configured here (never played on Project+'s card).
            return Ok(ReplayReleaseDecision {
                result: ReplayPlayResult::Unplayable { release: unplayable, current, is_mod: Some(true), game: targets[0].unplayable_game.clone() },
                paths: group,
                release: None,
                play_anyway: false,
            });
        }
        if mod_id_from_release(Some(&first)).is_some() {
            return Ok(playing(Some(first), false));
        }
        if choice == ReplayPlayChoice::Current {
            return Ok(playing(None, true));
        }
        if !PLAYABLE_PPLUS_RELEASES.contains(&first.as_str()) {
            return Ok(ReplayReleaseDecision {
                result: ReplayPlayResult::Unplayable { release: first, current, is_mod: None, game: None },
                paths: group,
                release: None,
                play_anyway: false,
            });
        }
        versions.index(false).await;
        let state = versions.state(&first).await;
        if state.files_ready {
            return Ok(playing(Some(first), false));
        }
        Ok(ReplayReleaseDecision {
            result: ReplayPlayResult::NeedsFiles { release: first, current, download_bytes: JsNumber(state.download_bytes) },
            paths: group,
            release: None,
            play_anyway: false,
        })
    }

    /// What rendering `paths` needs (render_queue.ts): each replay's Project+ release or supported mod
    /// (`None`: the launcher's own P+ release, `mod:<id>`: a configured mod's card) once all of them are
    /// here (`result` `None`); else, as for playing, the first release whose files are not here yet
    /// (`needs-files`) or that this launcher cannot play (`unplayable`). `current`: older P+ replays
    /// on the launcher's release, played anyway (mod replays still use their own card).
    pub async fn decide_render_releases(&self, paths: &[String], choice: ReplayPlayChoice) -> ManagerResult<RenderReleaseDecision> {
        let versions = self.pplus_versions()?;
        let current = versions.current_release().to_owned();
        let targets = self.resolve_replay_targets(paths, &current).await;
        let releases: Vec<Option<String>> = targets.iter().map(|t| t.release.clone()).collect();
        if let Some(missing) = targets.iter().find(|t| t.unplayable_mod.is_some()) {
            return Ok(RenderReleaseDecision {
                result: Some(ReplayPlayResult::Unplayable {
                    release: missing.unplayable_mod.clone().unwrap_or_default(),
                    current,
                    is_mod: Some(true),
                    game: missing.unplayable_game.clone(),
                }),
                releases,
                play_anyway: false,
            });
        }
        let is_mod = |r: &Option<String>| mod_id_from_release(r.as_deref()).is_some();
        if choice == ReplayPlayChoice::Current {
            let mapped = releases.iter().map(|r| if is_mod(r) { r.clone() } else { None }).collect();
            let play_anyway = releases.iter().any(|r| r.is_some() && !is_mod(r));
            return Ok(RenderReleaseDecision { result: None, releases: mapped, play_anyway });
        }
        let mut others: Vec<String> = Vec::new();
        for r in releases.iter().filter(|r| r.is_some() && !is_mod(r)).flatten() {
            if !others.contains(r) {
                others.push(r.clone());
            }
        }
        for release in &others {
            if !PLAYABLE_PPLUS_RELEASES.contains(&release.as_str()) {
                return Ok(RenderReleaseDecision {
                    result: Some(ReplayPlayResult::Unplayable { release: release.clone(), current, is_mod: None, game: None }),
                    releases,
                    play_anyway: false,
                });
            }
        }
        if !others.is_empty() {
            versions.index(false).await;
        }
        for release in &others {
            let state = versions.state(release).await;
            if !state.files_ready {
                return Ok(RenderReleaseDecision {
                    result: Some(ReplayPlayResult::NeedsFiles { release: release.clone(), current, download_bytes: JsNumber(state.download_bytes) }),
                    releases,
                    play_anyway: false,
                });
            }
        }
        Ok(RenderReleaseDecision { result: None, releases, play_anyway: false })
    }

    /// Deletes an older release's files and card (closing a playback Dolphin that has it open).
    pub async fn remove_pplus_release(&self, release: &str) -> ManagerResult<()> {
        let releases = self.state().playback_releases.clone();
        for (id, r) in releases {
            let instance = map_get(&self.state().playback_dolphin_instances, &id).cloned();
            if let (Some(instance), true) = (instance, r.as_deref() == Some(release)) {
                self.stop_playback(&id, &instance).await;
            }
        }
        self.pplus_versions()?.remove(release).await?;
        // Its cards put aside go with it: one release, one row in Settings > Mod Versions.
        for aside in aside_project_plus_cards(self.get_installation(DolphinLaunchType::Netplay).user_folder()).await {
            if aside.release == release {
                rm_file_force(&aside.path).await?;
                self.state().aside_cards_read.remove(&aside.path);
                LOG.info(format!("Removed {} with Project+ {release}", aside.path));
            }
        }
        Ok(())
    }
}
