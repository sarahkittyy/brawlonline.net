//! The SD cards a launch boots and the Brawl saves of the NANDs it boots with.

use super::{deferred, error_text, CardJob, DolphinManager, ManagerResult, Promise, LOG};
use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_common::file_exists::file_exists;
use ppo_common::node_path;
use ppo_dolphin_base::setup_progress::OnProgress;
use ppo_dolphin_base::types::{DolphinLaunchType, DolphinSetupPhase};
use ppo_dolphin_games::games::GAMES_FOLDER;
use ppo_dolphin_install::brawl_save::{brawl_save_dir, ensure_brawl_save, is_usable_brawl_save, list_brawl_save_files, BrawlSaveResult, EnsureBrawlSave};
use ppo_dolphin_install::collection::keep_collection;
use ppo_dolphin_install::game_replays::{make_room_for_replays, MovedReplays};
use ppo_dolphin_install::local_installation::LocalDolphinInstallation;
use ppo_dolphin_install::paths::{default_plugin_location, default_user_template, PLUGIN_SD_PATH};
use ppo_dolphin_install::pplus_release::{netplay_save_store, NETPLAY_SAVE_DIR};
use ppo_dolphin_install::pplus_versions::CardOptions;
use ppo_dolphin_install::sd_card::{assert_not_protected, install_plugin_on_sd_card, load_plugin, PluginBinary, SdFile, SdInstallOptions};
use ppo_dolphin_install::sd_card_in_place::{card_online_files, prepare_card_in_place, read_in_place_state, CardOnlineFiles, InPlaceOptions, InPlacePrune, InPlaceResult};
use ppo_dolphin_install::InstallError;
use ppo_dolphin_mods::alt_etc::alt_etc_fix;
use ppo_dolphin_mods::costume_files::costume_file_fix;
use ppo_dolphin_mods::fighter_relocs::{fighter_reloc_fix, is_fighter_file};
use ppo_dolphin_mods::netplay_menu::{netplay_menu_fix, netplay_menu_fix_with, CardFile};
use ppo_dolphin_mods::netplay_stages::netplay_stage_switch_fix;
use ppo_dolphin_mods::one_card::MOD_CARD_COPY_PREFIX;
use ppo_dolphin_mods::plus_family::{identify_plus_family_card, plus_family_build, plus_family_plugin_path, PlusFamilyCard, PlusFamilyGame};
use ppo_dolphin_mods::room_stage::room_stage_fix;
use ppo_dolphin_mods::stage_substages::substage_fix;
use ppo_dolphin_mods::subspace_saves::{subspace_before_main, subspace_stores};
use ppo_dolphin_mods::syringe_boot::syringe_fix;
use ppo_dolphin_mods::target_stages::{is_target_stage_file, target_stage_fix};
use ppo_dolphin_mods::types::ModBuild;
use ppo_skins::alt_memory::alt_memory_fix;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// A progress callback of a card job (`(current, total) => void`).
pub(crate) type Report = Arc<dyn Fn(f64, f64) + Send + Sync>;

static WATCHER_IDS: AtomicU64 = AtomicU64::new(0);

/// The text SdCardInUseError gives the player (the launcher updated, or the card changed, while the other Dolphin ran).
const CARD_NEEDS_UPDATE: &str = "The game's SD card needs an update. Close the other Dolphin window, then try again.";

fn info_log() -> impl Fn(String) + Send + Sync {
    |message: String| LOG.info(message)
}

fn sd_files(files: Vec<CardFile>) -> Vec<SdFile> {
    files.into_iter().map(|f| SdFile { sd_path: f.sd_path, data: f.data }).collect()
}

