//! The Play button's set-up events (manager.ts `_onStart`, `_onProgress`, `_onComplete`).
//!
//! The events carry the `dolphinType` they were given, whatever the page sent (setup.ts passes it
//! on): [`DolphinTypeValue`].

use super::DolphinManager;
use ppo_dolphin_base::js::JsNumber;
use ppo_dolphin_base::types::{
    DolphinDownloadCompleteEvent, DolphinDownloadProgress, DolphinDownloadProgressEvent, DolphinDownloadStartEvent, DolphinEvent,
    DolphinLaunchType, DolphinSetupPhase, DolphinTypeValue,
};

impl DolphinManager {
    pub(crate) fn on_start(&self, dolphin_type: impl Into<DolphinTypeValue>) {
        self.emit(DolphinEvent::DownloadStart(DolphinDownloadStartEvent { dolphin_type: dolphin_type.into() }));
    }

    /// Sends progress, at most every PROGRESS_INTERVAL_MS per launch type; the start and end of a
    /// step and a change of phase are always sent.
    pub(crate) fn on_progress(&self, dolphin_type: DolphinLaunchType, current: f64, total: f64, phase: Option<DolphinSetupPhase>) {
        // The throttle's lock is let go before the listeners hear the event.
        let send = self.0.progress.lock().unwrap().send(dolphin_type, current, total, phase);
        if !send {
            return;
        }
        self.emit(DolphinEvent::DownloadProgress(DolphinDownloadProgressEvent {
            dolphin_type: dolphin_type.into(),
            progress: DolphinDownloadProgress { current: JsNumber(current), total: JsNumber(total), phase },
        }));
    }

    pub(crate) fn on_complete(&self, dolphin_type: impl Into<DolphinTypeValue>, dolphin_version: Option<String>) {
        self.emit(DolphinEvent::DownloadComplete(DolphinDownloadCompleteEvent { dolphin_type: dolphin_type.into(), dolphin_version }));
    }
}
