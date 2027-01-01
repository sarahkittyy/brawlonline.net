//! The playback Dolphin: replays, highlights, spectated games and renders.

use super::closing::from_dolphin;
use super::playback_graphics::play_picture_args;
use super::{error_text, CardListUse, map_delete, map_get, map_set, DolphinManager, Inner, ManagerResult, MessageBoxOptions, PlaybackEngine, LOG};
use crate::instance::{random_command_id, start_now, PlaybackDolphinInstance, SpawnOptions};
use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_common::online_games::PPLUS_ONLINE_GAME;
use ppo_common::file_exists::file_exists;
use ppo_common::node_path;
use ppo_common::test_mode::TestModeOptions;
use ppo_dolphin_base::error::{DolphinError, DolphinResult};
use ppo_dolphin_base::netplay_args::{build_playback_dolphin_args, build_render_dolphin_args, build_render_input_display_args, card_overlay_args, CardOverlay, NetplayArgsInput, NetplayTestMode, PlaybackArgsInput, RenderDolphinSettings, SkinPreview};
use ppo_dolphin_base::playback_textures::{find_playback_textures, GfxTextureSettings, PlaybackTextures};
use ppo_dolphin_base::render_queue::{RenderDolphin, RenderKey};
use ppo_dolphin_base::types::{
    DolphinClosedEvent, DolphinErrorEvent, DolphinEvent, DolphinLaunchType, DolphinPlaybackClosedEvent, DolphinPlaybackStatusEvent, DolphinRosettaRequiredEvent,
    DolphinSetupPhase, PlaybackOverlayFile, ReplayPlaybackStatus,
};
use ppo_dolphin_base::config::config::PartialSyncedDolphinSettings;
use ppo_dolphin_base::from_others::InputDisplaySettings;
use ppo_dolphin_base::js::JsNumber;
use ppo_dolphin_install::local_installation::LocalDolphinInstallation;
use ppo_dolphin_install::paths::project_plus_store_folder;
use ppo_dolphin_install::InstallError;
use ppo_dolphin_mods::mod_textures::{find_mod_textures, read_cache_hires_textures_setting, read_hires_textures_setting};
use ppo_dolphin_mods::plus_family::{mod_id_from_release, plus_family_build, plus_family_game_settings};
use ppo_settings::types::PlayProjectPlusWith;
use serde_json::{Map, Value};
use std::sync::{Arc, Weak};
use std::time::Duration;

/// `${err}` of `writeFile(tmp, JSON.stringify(undefined))` (Node 20): writeOverlay of an overlay that is `undefined`.
pub const OVERLAY_OF_UNDEFINED: &str = "TypeError [ERR_INVALID_ARG_TYPE]: The \"data\" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received undefined";

/// `Pick<TestModeOptions, "active" | "harnessPort" | "dolphinExtraArgs">`.
pub(crate) fn netplay_test_mode(test: &TestModeOptions) -> NetplayTestMode {
    NetplayTestMode { active: test.active, harness_port: test.harness_port.map(u32::from), dolphin_extra_args: test.dolphin_extra_args.clone() }
}

/// The GFX.ini readers of ppo-dolphin-mods, for playback_textures.
struct GfxSettings;

impl GfxTextureSettings for GfxSettings {
    fn read_hires_textures_setting<'a>(&'a self, user_folder: &'a str) -> BoxFuture<'a, Option<bool>> {
        read_hires_textures_setting(user_folder).boxed()
    }
    fn read_cache_hires_textures_setting<'a>(&'a self, user_folder: &'a str) -> BoxFuture<'a, Option<bool>> {
        read_cache_hires_textures_setting(user_folder).boxed()
    }
}

/// `JSON.stringify(render)`: `{"music":...,"resolution":...}`, and for a skin preview its card
/// overlay's key (null: none): another overlay, or a preview after a render, is another command line.
fn render_text(render: &RenderDolphinSettings, preview: Option<&SkinPreview>) -> String {
    match preview {
        Some(p) => {
            let key = p.overlay.as_ref().map_or(Value::Null, |o| Value::String(o.key.clone()));
            format!("{{\"music\":{},\"resolution\":{},\"preview\":{key}}}", render.music, render.resolution)
        }
        None => format!("{{\"music\":{},\"resolution\":{}}}", render.music, render.resolution),
    }
}

/// `mkdir(dirname(file), { recursive: true })` then `writeFile(file, text)`.
pub(crate) async fn write_file_p(file: &str, text: &str) -> ManagerResult<()> {
    let dir = node_path::dirname(file);
    ppo_common::fs_stat::create_dir_all_async(&dir).await.map_err(|err| InstallError::io(&err, "mkdir", &dir))?;
    tokio::fs::write(file, text).await.map_err(|err| InstallError::io(&err, "open", file))
}

/// The render Dolphin of one key, as the render queue sees it.
struct RenderHandle {
    manager: Weak<Inner>,
    key: RenderKey,
    /// A skin preview's (launch_skin_preview_dolphin).
    preview: Option<SkinPreview>,
}

const RENDER_ID: &str = "render";

// playback_engines records the requested engine, even when Emissary fell back to Dolphin.
// Check the actual player and ignore the hidden Dolphin that encodes every MP4.
#[derive(Debug, PartialEq, Eq)]
enum OutlineSource {
    Off,
    Play,
    Playback,
}