/// The game's online files, made from the card's own files (card_online_files' `make`): Play writes them all with the
/// plugin, Other Games keeps the fighter ones and Break the Targets' lists.
/// Add-ons built for data.cmnu on a card whose netplay menu has its lines elsewhere (Cobalt X): pointed at dnet.cmnu.
/// And a card whose waiting room stage has no files (Raturdays): the room plays on another stage.
/// And a mod's netplay random stage switch (Cobalt ships P+'s): the mod's own casual list on.
/// And a random stage variant whose file the card lacks (Cobalt X's Shadow Moses): a stand-in.
/// And a fighter whose moveset relocates a hitbox's number (REX's Master Chief): the entry off its table.
/// And an alt costume whose Etc file the card lacks (Cobalt X's Zero AltZ): the fighter's first Etc as a stand-in.
/// And a costume of the character select whose file the card lacks (Cobalt X's white Lucario): another one of the character.
/// And an alt costume too large for the fighter's memory (Cobalt X's Lyn and Zeraora AltZ): with a texture at half size.
/// And Break the Targets on a card without a stage list per fighter (vBrawl): its one list for each.
/// And a mod whose codes load no plugins (Brawl Minus): Syringe's codes and its core.
fn online_files_maker(image: &str, card: &PlusFamilyCard) -> impl FnOnce() -> BoxFuture<'static, ManagerResult<Vec<SdFile>>> + Clone + Send + 'static {
    let (image, folder, id) = (image.to_owned(), card.build.folder.clone(), card.build.id.clone());
    let netplay_boot = !card.build.offline_boot();
    move || {
        async move {
            let log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(|message: &str| LOG.info(message));
            let mut files = Vec::new();
            // What only the netplay boot loads (dnet.cmnu, SwitchFF.rss). A build on its normal codes must not have
            // them: the Code Menu add-ons' index would point at the other menu's lines.
            if netplay_boot {
                files.extend(sd_files(netplay_menu_fix(&image, &folder, Some(log.clone())).await));
                files.extend(sd_files(netplay_stage_switch_fix(&image, &folder, &id, Some(log.clone())).await));
            }
            files.extend(sd_files(room_stage_fix(&image, &folder, Some(log.clone())).await));
            files.extend(sd_files(substage_fix(&image, &folder, Some(log.clone())).await));
            files.extend(sd_files(fighter_reloc_fix(&image, &folder, Some(log.clone())).await));
            files.extend(sd_files(alt_etc_fix(&image, &folder, Some(log.clone())).await));
            files.extend(sd_files(costume_file_fix(&image, &folder, Some(log.clone())).await));
            let (alt_image, alt_folder, alt_log) = (image.clone(), folder.clone(), log.clone());
            let alts = tokio::task::spawn_blocking(move || alt_memory_fix(&alt_image, &alt_folder, &*alt_log)).await.unwrap_or_default();
            files.extend(alts.into_iter().map(|(sd_path, data)| SdFile { sd_path, data }));
            files.extend(sd_files(target_stage_fix(&image, &folder, Some(log.clone())).await));
            files.extend(sd_files(syringe_fix(&image, &folder, Some(log)).await));
            Ok(files)
        }
        .boxed()
    }
}

impl DolphinManager {
    /// Seeds the NAND Play boots with P+'s Brawl save template when it has no Brawl save, so P+
    /// never asks "Create save file for Project+?" (ppo-dolphin-install's brawl_save). An existing save is never
    /// touched (but with `with_unlocks`, ensureBrawlSave's). A failure is logged and Play goes on: the
    /// game then asks, as P+ does.
    pub(crate) async fn ensure_brawl_save(&self, installation: &LocalDolphinInstallation, store_dir: &str, broken_only: bool, with_unlocks: bool) {
        let result: ManagerResult<()> = async {
            let nand_root = installation.nand_root().await;
            let template_roots = vec![
                netplay_save_store(store_dir),
                node_path::join(&[installation.user_folder(), NETPLAY_SAVE_DIR]),
                node_path::join(&[self.get_installation(DolphinLaunchType::Netplay).user_folder(), NETPLAY_SAVE_DIR]),
                node_path::join(&[&installation.sys_folder(), NETPLAY_SAVE_DIR]),
            ];
            let log = info_log();
            // The netplay Dolphin's save is the player's own; the others' only replays and spectated games play on.
            let empty_collection = installation.user_folder() == self.get_installation(DolphinLaunchType::Netplay).user_folder();
            let result = ensure_brawl_save(EnsureBrawlSave { broken_only, with_unlocks, empty_collection, log: Some(&log), ..EnsureBrawlSave::new(&nand_root, &template_roots) }).await?;
            let (removed, backup) = match &result {
                BrawlSaveResult::Present { .. } => (Vec::new(), None),
                BrawlSaveResult::Seeded { removed, backup, .. } | BrawlSaveResult::NoTemplate { removed, backup, .. } => (removed.clone(), backup.clone()),
            };
            let dir = result.dir();
            if let Some(backup) = backup {
                let then = if result.action() == "seeded" { "seeded P+'s template" } else { "no template to seed" };
                LOG.warn(format!("Brawl save: moved one away from {dir} to {backup}; {then}"));
            }
            if !removed.is_empty() {
                LOG.warn(format!("Brawl save: replaced one without its banner in {dir} ({})", removed.join(", ")));
            }
            if result.action() == "no-template" {
                LOG.warn(format!("Brawl save: no template for {dir}"));
            } else if result.action() != "seeded" {
                LOG.info(format!("Brawl save: {} ({dir})", result.action()));
            }
            Ok(())
        }
        .await;
        if let Err(err) = result {
            LOG.error(format!("Could not seed the Brawl save: {}", err.message));
        }
    }

