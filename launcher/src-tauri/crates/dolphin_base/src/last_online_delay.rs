//! launcher/src/dolphin/last_online_delay.ts
//!
//! The delay of the player's last online game (settings `lastOnlineInputDelay`): what the offline input delay matches on
//! Automatic, whose frames change with each game's ping (common/input_delay.ts `onlineFramesToMatch`). While the game
//! runs (our Dolphin or EmissaryRecomp), its `game-status.json` says the running game's delay (`inputDelay.current`,
//! null outside an online game); each new value is kept.

use crate::error::DolphinResult;
use crate::js::date_now;
use crate::room_handoff::{read_game_status, StatusRead};
use futures::future::BoxFuture;
use ppo_core::Scope;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

const LOG: Scope = Scope::new("dolphin/last_online_delay");

/// How often the status is read while the game runs.
pub const LAST_ONLINE_DELAY_POLL_MS: u64 = 5_000;

/// game-status.json's running online game delay, in frames (0-9), or `None`.
pub fn online_delay_of(status: &Value) -> Option<i32> {
    let delay = status.get("inputDelay")?.get("current")?.as_f64()?;
    (delay.trunc() == delay && (0.0..=9.0).contains(&delay)).then_some(delay as i32)
}

/// What `watchLastOnlineDelay` takes of the DolphinManager and the SettingsManager.
pub trait LastOnlineDelayHost: Send + Sync + 'static {
    /// `dolphinManager.isNetplayRunning()`.
    fn is_netplay_running(&self) -> bool;
    /// `dolphinManager.isEmissaryRunning()`.
    fn is_emissary_running(&self) -> bool;
    /// `dolphinManager.netplayOnlineDir()`.
    fn netplay_online_dir(&self) -> String;
    /// `settingsManager.get().settings.lastOnlineInputDelay`.
    fn last_online_input_delay(&self) -> Option<f64>;
    /// `settingsManager.updateSetting("lastOnlineInputDelay", delay)`.
    fn update_last_online_input_delay(&self, delay: i32) -> BoxFuture<'_, DolphinResult<()>>;
}

/// Stops the watch when called (the TypeScript's returned function), or when dropped.
pub struct LastOnlineDelayWatch(tokio::task::JoinHandle<()>);

impl LastOnlineDelayWatch {
    pub fn stop(self) {}
}

impl Drop for LastOnlineDelayWatch {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// (Called inside the launcher's tokio runtime.)
pub fn watch_last_online_delay(host: Arc<dyn LastOnlineDelayHost>) -> LastOnlineDelayWatch {
    LastOnlineDelayWatch(tokio::spawn(async move {
        let period = Duration::from_millis(LAST_ONLINE_DELAY_POLL_MS);
        let mut timer = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
        // (A tick while one is still read is left out, as `busy` leaves it out.)
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            timer.tick().await;
            if !(host.is_netplay_running() || host.is_emissary_running()) {
                continue;
            }
            let read = read_game_status(&host.netplay_online_dir(), date_now()).await;
            let delay = match &read {
                StatusRead::Fresh { status } => online_delay_of(&status.value()),
                _ => None,
            };
            if let Some(delay) = delay {
                if host.last_online_input_delay() != Some(delay as f64) {
                    LOG.info(format!("Online game delay {delay}: offline matches it on Automatic"));
                    if let Err(err) = host.update_last_online_input_delay(delay).await {
                        LOG.warn(format!("Could not read the online game's delay: Error: {err}"));
                    }
                }
            }
        }
    }))
}