fn outline_source(preference: PlayProjectPlusWith, state: &super::State) -> OutlineSource {
    if preference == PlayProjectPlusWith::Dolphin {
        return OutlineSource::Off;
    }
    let players = &state.playback_dolphin_instances;
    let player = map_get(players, "playback").or_else(|| {
        players.iter().find(|(id, _)| id != RENDER_ID && id != "configure" && !id.starts_with("multiview-"))
            .map(|(_, instance)| instance)
    });
    match player {
        Some(instance) if instance.is_emissary() => OutlineSource::Playback,
        Some(_) => OutlineSource::Off,
        None if state.netplay_dolphin_instance.is_some() && !state.netplay_is_emissary => OutlineSource::Off,
        None => OutlineSource::Play,
    }
}

#[test]
fn dolphin_playback_ignores_emissary_outlines() {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().to_str().unwrap();
    let mut state = super::State::new();
    let dolphin = PlaybackDolphinInstance::new(user, "Dolphin", vec![], SpawnOptions::default(), None);
    map_set(&mut state.playback_dolphin_instances, RENDER_ID, dolphin.clone());
    assert_eq!(outline_source(PlayProjectPlusWith::Dolphin, &state), OutlineSource::Off);
    assert_eq!(outline_source(PlayProjectPlusWith::Emissary, &state), OutlineSource::Play);
    map_set(&mut state.playback_dolphin_instances, "playback", dolphin);
    assert_eq!(outline_source(PlayProjectPlusWith::Emissary, &state), OutlineSource::Off);
    let recomp = PlaybackDolphinInstance::new(user, "Emissary", vec![], SpawnOptions::default(), Some("BRAWL_ONLINE_REPLAY_COMM".into()));
    map_set(&mut state.playback_dolphin_instances, "playback", recomp);
    assert_eq!(outline_source(PlayProjectPlusWith::Emissary, &state), OutlineSource::Playback);
    assert_eq!(outline_source(PlayProjectPlusWith::Dolphin, &state), OutlineSource::Off);
}

fn outline_style(config: &str) -> u8 {
    ppo_emissary::launch::get_toml_value(config, "video", "outlines")
        .and_then(|value| value.parse::<i32>().ok())
        .unwrap_or_default()
        .clamp(0, 2) as u8
}

async fn set_render_outlines(comm: &mut Map<String, Value>, user_data: Option<&str>) {
    let style = match user_data {
        Some(user) => tokio::fs::read_to_string(node_path::join(&[user, "Config.toml"])).await
            .map(|config| outline_style(&config)).unwrap_or_default(),
        None => 0,
    };
    comm.insert("fighterOutlines".into(), Value::from(style));
}

#[tokio::test]
async fn clip_outline_changes_between_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().to_str();
    let path = dir.path().join("Config.toml");
    let mut comm = Map::new();
    set_render_outlines(&mut comm, user).await;
    assert_eq!(comm["fighterOutlines"], 0);
    for style in [2, 0, 1, 2] {
        std::fs::write(&path, format!("[video]\noutlines = {style}\n")).unwrap();
        set_render_outlines(&mut comm, user).await;
        assert_eq!(comm["fighterOutlines"], style);
    }
    // A Dolphin-only job must ignore the Emissary config even if Thick is saved.
    set_render_outlines(&mut comm, None).await;
    assert_eq!(comm["fighterOutlines"], 0);
}

#[test]
fn clip_outline_styles() {
    assert_eq!(outline_style("[video]\noutlines = 2 # thick"), 2);
    assert_eq!(outline_style("[video]\noutlines=1"), 1);
    assert_eq!(outline_style("[video]\noutlines=0"), 0);
    assert_eq!(outline_style("[other]\noutlines=2"), 0);
    assert_eq!(outline_style("[video]\noutlines=bad"), 0);
}

impl RenderHandle {
    fn manager(&self) -> DolphinResult<DolphinManager> {
        DolphinManager::from_weak(&self.manager).ok_or_else(|| DolphinError::new("The Dolphin manager is gone"))
    }
}

impl RenderDolphin for RenderHandle {
    fn play(&self, comm: Map<String, Value>) -> BoxFuture<'_, DolphinResult<()>> {
        async move {
            let manager = self.manager()?;
            let render = RenderDolphinSettings { music: self.key.music, resolution: self.key.resolution };
            manager
                .launch_playback_dolphin_with(RENDER_ID, comm, self.key.release.clone(), Some(render), self.preview.clone())
                .await
                .map_err(|err| DolphinError::new(err.message))
        }
        .boxed()
    }

    fn read_status(&self) -> BoxFuture<'_, DolphinResult<Option<ReplayPlaybackStatus>>> {
        async move { Ok(self.manager()?.playback_status(RENDER_ID).await) }.boxed()
    }

    fn is_open(&self) -> bool {
        self.manager().is_ok_and(|m| m.is_playback_open(RENDER_ID))
    }

    fn close(&self) -> BoxFuture<'_, DolphinResult<()>> {
        async move {
            let manager = self.manager()?;
            let render = RenderDolphinSettings { music: self.key.music, resolution: self.key.resolution };
            let instance = {
                let state = manager.state();
                // (Another's by now, started in the place of this one: not this one's to close.)
                let ours = map_get(&state.render_settings, RENDER_ID).is_none_or(|s| *s == render_text(&render, self.preview.as_ref()));
                map_get(&state.playback_dolphin_instances, RENDER_ID).filter(|_| ours).cloned()
            };
            if let Some(instance) = instance {
                manager.stop_playback(RENDER_ID, &instance).await;
            }
            Ok(())
        }
        .boxed()
    }
}