    /// Before `game` (ppo-dolphin-mods' `subspace_game`) starts on the netplay NAND: its Subspace files are the mod's one
    /// save of it, with what the rooms the player hosted got; and its trophies and stickers are the player's own, not what a
    /// mod's codes wrote. And P+'s own replays leave room in it. A failure is logged and changes nothing.
    pub(crate) async fn subspace_to_main(&self, installation: &LocalDolphinInstallation, game: &str) {
        let builds = self.state().mod_builds.clone().map(|f| f()).unwrap_or_default();
        let stores = subspace_stores(&builds, game, installation.user_folder());
        let nand_root = installation.nand_root().await;
        match keep_collection(installation.user_folder(), &nand_root).await {
            Ok(true) => LOG.warn("Brawl save: the player's own trophies and stickers are back (vBrawl's or Combo Mode's codes had written 99 of each)"),
            Ok(false) => {}
            Err(err) => LOG.warn(format!("Brawl save: its trophies and stickers stay as they are: {}", err.message)),
        }
        // P+ saves every offline match in it, and with hundreds the game stands still at each match's end (bug reports #1216, #48).
        match make_room_for_replays(installation.user_folder(), &nand_root).await {
            Ok(Some(MovedReplays { moved, left, to, free_bytes })) => {
                LOG.warn(format!("Brawl save: moved Project+'s {moved} oldest replays out of it to {to}; {left} left, {} KB free", free_bytes / 1024))
            }
            Ok(None) => {}
            Err(err) => LOG.warn(format!("Brawl save: could not move Project+'s old replays out of it: {}", err.message)),
        }
        if let Err(err) = subspace_before_main(installation.user_folder(), &nand_root, game, stores, |message| LOG.warn(message)).await {
            LOG.warn(format!("Subspace: {game}'s save stays as it is: {}", err.message));
        }
    }

    /// Right before a Dolphin starts: its NAND has a Brawl save, else it is seeded again (a playback
    /// Dolphin on the user's prod, 2026-10-12, met P+'s "Create save file" prompt although the seed ran
    /// earlier in the same launch). Logged as warnings, which a release's log keeps.
    pub(crate) async fn check_brawl_save(&self, installation: &LocalDolphinInstallation, store_dir: &str) {
        async fn has_save(installation: &LocalDolphinInstallation) -> (String, bool) {
            let dir = brawl_save_dir(&installation.nand_root().await);
            let files = list_brawl_save_files(&dir).await;
            let ok = files.as_deref().is_some_and(is_usable_brawl_save);
            (dir, ok)
        }
        let (dir, ok) = has_save(installation).await;
        if ok {
            return;
        }
        LOG.warn(format!("No Brawl save in {dir} before starting Dolphin ({}); seeding it", installation.user_folder()));
        self.ensure_brawl_save(installation, store_dir, false, false).await;
        let (dir, ok) = has_save(installation).await;
        LOG.warn(format!("Brawl save in {dir}: {}", if ok { "seeded" } else { "still missing (P+ will ask to create one)" }));
    }

    /// The online plugin (`loadPlugin(defaultPluginLocation(...))`), or the test's stand-in.
    pub(crate) async fn load_online_plugin(&self) -> ManagerResult<PluginBinary> {
        if let Some(hook) = self.hooks().load_plugin {
            return hook().await;
        }
        let resources = self.0.app.paths.resources.to_string_lossy().into_owned();
        let location = self.with_path_env(|env| default_plugin_location(env, &resources));
        load_plugin(&location).await
    }

