//! Closing the open netplay game: for a Brawlback match, a search's switch, the launcher quitting,
//! another game, EmissaryRecomp's update.

use super::{DolphinManager, ManagerResult, LOG};
use crate::instance::DolphinInstance;
use ppo_dolphin_base::js::date_now;
use ppo_dolphin_base::quit_if_idle::{close_if_idle, QuitIfIdleOptions};
use ppo_dolphin_base::room_handoff::{is_busy, read_game_status, RoomHandOffResult, StatusRead};
use ppo_dolphin_base::DolphinError;
use ppo_dolphin_install::InstallError;
use ppo_emissary::close::{close_emissary, emissary_idle, CloseOptions};
use std::sync::Arc;
use std::time::Duration;

/// A leaf module's thrown error as the manager rethrows it.
/// (Its class's `name` kept: a TypeError stays one.)
pub(crate) fn from_dolphin(err: DolphinError) -> InstallError {
    let out = match err.name {
        Some(name) => InstallError::named(name, err.message),
        None => InstallError::new(err.message),
    };
    match err.code {
        Some(code) => out.with_code(code),
        None => out,
    }
}

/// `mkdir(dir, { recursive: true })`.
pub(crate) async fn mkdir_p(dir: &str) -> ManagerResult<()> {
    ppo_common::fs_stat::create_dir_all_async(dir).await.map_err(|err| InstallError::io(&err, "mkdir", dir))
}

fn log_info() -> Arc<dyn Fn(&str) + Send + Sync> {
    Arc::new(|message: &str| LOG.info(message))
}

impl DolphinManager {
    /// `this.netplayDolphinInstance === instance`, as a closer's wait sees it: an instance whose
    /// close listener has not logged its exit lines yet still counts (`State::netplay_closing`).
    pub(crate) fn is_current_netplay(&self, instance: &DolphinInstance) -> bool {
        let state = self.state();
        state.netplay_dolphin_instance.as_ref().is_some_and(|open| open.same(instance))
            || state.netplay_closing.as_ref().is_some_and(|closing| closing.same(instance))
    }

    /// A close listener has logged its exit lines: its instance is gone for the closers' waits too.
    pub(crate) fn netplay_exit_logged(&self, instance: &DolphinInstance) {
        let mut state = self.state();
        if state.netplay_closing.as_ref().is_some_and(|closing| closing.same(instance)) {
            state.netplay_closing = None;
        }
    }

    /// `this.netplayDolphinInstance` is set, as a closer's wait sees it (see [`Self::is_current_netplay`]).
    fn netplay_open_for_closers(&self) -> bool {
        let state = self.state();
        state.netplay_dolphin_instance.is_some() || state.netplay_closing.is_some()
    }

    /// Brawlback's matchmaking found a match first (ppo-brawlback): the open netplay game
    /// closes whatever it is doing, a search in the waiting room included. The match is played in
    /// Brawlback's Dolphin, and one game at a time has the controller adapter. The game is asked
    /// first, so it cancels its search and writes its saves as when its window is closed; one that
    /// has not closed by then (`closing_timeout_ms`, 1.5 s unless given) is ended. Resolves once it is
    /// gone.
    pub async fn close_netplay_for_brawlback(&self, closing_timeout_ms: Option<i64>) -> ManagerResult<()> {
        self.close_netplay_on_purpose("A Brawlback match was found", closing_timeout_ms.unwrap_or(1500)).await
    }

    /// A search of several games found its match in a game this Dolphin could not switch to by itself (no snapshot of
    /// it yet, docs/design/game-switch.md §4.3): the game closes as for a Brawlback match, and the launcher starts that
    /// game with the paired Play.
    pub async fn close_netplay_for_switch(&self) -> ManagerResult<()> {
        self.close_netplay_on_purpose("A search's match is in another game", 1500).await
    }