impl DolphinManager {
    /// Whether the playback Dolphin `id` is open (`id` "playback" unless given).
    pub fn is_playback_open(&self, id: &str) -> bool {
        map_get(&self.state().playback_dolphin_instances, id).is_some()
    }

    /// What the playback Dolphin `id` plays (its status file), or `None` when it isn't open.
    pub async fn playback_status(&self, id: &str) -> Option<ReplayPlaybackStatus> {
        let instance = map_get(&self.state().playback_dolphin_instances, id).cloned();
        match instance {
            Some(instance) => instance.read_status().await,
            None => None,
        }
    }

    /// Writes the spectator chat for the playback Dolphin `id`'s window; false when it isn't open.
    pub async fn write_playback_chat(&self, id: &str, chat: Option<&Value>) -> ManagerResult<bool> {
        let instance = map_get(&self.state().playback_dolphin_instances, id).cloned();
        let Some(instance) = instance else {
            return Ok(false);
        };
        instance.write_chat(chat).await?;
        Ok(true)
    }

    /// Writes the spectator list (the chat's Spectators window) for the playback Dolphin `id`; false when it isn't open.
    pub async fn write_playback_spectators(&self, id: &str, list: Option<&Value>) -> ManagerResult<bool> {
        let instance = map_get(&self.state().playback_dolphin_instances, id).cloned();
        let Some(instance) = instance else {
            return Ok(false);
        };
        instance.write_spectators(list).await?;
        Ok(true)
    }

    /// Where the window of playback instance `id` sits (`<comm>.window.json`, ReplayPlayback.h's WindowPlacement),
    /// also for the instance started later; `None` forgets it (and deletes the file of an open one).
    pub async fn set_playback_window(&self, id: &str, window: Option<Value>) {
        let instance = {
            let mut state = self.state();
            match &window {
                Some(w) => map_set(&mut state.playback_windows, id, w.clone()),
                None => {
                    map_delete(&mut state.playback_windows, id);
                }
            }
            map_get(&state.playback_dolphin_instances, id).cloned()
        };
        if let Some(instance) = instance {
            if let Err(err) = instance.write_window(window.as_ref()).await {
                LOG.warn(format!("window: {}", error_text(&err)));
            }
        }
    }

    /// The process id of playback instance `id`, while it runs.
    pub fn playback_pid(&self, id: &str) -> Option<u32> {
        map_get(&self.state().playback_dolphin_instances, id).and_then(|i| i.pid())
    }

    /// The seek bar's launcher side for the playback Dolphins (also each one started later).
    pub async fn set_playback_overlay(&self, overlay: Option<PlaybackOverlayFile>) {
        self.set_overlay(overlay, false).await;
    }

    /// setPlaybackOverlay without `overlay` (`undefined`): none for room watch, and each playback Dolphin's write of
    /// it fails as `writeFile(tmp, JSON.stringify(undefined))` does, logged.
    pub async fn set_playback_overlay_undefined(&self) {
        self.set_overlay(None, true).await;
    }

    async fn set_overlay(&self, overlay: Option<PlaybackOverlayFile>, undefined: bool) {
        let value = overlay.as_ref().map(|o| serde_json::to_value(o).expect("an overlay is JSON"));
        let instances: Vec<PlaybackDolphinInstance> = {
            let mut state = self.state();
            state.playback_overlay = overlay;
            state.playback_overlay_undefined = undefined;
            state.playback_dolphin_instances.iter().filter(|(id, _)| id != RENDER_ID && id != "configure").map(|(_, i)| i.clone()).collect()
        };
        let writes = instances.iter().map(|instance| {
            let value = value.clone();
            async move {
                if undefined {
                    LOG.warn(format!("overlay: {OVERLAY_OF_UNDEFINED}"));
                } else if let Err(err) = instance.write_overlay(value.as_ref()).await {
                    LOG.warn(format!("overlay: {}", error_text(&err)));
                }
            }
        });
        futures::future::join_all(writes).await;
    }

    /// A replay request's stars, once they are known: written to it again (the same commandId).
    async fn add_replay_marks(&self, instance: PlaybackDolphinInstance, comm: Map<String, Value>) {
        let mode = comm.get("mode").and_then(Value::as_str);
        let replay = comm.get("replay").and_then(Value::as_str).filter(|r| !r.is_empty());
        let paths: Vec<String> = match (mode, replay) {
            (Some("normal"), Some(replay)) => vec![replay.to_owned()],
            _ => comm
                .get("queue")
                .and_then(Value::as_array)
                .map(|queue| queue.iter().map(|q| q.get("path").and_then(Value::as_str).unwrap_or_default().to_owned()).collect())
                .unwrap_or_default(),
        };
        let marks_of = self.state().replay_marks.clone();
        let command_id = comm.get("commandId").and_then(Value::as_str).filter(|id| !id.is_empty());
        let (Some(marks_of), Some(command_id)) = (marks_of, command_id) else {
            return;
        };
        if paths.is_empty() {
            return;
        }
        let result: ManagerResult<()> = async {
            let marks = marks_of(paths).await?;
            if !marks.is_empty() {
                let mut patch = Map::new();
                patch.insert("marks".to_owned(), serde_json::to_value(&marks).expect("marks are JSON"));
                if !instance.update(command_id, patch).await? {
                    LOG.info("replay marks: another request plays now");
                }
            }
            Ok(())
        }
        .await;
        if let Err(err) = result {
            LOG.warn(format!("replay marks: {}", err.message));
        }
    }