    /// The playback card of another Project+ release, with the plugin on it (made or checked).
    pub(crate) async fn release_card(&self, installation: &LocalDolphinInstallation, release: &str, on_progress: Option<OnProgress>) -> ManagerResult<String> {
        let template = self.with_path_env(default_user_template);
        let plugin = self.load_online_plugin().await?;
        let protected: Vec<String> = template.into_iter().collect();
        let progress = on_progress.map(|report| {
            Box::new(move |current: u64, total: u64| {
                report(current as f64, total as f64);
                Ok(())
            }) as Box<ppo_dolphin_install::ByteProgress<'static>>
        });
        let result = self
            .pplus_versions()?
            .card(release, &installation.sd_card_image(), &plugin, CardOptions { protected_paths: Some(&protected), in_use: false, on_progress: progress })
            .await?;
        LOG.info(format!("Project+ {release} card for replays: {} ({})", result.image, result.action.as_str()));
        Ok(result.image)
    }

    /// Finds a configured Brawl Mods entry whose SD card matches the supported mod `build_id`
    /// (ppo-dolphin-mods' plus_family). Used when playing or rendering replays recorded on a mod (Cobalt, P+Ex, REX).
    pub(crate) async fn find_plus_family_card(&self, build_id: &str) -> Option<(ModBuild, PlusFamilyCard)> {
        let target = plus_family_build(build_id);
        let builds_of = self.state().mod_builds.clone();
        let builds = builds_of.map(|f| f()).unwrap_or_default();
        let target = target?;
        if builds.is_empty() {
            return None;
        }
        let pplus_boot = self.get_installation(DolphinLaunchType::Netplay).netplay_launcher_dol();
        for m in &builds {
            let Some(sd_path) = m.sd_path.as_deref().filter(|s| !s.is_empty()) else {
                continue;
            };
            if m.missing == Some(true) || !file_exists(sd_path).await {
                continue;
            }
            let game = PlusFamilyGame { sd_path: m.sd_path.clone(), launcher_path: m.launcher_path.clone() };
            if let Some(card) = identify_plus_family_card(&game, &pplus_boot).await {
                if card.build.id == build_id {
                    return Some((m.clone(), card));
                }
            }
        }
        // An older release of a catalog game, kept beside it for its replays: played as that game, on its own files.
        let releases_of = self.state().game_releases.clone();
        let kept_releases = match releases_of {
            Some(f) => f().await.unwrap_or_default(),
            None => Vec::new(),
        };
        for kept in kept_releases {
            let Some(game) = builds.iter().find(|b| b.catalog_id.as_deref() == Some(kept.id.as_str())) else {
                continue;
            };
            if target.catalog_id.as_deref().is_some_and(|c| !c.is_empty() && c != kept.id) {
                continue;
            }
            let m = ModBuild {
                id: format!("{}@{}", game.id, kept.release),
                catalog_release: Some(kept.release.clone()),
                launcher_path: kept.launcher_path.clone(),
                sd_path: Some(kept.sd_path.clone()),
                hash: None,
                parts: Some(None),
                hash_key: None,
                ..game.clone()
            };
            let probe = PlusFamilyGame { sd_path: m.sd_path.clone(), launcher_path: m.launcher_path.clone() };
            if let Some(card) = identify_plus_family_card(&probe, &pplus_boot).await {
                if card.build.id == build_id {
                    return Some((m, card));
                }
            }
        }
        None
    }