    /// Play on a tournament's set while another of the main games is open (docs/design/tournaments.md §22): that game
    /// closes and the set's starts, as a match found in another game does, unless it is in a match or a search
    /// ([`RoomHandOffResult::Busy`]). None when it has to be closed by hand: a game without P+'s online plugin (an
    /// Other Games game, Project Punch) says nothing of what it is doing, nor does one that is still starting.
    pub async fn close_netplay_for_set(&self) -> ManagerResult<Option<RoomHandOffResult>> {
        let no_plugin = {
            let state = self.state();
            state.netplay_other_game.is_some() && state.netplay_plus_family.is_none()
        };
        if no_plugin {
            return Ok(None);
        }
        let StatusRead::Fresh { status } = read_game_status(&self.netplay_online_dir(), date_now() as i64).await else {
            return Ok(None);
        };
        if is_busy(&status) {
            return Ok(Some(RoomHandOffResult::Busy));
        }
        self.close_netplay_on_purpose("A tournament's set is in another game", 1500).await?;
        Ok(Some(RoomHandOffResult::NotRunning))
    }

    async fn close_netplay_on_purpose(&self, why: &str, closing_timeout_ms: i64) -> ManagerResult<()> {
        let (instance, is_emissary) = {
            let mut state = self.state();
            let Some(instance) = state.netplay_dolphin_instance.clone() else {
                return Ok(());
            };
            state.netplay_closed_on_purpose = Some(instance.clone());
            (instance, state.netplay_is_emissary)
        };
        if is_emissary {
            LOG.info(format!("{why}: closing EmissaryRecomp"));
            self.close_emissary_instance(&instance).await?;
        } else {
            LOG.info(format!("{why}: closing the netplay Dolphin"));
            let dir = self.netplay_online_dir();
            mkdir_p(&dir).await?;
            // The other player is waiting, and the player is looking at a desktop meanwhile. A game that
            // has answered has stopped its game within a tenth of a second (its search cancelled, its
            // save and card closed); what it does after that until it exits took 2 to 4 seconds when
            // measured. It gets a second and a half of it, not the fifteen a quitting launcher gives
            // (longer when the controller needs it to close by itself: ppo-brawlback's controls).
            let is_open = || self.is_current_netplay(&instance);
            let closed = close_if_idle(
                &dir,
                &is_open,
                QuitIfIdleOptions {
                    force: Some(true),
                    closing_timeout_ms: Some(closing_timeout_ms),
                    poll_ms: Some(50),
                    log: Some(log_info()),
                    ..Default::default()
                },
            )
            .await
            .map_err(from_dolphin)?;
            if !closed {
                LOG.warn("The netplay Dolphin did not close: ending it");
                instance.stop();
            }
        }
        // The process is gone once its close event cleared the instance.
        let mut waited = 0;
        while self.is_current_netplay(&instance) && waited < 5000 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            waited += 50;
        }
        Ok(())
    }

    /// Closes the open netplay Dolphin if it has no game (its main window only, after the game was
    /// stopped, or Configure), so Play, a room or Other Games can start one without the player closing
    /// it first (quit_if_idle). True when no netplay Dolphin is open (any more); false while one is
    /// in a game. A playback Dolphin (a replay, a spectated game) is never asked: it has its own User
    /// folder and is not the game.
    pub async fn close_netplay_if_idle(&self) -> ManagerResult<bool> {
        let is_emissary = {
            let state = self.state();
            if state.netplay_dolphin_instance.is_none() {
                return Ok(true);
            }
            state.netplay_is_emissary
        };
        // EmissaryRecomp has no window without its game: it is never "open without a game", and
        // Project+ clicks are handed to it (closeNetplayForOtherGame closes it for another game).
        if is_emissary {
            return Ok(false);
        }
        let dir = self.netplay_online_dir();
        mkdir_p(&dir).await?;
        let is_open = || self.netplay_open_for_closers();
        close_if_idle(&dir, &is_open, QuitIfIdleOptions { log: Some(log_info()), ..Default::default() }).await.map_err(from_dolphin)
    }

    /// The launcher is quitting: in its Launch Project+ mode (`launchGameOnPlay`) the open netplay
    /// Dolphin closes with it, game or not (2026-10-24). It is asked first, so it leaves its room and
    /// writes its saves as when its window is closed; one that has not closed by then is ended. In the
    /// Launch Dolphin mode, and for a playback Dolphin (a replay, a spectated game), nothing changes.
    pub async fn close_netplay_for_quit(&self) -> ManagerResult<()> {
        let (instance, is_emissary) = {
            let state = self.state();
            (state.netplay_dolphin_instance.clone(), state.netplay_is_emissary)
        };
        let Some(instance) = instance else {
            return Ok(());
        };
        if !self.0.settings.get().settings.launch_game_on_play {
            return Ok(());
        }
        if is_emissary {
            LOG.info("The launcher is quitting: closing EmissaryRecomp");
            self.close_emissary_instance(&instance).await?;
            return Ok(());
        }
        LOG.info("The launcher is quitting: closing the netplay Dolphin");
        let dir = self.netplay_online_dir();
        mkdir_p(&dir).await?;
        let is_open = || self.is_current_netplay(&instance);
        let closed = close_if_idle(&dir, &is_open, QuitIfIdleOptions { force: Some(true), log: Some(log_info()), ..Default::default() })
            .await
            .map_err(from_dolphin)?;
        if !closed {
            LOG.warn("The netplay Dolphin did not close: ending it");
            instance.stop();
        }
        Ok(())
    }

    /// Another game (an Other Games room, Project Punch, Dolphin's controller settings for them) is
    /// about to start (in Dolphin; Project Punch maybe in EmissaryRecomp again). An open Dolphin closes if it has no game (closeNetplayIfIdle);
    /// EmissaryRecomp closes unless its game is busy (a match, a search, a set between its games:
    /// ppo-emissary). True when nothing is open any more.
    pub async fn close_netplay_for_other_game(&self) -> ManagerResult<bool> {
        let (instance, is_emissary) = {
            let state = self.state();
            (state.netplay_dolphin_instance.clone(), state.netplay_is_emissary)
        };
        let Some(instance) = instance else {
            return Ok(true);
        };
        if !is_emissary {
            return self.close_netplay_if_idle().await;
        }
        let idle = emissary_idle(&self.netplay_online_dir(), instance.pid().map(f64::from), ppo_dolphin_base::js::date_now()).await;
        if !idle.is_idle() {
            LOG.info(format!("EmissaryRecomp stays open for another game: {}", idle.why().unwrap_or_default()));
            return Ok(false);
        }
        LOG.info("Closing EmissaryRecomp: another game starts");
        self.close_emissary_instance(&instance).await
    }

    /// A newer EmissaryRecomp was downloaded while it ran (staged): a room, Direct or queue click
    /// closes it when its game is idle, so the click starts the new version (the update applies
    /// before the next game, never during one, and never between a set's games). True when it closed.
    /// Project Punch in it stays, as in Dolphin: the click is refused (handOffRefusedBy).
    pub async fn close_emissary_for_update(&self) -> ManagerResult<bool> {
        let (instance, is_emissary, no_plugin) = {
            let state = self.state();
            // (A game without P+'s online plugin: Project Punch. A mod of P+ has one: netplayPlusFamily.)
            let no_plugin = state.netplay_other_game.is_some() && state.netplay_plus_family.is_none();
            (state.netplay_dolphin_instance.clone(), state.netplay_is_emissary, no_plugin)
        };
        let emissary = self.emissary();
        let (Some(instance), true, Some(emissary), false) = (instance, is_emissary, emissary, no_plugin) else {
            return Ok(false);
        };
        let Some(staged) = emissary.staged_version().await else {
            return Ok(false);
        };
        let idle = emissary_idle(&self.netplay_online_dir(), instance.pid().map(f64::from), ppo_dolphin_base::js::date_now()).await;
        if !idle.is_idle() {
            LOG.info(format!("EmissaryRecomp {staged} is downloaded; the open one stays: {}", idle.why().unwrap_or_default()));
            return Ok(false);
        }
        LOG.info(format!("Closing EmissaryRecomp: {staged} is downloaded and its game is idle"));
        self.close_emissary_instance(&instance).await
    }

    /// `_closeEmissary(instance)`.
    pub(crate) async fn close_emissary_instance(&self, instance: &DolphinInstance) -> ManagerResult<bool> {
        let is_open = || self.is_current_netplay(instance);
        let kill = || instance.stop();
        close_emissary(
            instance.pid(),
            &is_open,
            &kill,
            CloseOptions { log: Some(Box::new(|message: &str| LOG.info(message))), ..Default::default() },
        )
        .await
        .map_err(|err| InstallError::new(err.0))
    }
}