    /// Closes the playback Dolphin `id`.
    pub fn close_playback_dolphin(&self, id: &str) {
        let instance = map_get(&self.state().playback_dolphin_instances, id).cloned();
        if let Some(instance) = instance {
            instance.stop();
        }
    }

    /// Where spectated games are written (docs/design/spectating.md §3.3): the playback User folder's `Spectate`.
    pub fn spectate_dir(&self) -> String {
        node_path::join(&[self.get_installation(DolphinLaunchType::Playback).user_folder(), "Spectate"])
    }

    /// Plays `replay_comm` in the playback Dolphin `id`. `pplus_release`: the Project+ release the
    /// replays were recorded on, when it is not the launcher's own: the Dolphin then boots that
    /// release's card (pplus_versions; its files must be here: preparePPlusRelease), and a running
    /// one on another release is closed first. `replay_comm` is the request as the caller made it
    /// (its keys are written in its order); a `commandId` is added when it has none.
    pub async fn launch_playback_dolphin(
        &self,
        id: &str,
        replay_comm: Map<String, Value>,
        pplus_release: Option<String>,
        render: Option<RenderDolphinSettings>,
    ) -> ManagerResult<()> {
        self.launch_playback_dolphin_with(id, replay_comm, pplus_release, render, None).await
    }

    /// [`Self::launch_playback_dolphin`] for a skin preview (a render Dolphin's only).
    async fn launch_playback_dolphin_with(
        &self,
        id: &str,
        replay_comm: Map<String, Value>,
        pplus_release: Option<String>,
        render: Option<RenderDolphinSettings>,
        preview: Option<SkinPreview>,
    ) -> ManagerResult<()> {
        let current = self.pplus_versions()?.current_release().to_owned();
        let release = pplus_release.filter(|r| !r.is_empty() && *r != current);
        // A second request waits, then finds the Dolphin the first one opened.
        let _turn = self.0.sd_card_starts.lock().await;
        self.launch_playback_dolphin_inner(id, replay_comm, release, render, preview.filter(|_| render.is_some())).await
    }

    /// The render Dolphin (render_queue): the playback Dolphin with no window (`-b --render`),
    /// started by the first request, in its own User folder (`<userData>/render/User`) so that it never
    /// shares a NAND or a log with a playback Dolphin open at the same time.
    pub fn launch_render_dolphin(&self, key: RenderKey) -> Arc<dyn RenderDolphin> {
        Arc::new(RenderHandle { manager: self.weak(), key, preview: None })
    }

    /// The render Dolphin of the Skins tab's previews (ppo-skins, docs/design/skins.md): no music,
    /// 480 lines, the launcher's Project+ card, read through `overlay` when a costume is tried.
    pub fn launch_skin_preview_dolphin(&self, overlay: Option<CardOverlay>) -> Arc<dyn RenderDolphin> {
        let key = RenderKey { release: None, music: false, play_anyway: true, resolution: 480 };
        Arc::new(RenderHandle { manager: self.weak(), key, preview: Some(SkinPreview { overlay }) })
    }

    /// The render Dolphin making library skins' thumbnails (ppo-skins thumbnail_service.rs): a skin
    /// preview's at the resolution pictures of `lines` need, reading the card through `overlay`.
    pub fn launch_skin_thumbs_dolphin(&self, overlay: CardOverlay, lines: u32) -> Arc<dyn RenderDolphin> {
        let key = RenderKey { release: None, music: false, play_anyway: true, resolution: lines };
        Arc::new(RenderHandle { manager: self.weak(), key, preview: Some(SkinPreview { overlay: Some(overlay) }) })
    }

    /// A render of the queue runs (its render Dolphin is the queue's).
    pub fn render_busy(&self) -> bool {
        self.state().render_queue.as_ref().is_some_and(|queue| queue.busy())
    }

    fn render_installation(&self) -> LocalDolphinInstallation {
        LocalDolphinInstallation::new(
            DolphinLaunchType::Playback,
            &self.get_dolphin_executable_path(DolphinLaunchType::Playback),
            &node_path::join(&[&self.user_data(), "render"]),
            None,
            false,
        )
    }

    /// The render Dolphin's User folder (its logs go in a bug report's zip).
    pub fn render_user_folder(&self) -> String {
        self.render_installation().user_folder().to_owned()
    }