    /// Runs `job` as the one job on `card` (`plusFamilySdCardJobs`), after the one running ends; `on_progress` sees the
    /// running one's progress while it waits, then its own (`job`'s `report`).
    pub(crate) async fn card_job<T, F, Fut>(&self, card: &str, job: F, on_progress: Option<Report>) -> ManagerResult<T>
    where
        T: Clone + Send + Sync + 'static,
        F: FnOnce(Report) -> Fut,
        Fut: Future<Output = ManagerResult<T>> + Send + 'static,
    {
        let mut job = Some(job);
        enum Turn<T> {
            Wait(CardJob, Option<u64>),
            Mine(super::DeferredPromise<ManagerResult<T>>, Arc<Mutex<Vec<(u64, Report)>>>),
        }
        loop {
            let turn = {
                let mut state = self.state();
                match state.plus_family_sd_card_jobs.get(card).cloned() {
                    Some(running) => {
                        let watcher = on_progress.clone().map(|watch| {
                            let id = WATCHER_IDS.fetch_add(1, Ordering::SeqCst);
                            running.watchers.lock().unwrap().push((id, watch));
                            id
                        });
                        Turn::Wait(running, watcher)
                    }
                    None => {
                        // (No wait since the map was read: the entry is set under the same taking of the lock.)
                        let watchers: Arc<Mutex<Vec<(u64, Report)>>> = Arc::new(Mutex::new(Vec::new()));
                        if let Some(watch) = on_progress.clone() {
                            watchers.lock().unwrap().push((WATCHER_IDS.fetch_add(1, Ordering::SeqCst), watch));
                        }
                        let report_to = watchers.clone();
                        let report: Report = Arc::new(move |current, total| {
                            let now: Vec<Report> = report_to.lock().unwrap().iter().map(|(_, w)| w.clone()).collect();
                            for watch in now {
                                watch(current, total);
                            }
                        });
                        let task = deferred((job.take().expect("the job is made once"))(report));
                        let full: Promise<ManagerResult<T>> = task.promise.clone();
                        let done: Promise<()> = full.map(|_| ()).boxed().shared();
                        let entry = CardJob { done, watchers: watchers.clone() };
                        state.plus_family_sd_card_jobs.insert(card.to_owned(), entry);
                        Turn::Mine(task, watchers)
                    }
                }
            };
            match turn {
                Turn::Wait(running, watcher) => {
                    running.done.clone().await;
                    if let Some(id) = watcher {
                        running.watchers.lock().unwrap().retain(|(w, _)| *w != id);
                    }
                    // The job deletes its entry before a waiter goes on. Here the job's task may not have run yet: the
                    // waiter lets it, rather than reading the finished entry again and again on its thread (where the
                    // job's task, woken last, can wait behind it for ever).
                    while self.state().plus_family_sd_card_jobs.get(card).is_some_and(|e| Arc::ptr_eq(&e.watchers, &running.watchers)) {
                        tokio::task::yield_now().await;
                    }
                }
                Turn::Mine(task, watchers) => {
                    let full = task.promise.clone();
                    task.start();
                    let result = full.await;
                    let mut state = self.state();
                    if state.plus_family_sd_card_jobs.get(card).is_some_and(|e| Arc::ptr_eq(&e.watchers, &watchers)) {
                        state.plus_family_sd_card_jobs.remove(card);
                    }
                    return result;
                }
            }
        }
    }

    /// The downloaded games' folder (`<netplay>/games`): the only cards online play uses, and writes into.
    pub fn games_folder(&self) -> String {
        node_path::join(&[&self.netplay_folder(), GAMES_FOLDER])
    }

    /// Whether `sd_path` is a card of a game the launcher downloaded (its own, never a card the player added).
    pub fn is_downloaded_card(&self, sd_path: Option<&str>) -> bool {
        sd_path.is_some_and(|sd| !sd.is_empty() && super::moving::is_inside(&self.games_folder(), sd))
    }

    /// The games folder is a link to one every profile shares (tools/staging: each stage's launchers, with their own
    /// plugins, play at once on one PC): its cards are never written, and each profile plays a copy of its own.
    pub(crate) async fn games_shared(&self) -> bool {
        ppo_common::fs_stat::symlink_metadata_async(self.games_folder()).await.is_ok_and(|m| is_link(&m))
    }

    /// `await this.cardMigration`.
    pub(crate) async fn wait_card_migration(&self) {
        let migration = self.state().card_migration.clone();
        if let Some(migration) = migration {
            migration.await;
        }
    }