    async fn launch_playback_dolphin_inner(
        &self,
        id: &str,
        mut replay_comm: Map<String, Value>,
        release: Option<String>,
        render: Option<RenderDolphinSettings>,
        preview: Option<SkinPreview>,
    ) -> ManagerResult<()> {
        let playback_installation = if render.is_some() { self.render_installation() } else { self.get_installation(DolphinLaunchType::Playback) };
        self.assert_not_moving()?;
        let netplay_installation = self.get_installation(DolphinLaunchType::Netplay);
        self.repair_bundled_dolphin().await?;
        let dolphin_path = playback_installation.find_dolphin_executable().await?;
        if render.is_none() {
            self.assert_brawl_online_dolphin(DolphinLaunchType::Playback, true).await?;
        }
        playback_installation.ensure_user_folder(None).await?;

        if map_get(&self.state().playback_dolphin_instances, "configure").is_some() {
            return Err(InstallError::new("Cannot open dolphin if a configuring dolphin is open."));
        }
        let mod_id = mod_id_from_release(release.as_deref());
        let mod_card = match &mod_id {
            Some(mod_id) => self.find_plus_family_card(mod_id).await,
            None => None,
        };
        if let (Some(mod_id), None) = (&mod_id, &mod_card) {
            let name = plus_family_build(mod_id).map_or_else(|| mod_id.clone(), |b| b.name.clone());
            return Err(InstallError::new(format!("Could not find {name}'s SD card. Add {name} in Games, then try again.")));
        }
        // "Play Project+ with: EmissaryRecomp": replays, highlights and spectated games in it too (a
        // spectated game opened Dolphin with EmissaryRecomp set). A render (the recomp can't make
        // videos) and Configure stay Dolphin's.
        let engine = if render.is_none() && id != "configure" && self.0.settings.get().settings.play_project_plus_with == PlayProjectPlusWith::Emissary {
            PlaybackEngine::Emissary
        } else {
            PlaybackEngine::Dolphin
        };
        let mut playback_instance = map_get(&self.state().playback_dolphin_instances, id).cloned();
        if let Some(instance) = playback_instance.clone() {
            let open_engine = map_get(&self.state().playback_engines, id).copied().unwrap_or(PlaybackEngine::Dolphin);
            if open_engine != engine {
                // Settings > Game changed while it was open: the next request opens the other one.
                LOG.info(format!("Restarting the playback in {}", if engine == PlaybackEngine::Emissary { "EmissaryRecomp" } else { "Dolphin" }));
                instance.set_replaced(true);
                self.stop_playback(id, &instance).await;
                playback_instance = None;
            }
        }
        if let Some(instance) = playback_instance.clone() {
            let open_release = map_get(&self.state().playback_releases, id).cloned().flatten();
            if open_release != release {
                // Its card is another Project+ release's or mod's: the game's files are read at boot, so it starts again.
                let next_label = match &mod_card {
                    Some((_, card)) => card.build.name.clone(),
                    None => format!("Project+ {}", release.clone().map_or_else(|| self.pplus_versions().map(|v| v.current_release().to_owned()), Ok)?),
                };
                LOG.info(format!("Restarting the playback Dolphin for {next_label}"));
                instance.set_replaced(true);
                self.stop_playback(id, &instance).await;
                playback_instance = None;
            }
        }
        if let (Some(instance), Some(render)) = (playback_instance.clone(), render.as_ref()) {
            let open_settings = map_get(&self.state().render_settings, id).cloned();
            if open_settings.as_deref() != Some(render_text(render, preview.as_ref()).as_str()) {
                // (Its music and resolution are on its command line.)
                instance.set_replaced(true);
                self.stop_playback(id, &instance).await;
                playback_instance = None;
            }
        }
        let playback_instance = match playback_instance {
            Some(instance) => instance,
            None => {
                self.start_playback_instance(id, &playback_installation, &netplay_installation, &dolphin_path, release, render, preview.as_ref(), engine, mod_card).await?
            }
        };

        let result: ManagerResult<()> = async {
            if render.is_none() && id != "configure" {
                let (overlay, undefined) = {
                    let state = self.state();
                    (state.playback_overlay.clone(), state.playback_overlay_undefined)
                };
                let overlay = overlay.map(|o| serde_json::to_value(o).expect("an overlay is JSON"));
                if undefined {
                    LOG.warn(format!("overlay: {OVERLAY_OF_UNDEFINED}"));
                } else if let Err(err) = playback_instance.write_overlay(overlay.as_ref()).await {
                    LOG.warn(format!("overlay: {}", error_text(&err)));
                }
            }
            // A Multiview cell's place, before the program reads its request (it opens its window there).
            let window = map_get(&self.state().playback_windows, id).cloned();
            if let Some(window) = window {
                if let Err(err) = playback_instance.write_window(Some(&window)).await {
                    LOG.warn(format!("window: {}", error_text(&err)));
                }
            }
            // The render process is reused. Send the style with each job, including Off.
            // Replay options are saved separately from Play after the playback folder is seeded.
            if render.is_some() {
                let source = outline_source(self.0.settings.get().settings.play_project_plus_with, &self.state());
                let user = match source {
                    OutlineSource::Off => None,
                    OutlineSource::Playback => self.emissary().map(|e| e.playback_user_data()),
                    OutlineSource::Play => self.emissary().map(|e| e.user_data()),
                };
                set_render_outlines(&mut replay_comm, user.as_deref()).await;
            }
            // (`play` gives a request without one its commandId, in the caller's object.)
            let has_id = matches!(replay_comm.get("commandId"), Some(Value::String(id)) if !id.is_empty());
            if !has_id {
                replay_comm.insert("commandId".to_owned(), Value::String(random_command_id()));
            }
            playback_instance.play(replay_comm.clone()).await.map_err(|err| {
                if err.is_rosetta_required() {
                    self.emit(DolphinEvent::Error(DolphinErrorEvent::RosettaRequired(DolphinRosettaRequiredEvent {
                        dolphin_type: Some(DolphinLaunchType::Playback),
                    })));
                }
                InstallError::from(err)
            })?;
            // A replay (not a list's highlight, a spectated game or a render): its stars as soon as they are known.
            let mode = replay_comm.get("mode").and_then(Value::as_str);
            let marks = replay_comm.get("marks").is_some_and(|m| !m.is_null());
            if render.is_none() && (mode == Some("queue") || mode == Some("normal")) && !marks {
                let manager = self.clone();
                let instance = playback_instance.clone();
                start_now(async move { manager.add_replay_marks(instance, replay_comm).await });
            }
            Ok(())
        }
        .await;
        result
    }