    /// Makes a downloaded mod's card ready to play online, in place (ppo-dolphin-install's sd_card_in_place: one card per game, no
    /// copy): the plugin and the game's online files written into it. Shared by netplay and playback/render launches,
    /// and the game switch snapshots made ahead, which pass `shown` false (not the Play button's "Preparing SD card").
    /// A Play that comes while one runs waits for it, then checks the card itself.
    pub async fn prepare_plus_family_sd_card(
        &self,
        source_image: &str,
        card: &PlusFamilyCard,
        launch_type: DolphinLaunchType,
        in_use: bool,
        shown: bool,
    ) -> ManagerResult<String> {
        match self.prepare_plus_family_sd_card_inner(source_image, card, launch_type, in_use, shown).await {
            Ok(image) => Ok(image),
            Err(err) => {
                LOG.error(error_text(&err));
                if err.is_sd_card_in_use_error() {
                    return Err(InstallError::new(CARD_NEEDS_UPDATE));
                }
                if err.code() == "EBUSY" || err.code() == "EPERM" {
                    // Windows: another program still has the card open after prepareCardInPlace waited for it (bug report #670)
                    return Err(InstallError::new("Another Dolphin is using the game files. Close it, then try again."));
                }
                Err(InstallError::new(format!("Could not install the online game plugin on {}'s SD card: {}", card.build.name, err.message)))
            }
        }
    }

    async fn prepare_plus_family_sd_card_inner(
        &self,
        source_image: &str,
        card: &PlusFamilyCard,
        launch_type: DolphinLaunchType,
        in_use: bool,
        shown: bool,
    ) -> ManagerResult<String> {
        self.wait_card_migration().await;
        if !self.is_downloaded_card(Some(source_image)) {
            return Err(InstallError::new(format!("{source_image} is not a game the launcher downloaded")));
        }
        // The one plugin of every build.
        let plugin = self.load_online_plugin().await?;
        // Made from the card's own files once per launcher, and kept beside the card (cardOnlineFiles).
        let make_files = online_files_maker(source_image, card);
        let files_key = self.online_files_key(card);
        if self.games_shared().await {
            let files = make_files().await?;
            return self.copy_plus_family_sd_card(source_image, card, &plugin, files, launch_type, in_use, shown).await;
        }
        let hooks = self.hooks();
        let step = |on_progress: Option<Report>| {
            let (image, plugin_data, plugin_path) = (source_image.to_owned(), plugin.data.clone(), plus_family_plugin_path(&card.build.folder));
            let files_key = files_key.clone();
            let make_files = make_files.clone();
            let hooks = hooks.clone();
            self.card_job(
                source_image,
                move |_report| async move {
                    let log = info_log();
                    let files = match &hooks.card_online_files {
                        Some(hook) => hook(image.clone()).await?,
                        None => card_online_files(&image, &files_key, make_files, CardOnlineFiles { in_use, log: Some(&log) }).await?,
                    };
                    let mut all = vec![SdFile { sd_path: plugin_path, data: plugin_data }];
                    all.extend(files);
                    match &hooks.prepare_card_in_place {
                        Some(hook) => hook(image.clone()).await,
                        None => prepare_card_in_place(InPlaceOptions { in_use, log: Some(&log), ..InPlaceOptions::new(&image, &all) }).await,
                    }
                },
                on_progress,
            )
        };
        let result: InPlaceResult = if shown {
            self.with_progress(launch_type, DolphinSetupPhase::PrepareSdCard, |progress| step(Some(progress))).await?
        } else {
            step(None).await?
        };
        LOG.info(format!("Online plugin {} on {} ({}): {}", &plugin.sha256[..12.min(plugin.sha256.len())], result.image, card.build.id, result.action.as_str()));
        Ok(result.image)
    }

    /// A shared games folder's card (`_gamesShared`): copied once with the plugin (`<netplay>/pponline-sd-<id>`).
    #[allow(clippy::too_many_arguments)]
    async fn copy_plus_family_sd_card(
        &self,
        source_image: &str,
        card: &PlusFamilyCard,
        plugin: &PluginBinary,
        files: Vec<SdFile>,
        launch_type: DolphinLaunchType,
        in_use: bool,
        shown: bool,
    ) -> ManagerResult<String> {
        let output_dir = node_path::join(&[&self.netplay_folder(), &format!("{MOD_CARD_COPY_PREFIX}{}", card.build.id)]);
        let template = self.with_path_env(default_user_template);
        let step = |on_progress: Option<Report>| {
            let (source, output, plugin, sd_path) = (source_image.to_owned(), output_dir.clone(), plugin.clone(), plus_family_plugin_path(&card.build.folder));
            let protected: Vec<String> = template.clone().into_iter().collect();
            let files = files.clone();
            self.card_job(
                &output_dir,
                move |report| async move {
                    let log = info_log();
                    let result = install_plugin_on_sd_card(SdInstallOptions {
                        sd_path: Some(&sd_path),
                        protected_paths: &protected,
                        files: &files,
                        log: Some(&log),
                        on_progress: Some(Box::new(move |current: u64, total: u64| {
                            report(current as f64, total as f64);
                            Ok(())
                        })),
                        in_use,
                        ..SdInstallOptions::new(&source, &output, &plugin)
                    })
                    .await;
                    result
                },
                on_progress,
            )
        };
        let result = if shown {
            self.with_progress(launch_type, DolphinSetupPhase::PrepareSdCard, |progress| step(Some(progress))).await?
        } else {
            step(None).await?
        };
        LOG.info(format!(
            "Online plugin {} on {} ({}, shared games): {}",
            &plugin.sha256[..12.min(plugin.sha256.len())],
            result.image,
            card.build.id,
            result.action.as_str()
        ));
        Ok(result.image)
    }

    /// The key the online files kept beside a card were made for (cardOnlineFiles): the game and this launcher.
    fn online_files_key(&self, card: &PlusFamilyCard) -> String {
        let app = &self.0.app;
        format!("{}|{}{}", card.build.id, app.version, if app.packaged { String::new() } else { format!("|dev {}", std::process::id()) })
    }

    /// Which mod of P+ a game's card is (plus_family.rs, by its card and boot file): none for another game.
    pub(crate) async fn plus_family_card_of(&self, build: &ModBuild) -> Option<PlusFamilyCard> {
        build.sd_path.as_deref().filter(|s| !s.is_empty())?;
        let boot = self.get_installation(DolphinLaunchType::Netplay).netplay_launcher_dol();
        let game = PlusFamilyGame { sd_path: build.sd_path.clone(), launcher_path: build.launcher_path.clone() };
        identify_plus_family_card(&game, &boot).await
    }

    /// A mod of P+'s netplay Code Menu fix for playing it alone (netplayMenuFix's activation).
    pub(crate) async fn offline_code_menu_fix(&self, build: &ModBuild, card: &PlusFamilyCard) -> Vec<CardFile> {
        let Some(sd_path) = build.sd_path.as_deref().filter(|s| !s.is_empty()) else {
            return Vec::new();
        };
        let log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(|message: &str| LOG.info(message));
        netplay_menu_fix_with(sd_path, &card.build.folder, Some(log), true).await
    }

    /// A downloaded game's card as it came, before Other Games plays it (Play offline, a lobby): our plugin and online
    /// files off it again (a few small files), but `files`, and for a mod of P+ (`plus_family`) the fighter files of its
    /// online files (fighter_relocs.rs): a moveset as it came can relocate a hitbox's number, which the game then reads
    /// as the moveset's address (bug report #772: REX's Master Chief's up-tilt KOs at once in an Other Games room, as
    /// offline before 7518f791f). A card the player added is never written; nor one with nothing of ours.
    pub async fn plain_downloaded_card(&self, sd_path: Option<&str>, files: Vec<CardFile>, plus_family: Option<&PlusFamilyCard>) -> ManagerResult<()> {
        let pplus_card = self.get_installation(DolphinLaunchType::Netplay).sd_card_image();
        let ours = if self.is_downloaded_card(sd_path) {
            !self.games_shared().await
        } else {
            node_path::resolve(&[sd_path.unwrap_or("")]) == node_path::resolve(&[&pplus_card])
        };
        let Some(sd_path) = sd_path.filter(|s| !s.is_empty()) else {
            return Ok(());
        };
        if !ours {
            return Ok(());
        }
        self.wait_card_migration().await;
        // Only a downloaded card has its online files beside it (P+'s own has the plugin alone).
        let fighters = plus_family
            .filter(|_| self.is_downloaded_card(Some(sd_path)))
            .map(|card| (online_files_maker(sd_path, card), self.online_files_key(card), card.build.folder.clone()));
        let state = read_in_place_state(sd_path).await;
        if state.is_none_or(|s| s.written.is_empty()) && files.is_empty() && fighters.is_none() {
            return Ok(());
        }
        let files = sd_files(files);
        let weak = self.weak();
        let hooks = self.hooks();
        let image = sd_path.to_owned();
        let result = self
            .card_job(
                sd_path,
                move |_report| async move {
                    let in_use = DolphinManager::from_weak(&weak).is_some_and(|m| m.state().playback_has_card(&image));
                    let log = info_log();
                    let mut files = files;
                    if let Some((make_files, files_key, folder)) = fighters {
                        let online = match &hooks.card_online_files {
                            Some(hook) => hook(image.clone()).await?,
                            None => card_online_files(&image, &files_key, make_files, CardOnlineFiles { in_use, log: Some(&log) }).await?,
                        };
                        files.extend(online.into_iter().filter(|f| is_fighter_file(&f.sd_path, &folder) || is_target_stage_file(&f.sd_path, &folder)));
                    }
                    if let Some(hook) = &hooks.prepare_card_in_place {
                        return hook(image.clone()).await;
                    }
                    prepare_card_in_place(InPlaceOptions { in_use, log: Some(&log), prune: InPlacePrune::Off, ..InPlaceOptions::new(&image, &files) }).await
                },
                None,
            )
            .await;
        match result {
            Ok(_) => Ok(()),
            Err(err) => {
                LOG.error(error_text(&err));
                if err.is_sd_card_in_use_error() {
                    return Err(InstallError::new(CARD_NEEDS_UPDATE));
                }
                Err(err)
            }
        }
    }