    /// The `if (!playbackInstance) { ... }` of `_launchPlaybackDolphin`: the instance made, kept and its listeners set.
    #[allow(clippy::too_many_arguments)]
    async fn start_playback_instance(
        &self,
        id: &str,
        playback_installation: &LocalDolphinInstallation,
        netplay_installation: &LocalDolphinInstallation,
        dolphin_path: &str,
        release: Option<String>,
        render: Option<RenderDolphinSettings>,
        preview: Option<&SkinPreview>,
        engine: PlaybackEngine,
        mod_card: Option<(ppo_dolphin_mods::types::ModBuild, ppo_dolphin_mods::plus_family::PlusFamilyCard)>,
    ) -> ManagerResult<PlaybackDolphinInstance> {
        self.launch_gate().await?;
        let mod_disc = match &mod_card {
            Some((m, _)) if file_exists(&m.disc_path).await => Some(m.disc_path.clone()),
            _ => None,
        };
        let iso_path = match mod_disc {
            Some(disc) => Some(disc),
            None => self.get_iso_path().await?,
        };
        let iso_path = iso_path.ok_or_else(|| InstallError::new("No Brawl disc image set. Choose one in Settings > Game."))?;
        self.ensure_netplay_user_folder().await?;
        if mod_card.is_some() {
            // A mod's replay plays on its own card: of Project+'s release only what a mod needs, as its Play gets.
            self.ensure_mod_boot_files(netplay_installation).await?;
        } else {
            self.ensure_project_plus_files(netplay_installation).await?;
            netplay_installation.assert_project_plus_files().await?;
        }
        // The template is in the netplay folder (also when Settings moved it), not in userData
        let store_dir = project_plus_store_folder(&self.netplay_folder());
        // No player's save is there: one without the template's unlocks (the game's own, made at its
        // "Create save file" prompt) is replaced, or vBrawl announces every character after a game.
        // Not while another playback Dolphin has it open.
        let with_unlocks = render.is_some() || self.state().playback_count() == 0;
        self.ensure_brawl_save(playback_installation, &store_dir, false, with_unlocks).await;
        playback_installation.add_game_path(&node_path::dirname(&iso_path)).await?;
        playback_installation.set_default_iso(&iso_path).await?;
        if let Some((_, card)) = &mod_card {
            if let Some(settings) = plus_family_game_settings(card) {
                let file = node_path::join(&[playback_installation.user_folder(), &settings.file]);
                write_file_p(&file, &settings.text).await?;
            }
        }
        // The launcher's Music setting: off applies P+'s Music Off code here too. (A render's is the
        // job's, on its command line.)
        if render.is_none() {
            // And chat as in the game (spectator chat): Disable Chat, and the key that opens the box.
            let s = &self.0.settings;
            let display = s.get_input_display().for_replays();
            playback_installation
                .update_settings(&PartialSyncedDolphinSettings {
                    enable_music: Some(s.get_enable_music()),
                    background_audio: Some(s.get_background_audio()),
                    disable_chat: Some(s.get_disable_chat()),
                    // Replays and spectated games show every player's controller (Show in replays).
                    input_display: Some(InputDisplaySettings {
                        enabled: display.enabled,
                        x: JsNumber(f64::from(display.x)),
                        y: JsNumber(f64::from(display.y)),
                        width: JsNumber(f64::from(display.width)),
                    }),
                    ..Default::default()
                })
                .await?;
            let chat_key = netplay_installation.get_chat_key().await;
            if !chat_key.is_empty() {
                playback_installation.set_chat_key(&chat_key).await?;
            }
        }
        // A Play Dolphin (a game, a queue, a room) or another playback Dolphin may have the card open: spectating then
        // shares it. One on another game's card does not stop this card's update.
        let source_card = match &mod_card {
            Some((m, _)) => m.sd_path.clone().unwrap_or_default(),
            None => netplay_installation.sd_card_image(),
        };
        let in_use = self.state().card_open(&source_card);
        let sd_card_image: Option<String> = match &mod_card {
            Some((m, card)) => {
                Some(self.prepare_plus_family_sd_card(m.sd_path.as_deref().unwrap_or_default(), card, DolphinLaunchType::Playback, in_use, true).await?)
            }
            None => {
                self.with_progress(DolphinLaunchType::Playback, DolphinSetupPhase::PrepareSdCard, |progress| async {
                    match &release {
                        Some(release) => self.release_card(netplay_installation, release, Some(progress)).await.map(Some),
                        None => self.install_online_plugin(netplay_installation, true, in_use, Some(progress)).await,
                    }
                })
                .await?
            }
        };
        {
            let mut state = self.state();
            map_set(&mut state.playback_releases, id, release.clone());
            // (An older release's replay boots that release's card, never the launcher's own.)
            let source = Some(source_card.clone()).filter(|_| mod_card.is_some() || release.is_none());
            let cards = [source, sd_card_image.clone()].into_iter().flatten().filter(|c| !c.is_empty()).collect();
            map_set(&mut state.playback_cards, id, cards);
        }
        let boot_file = match &mod_card {
            Some((_, card)) => card.boot_file.clone(),
            None => netplay_installation.netplay_launcher_dol(),
        };
        // The texture pack Play shows (playback_textures): replays, highlights, spectating, renders.
        let textures: Option<PlaybackTextures> = match &mod_card {
            Some((m, _)) => find_mod_textures(m.launcher_path.as_deref(), m.sd_path.as_deref(), m.game_id.clone().flatten().as_deref(), playback_installation.user_folder())
                .await
                .map(|t| PlaybackTextures { load_path: t.load_path, prefetch: None }),
            None => None,
        };
        let textures = match textures {
            Some(own) => Some(own),
            None => find_playback_textures(netplay_installation.user_folder(), playback_installation.user_folder(), &GfxSettings).await,
        };
        // The player's skins on the card, as in Play (docs/design/skins-library.md §8.1), and each build's own
        // textures in that folder.
        let own_card = sd_card_image.clone().filter(|sd| !sd.is_empty()).and_then(|sd| {
            let id = match &mod_card {
                Some((_, card)) => card.build.catalog_id.clone()?,
                None => PPLUS_ONLINE_GAME.to_owned(),
            };
            Some((id, sd))
        });
        let cards_for = if preview.is_some() || (mod_card.is_none() && release.is_some()) {
            // (A preview has its own overlay. The skins were made to fit the current release's costumes.)
            CardListUse::Textures
        } else if render.is_some() {
            CardListUse::Renders
        } else {
            let state = self.state();
            let has = |id: &str| own_card.as_ref().is_some_and(|(_, sd)| map_get(&state.playback_cards, id).is_some_and(|c| c.contains(sd)));
            CardListUse::Replays { running: state.playback_dolphin_instances.iter().any(|(id, _)| id != RENDER_ID && has(id)) }
        };
        let textures_shown = textures.is_some();
        let test_mode = self.test_mode()?;
        let mut params = build_playback_dolphin_args(&PlaybackArgsInput {
            input: NetplayArgsInput {
                user_args: playback_installation.user_args(),
                sd_card_image: sd_card_image.clone(),
                boot_file: Some(boot_file.clone()),
                test_mode: netplay_test_mode(&test_mode),
            },
            textures,
        })
        .map_err(from_dolphin)?;
        // Replays, highlights and spectating look as Play does, but for what Replay Dolphin sets itself. Not a video,
        // which has the Video Resolution of Settings > Clips, nor a Multiview cell, one of four games at once (below).
        if render.is_none() && !id.starts_with("multiview-") {
            let gfx = |user_folder: &str| node_path::join(&[user_folder, "Config", "GFX.ini"]);
            let read = |file: String| async move { tokio::fs::read(&file).await.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default() };
            let (play, own) = (read(gfx(netplay_installation.user_folder())).await, read(gfx(playback_installation.user_folder())).await);
            params.extend(play_picture_args(&play, &own));
        }
        // A Multiview cell renders at its window's size (Auto, which follows a zoom), not at the player's
        // internal resolution: four games at it, each shown in a quarter of the window, loaded the PC (§2.7).
        if id.starts_with("multiview-") {
            params.extend(["-C".to_owned(), "Graphics.Settings.InternalResolution=0".to_owned()]);
        }
        if let Some(render) = &render {
            params.extend(build_render_dolphin_args(*render));
            if preview.is_some() {
                // (The Skins tab's live view: unthrottled as a render up to its first shown frame,
                // where Dolphin goes to the game's own speed; the player's controller is not in it.)
                params.extend(["-C".to_owned(), "Dolphin.Online.InputDisplay=False".to_owned()]);
            } else {
                params.extend(build_render_input_display_args(self.0.settings.get_input_display()));
            }
            map_set(&mut self.state().render_settings, id, render_text(render, preview));
        }
        if let (Some(overlay), Some(card)) = (preview.and_then(|p| p.overlay.as_ref()), sd_card_image.as_ref().filter(|c| !c.is_empty())) {
            let file = (overlay.write)(card.clone()).await.map_err(InstallError::new)?;
            params.extend(card_overlay_args(&file));
        }
        // The playback NAND must have a Brawl save, or P+ asks to create one before every first replay
        self.check_brawl_save(playback_installation, &store_dir).await;
        let recomp = match (&sd_card_image, engine) {
            (Some(sd), PlaybackEngine::Emissary) if !sd.is_empty() => {
                let folder = mod_card.as_ref().map(|(_, card)| card.build.folder.clone());
                // A Multiview cell (multiview-<n>) plays from a portable root of its own (docs/design/multiview.md).
                let root = if id.starts_with("multiview-") { id } else { ppo_emissary::emissary::EMISSARY_PLAYBACK_FOLDER };
                self.emissary_playback(sd, playback_installation, dolphin_path, folder, Some(boot_file.clone()), root, cards_for).await
            }
            _ => None,
        };
        let user_data = self.user_data();
        // A Multiview cell's game runs below normal priority (docs/design/multiview.md §2.7).
        let below_normal = id.starts_with("multiview-");
        let playback_instance = match &recomp {
            Some(recomp) => {
                let core = recomp.env.iter().find(|(k, _)| k == "BRAWL_ONLINE_CORE").map_or("undefined", |(_, v)| v.as_str());
                LOG.info(format!("Launching EmissaryRecomp {} for playback at path: {} (BRAWL_ONLINE_CORE={core})", recomp.version, recomp.exe));
                PlaybackDolphinInstance::new(
                    &user_data,
                    &recomp.exe,
                    Vec::new(),
                    SpawnOptions { env: Some(recomp.env.clone()), cwd: Some(node_path::dirname(&recomp.exe)), ignore_output: true, below_normal },
                    Some("BRAWL_ONLINE_REPLAY_COMM".to_owned()),
                )
            }
            None => {
                if own_card.is_some() && (textures_shown || cards_for != CardListUse::Textures) {
                    params.extend(self.build_cards_args(cards_for, own_card).await);
                }
                LOG.info(format!("Launching playback dolphin at path: {dolphin_path} {}", params.join(" ")));
                PlaybackDolphinInstance::new(&user_data, dolphin_path, params, SpawnOptions { below_normal, ..Default::default() }, None)
            }
        };
        map_set(&mut self.state().playback_engines, id, engine);
        let created = playback_instance.clone();
        let emissary = if recomp.is_some() { self.emissary() } else { None };
        if let Some(emissary) = &emissary {
            emissary.set_playback_running(true);
        }
        let weak = self.weak();
        let close_id = id.to_owned();
        let what = if render.is_some() { "Render Dolphin" } else { "Playback Dolphin" };
        playback_instance.on_close(move |exit_code, signal| {
            // Only an exit that was not a clean one (a crash, or killed: SIGKILL is also what Linux's
            // out-of-memory killer sends), so the bug report says how it ended (bug report #821);
            // not one the launcher itself closed (stop(): SIGTERM, on Windows too) or ended for a newer one.
            if (exit_code != Some(0) || signal.is_some()) && !created.replaced() && !created.stopped() {
                LOG.warn(format!(
                    "{what} exit code: {}, signal: {}",
                    super::emissary_launch::exit_code_hex(exit_code),
                    super::emissary_launch::signal_text(signal.as_deref())
                ));
            }
            let manager = DolphinManager::from_weak(&weak);
            let emissary = emissary.clone();
            let created = created.clone();
            let id = close_id.clone();
            async move {
                if let Some(emissary) = &emissary {
                    emissary.set_playback_running(false);
                }
                let Some(manager) = manager else {
                    return;
                };
                manager.emit(DolphinEvent::Closed(DolphinClosedEvent::Playback(DolphinPlaybackClosedEvent {
                    instance_id: id.clone(),
                    exit_code: super::configure::closed_code(exit_code),
                    replaced: created.replaced().then_some(true),
                    dolphin_type_first: false,
                })));
                // Remove the instance from the map on close (not a newer one started for the same id meanwhile)
                let mut state = manager.state();
                if map_get(&state.playback_dolphin_instances, &id).is_some_and(|open| open.same(&created)) {
                    map_delete(&mut state.playback_dolphin_instances, &id);
                    map_delete(&mut state.playback_releases, &id);
                    map_delete(&mut state.playback_cards, &id);
                    map_delete(&mut state.render_settings, &id);
                    map_delete(&mut state.playback_engines, &id);
                }
            }
            .boxed()
        });
        // (Logged, not thrown: a throw in the listener would reach no caller.)
        playback_instance.on_error(|err| LOG.error(error_text(&err)));
        // A replay from another version: ask, as §6.5 of docs/design/replays.md says.
        // (A render gives up instead: the player chose before it was queued.)
        if render.is_some() {
            playback_instance.set_on_needs_play_anyway(None);
        } else {
            let host = self.0.host.clone();
            let asked = playback_instance.downgrade();
            playback_instance.set_on_needs_play_anyway(Some(Arc::new(move |status: ReplayPlaybackStatus| {
                LOG.info(format!("Replay refused: {}", status.error_text().unwrap_or_default()));
                let answer = host.show_message_box(MessageBoxOptions {
                    kind: "question".to_owned(),
                    buttons: vec!["Play anyway".to_owned(), "Cancel".to_owned()],
                    default_id: 1,
                    cancel_id: 1,
                    title: Some("Replay".to_owned()),
                    message: "This replay may not play as it was played.".to_owned(),
                    detail: format!("{}\n\nPlay it anyway?", status.error_text().unwrap_or_else(|| "It was recorded with another version.".to_owned())),
                    on_window: false,
                });
                let asked = asked.clone();
                tokio::spawn(async move {
                    if answer.await == 0 {
                        if let Some(instance) = asked.upgrade() {
                            if let Err(err) = instance.play_anyway().await {
                                LOG.error(error_text(&InstallError::from(err)));
                            }
                        }
                    }
                });
            })));
        }
        let weak = self.weak();
        let status_id = id.to_owned();
        playback_instance.set_on_status(Some(Arc::new(move |status| {
            if let Some(manager) = DolphinManager::from_weak(&weak) {
                manager.emit(DolphinEvent::PlaybackStatus(DolphinPlaybackStatusEvent { instance_id: status_id.clone(), status }));
            }
        })));
        map_set(&mut self.state().playback_dolphin_instances, id, playback_instance.clone());
        Ok(playback_instance)
    }

    /// Stops the playback instance `id` and forgets it once it closed (10 s at most).
    pub(crate) fn stop_playback(&self, id: &str, instance: &PlaybackDolphinInstance) -> futures::future::BoxFuture<'static, ()> {
        // (Owned and boxed: callers' futures stay provably Send through the IPC handlers' closures.)
        let (this, id, instance) = (self.clone(), id.to_owned(), instance.clone());
        async move { this.stop_playback_now(&id, &instance).await }.boxed()
    }

    async fn stop_playback_now(&self, id: &str, instance: &PlaybackDolphinInstance) {
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let tx = std::sync::Mutex::new(Some(tx));
        instance.once_close(move |_, _| {
            if let Some(tx) = tx.lock().unwrap().take() {
                let _ = tx.send(());
            }
            async {}.boxed()
        });
        instance.stop();
        if tokio::time::timeout(Duration::from_millis(10_000), rx).await.is_ok() {
            // (after the instance's own close handler, which removes it)
            tokio::task::yield_now().await;
        }
        let mut state = self.state();
        map_delete(&mut state.playback_dolphin_instances, id);
        map_delete(&mut state.playback_releases, id);
        map_delete(&mut state.playback_cards, id);
        map_delete(&mut state.render_settings, id);
        map_delete(&mut state.playback_engines, id);
    }
}