    /// Writes our game plugin into P+'s one SD card (`<User>/Wii/sd.raw`, sd_card_in_place: no copy) and
    /// returns its path for Dolphin. The User template is never written. Without a card, nothing is installed unless
    /// Play boots the game (`required`), which then fails. While another of our Dolphins runs (`in_use`), the card it
    /// booted is shared as it is and never written.
    pub(crate) async fn install_online_plugin(
        &self,
        installation: &LocalDolphinInstallation,
        required: bool,
        in_use: bool,
        on_progress: Option<OnProgress>,
    ) -> ManagerResult<Option<String>> {
        let source_image = installation.sd_card_image();
        if !required && !file_exists(&source_image).await {
            return Ok(None);
        }
        let template = self.with_path_env(default_user_template);
        let result: ManagerResult<String> = async {
            self.wait_card_migration().await;
            let plugin = self.load_online_plugin().await?;
            // P+'s one card, the plugin written into it (sd_card_in_place; no copy). Never the template's.
            if let Some(template) = &template {
                assert_not_protected(&source_image, std::slice::from_ref(template)).await?;
            }
            if let Some(report) = &on_progress {
                report(0.0, 1.0);
            }
            let hooks = self.hooks();
            let image = source_image.clone();
            let data = plugin.data.clone();
            let result = self
                .card_job(
                    &source_image,
                    move |_report| async move {
                        if let Some(hook) = &hooks.prepare_card_in_place {
                            return hook(image.clone()).await;
                        }
                        let log = info_log();
                        let files = [SdFile { sd_path: PLUGIN_SD_PATH.to_owned(), data }];
                        prepare_card_in_place(InPlaceOptions { in_use, log: Some(&log), ..InPlaceOptions::new(&image, &files) }).await
                    },
                    None,
                )
                .await?;
            if let Some(report) = &on_progress {
                report(1.0, 1.0);
            }
            LOG.info(format!("Online plugin {} on {}: {}", &plugin.sha256[..12.min(plugin.sha256.len())], result.image, result.action.as_str()));
            Ok(result.image)
        }
        .await;
        match result {
            Ok(image) => Ok(Some(image)),
            Err(err) => {
                LOG.error(error_text(&err));
                if err.is_sd_card_in_use_error() {
                    // The launcher updated (a new plugin) or the P+ card changed while the other Dolphin ran.
                    return Err(InstallError::new(CARD_NEEDS_UPDATE));
                }
                if err.code() == "EBUSY" || err.code() == "EPERM" {
                    // Windows: a Dolphin started before a launcher update still has the card open
                    return Err(InstallError::new("Another Dolphin is using the game files. Close it, then try again."));
                }
                Err(InstallError::new(format!("Could not install the online game plugin on the Project+ SD card: {}", err.message)))
            }
        }
    }
}

/// `lstat(...).isSymbolicLink()`: a symbolic link or, on Windows, a junction (libuv reports both as
/// links, and so does Rust's `is_symlink` for name-surrogate reparse points).
fn is_link(meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// A test hook's future.
pub type HookFuture<T> = BoxFuture<'static, ManagerResult<T>>;
