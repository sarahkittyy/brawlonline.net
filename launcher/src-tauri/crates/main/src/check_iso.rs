//! main/check_iso.ts.

use crate::error::MainError;
use crate::verify_iso::verify_iso_cached;
use futures::future::{BoxFuture, FutureExt, Shared};
use ppo_common::copy_file::throttle_progress_default;
use ppo_common::js::{date_now, to_fixed};
use ppo_common::types::IsoValidity;
use ppo_core::Scope;
use ppo_dolphin_base::game_data::{read_game_data, ByteProgress, GameDataFn};
use ppo_dolphin_base::js::JsNumber;
use ppo_dolphin_base::DolphinResult;
use ppo_ipc::Events;
use ppo_platform::log::{format_text, Arg};
use serde::Serialize;
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const LOG: Scope = Scope::new("main/check_iso");

/// `ipc_isoVerificationProgressEvent`: bytes of the disc image hashed so far while `checkValidIso`
/// verifies `path`.
pub const ISO_VERIFICATION_PROGRESS_EVENT: &str = "isoVerification_progress";

/// The event's payload.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IsoVerificationProgress {
    pub path: String,
    pub current: JsNumber,
    pub total: JsNumber,
}

/// What `isoGameDataReader` takes from the Dolphin manager.
pub trait GameDataDolphin: Send + Sync {
    /// `dolphinManager.bundledDolphinReady()`: resolves once the bundled Dolphin (and its
    /// DolphinTool) is installed.
    fn bundled_dolphin_ready(&self) -> BoxFuture<'static, DolphinResult<()>>;
    /// `dolphinManager.dolphinToolPath()`.
    fn dolphin_tool_path(&self) -> String;
}

/// Reads a disc's game data with the bundled Dolphin's DolphinTool (installed at start-up).
pub fn iso_game_data_reader(dolphin_manager: Arc<dyn GameDataDolphin>) -> GameDataFn {
    Arc::new(move |disc_path: String, on_progress: Option<ByteProgress>| {
        let dolphin_manager = dolphin_manager.clone();
        async move {
            dolphin_manager.bundled_dolphin_ready().await?;
            let tool = dolphin_manager.dolphin_tool_path();
            read_game_data(&tool, &disc_path, on_progress).await
        }
        .boxed()
    })
}

type Running = Shared<BoxFuture<'static, IsoValidity>>;

/// The module's state: the checks that run now (`running`), where the cache file is
/// (`app.getPath("userData")`) and where the progress goes.
#[derive(Clone)]
pub struct IsoChecker {
    running: Arc<Mutex<HashMap<String, Running>>>,
    user_data: String,
    events: Events,
}

impl IsoChecker {
    pub fn new(user_data: impl Into<String>, events: Events) -> Self {
        Self { running: Arc::default(), user_data: user_data.into(), events }
    }

    /// Verifies `isoPath` (cached on disk), reporting the reading progress to the renderer.
    /// Callers asking about the same path while it is being checked share that check, so
    /// the Settings page and the game-asset extraction never read the image twice.
    ///
    /// The check runs to its end whether or not the answer is awaited, as a promise does.
    pub fn check_iso(&self, iso_path: &str, game_data: GameDataFn) -> BoxFuture<'static, IsoValidity> {
        let mut running = self.running.lock().unwrap();
        if let Some(existing) = running.get(iso_path) {
            return existing.clone().boxed();
        }
        let this = self.clone();
        let path = iso_path.to_owned();
        let task = tokio::spawn(async move {
            let valid = this.run_check(&path, game_data).await;
            this.running.lock().unwrap().remove(&path);
            valid
        });
        // (A check that panicked: the image is not accepted.)
        let check: Running = async move { task.await.unwrap_or(IsoValidity::Invalid) }.boxed().shared();
        running.insert(iso_path.to_owned(), check.clone());
        check.boxed()
    }

    /// `checkIso` of a truthy path the page sent that is no text (`shown`: its `String`, `received`:
    /// Node's "Received ..." of it): verifyIsoCached's first call, `fs.promises.stat(isoPath)`,
    /// refuses it, and runCheck logs that and answers INVALID. (`running` is keyed by the value:
    /// no check of a text is ever shared with it.)
    pub fn check_iso_not_text(&self, shown: &str, received: &str) -> IsoValidity {
        LOG.warn(format_text(&[
            Arg::text(format!("ISO check of {shown} failed (ERR_INVALID_ARG_TYPE), treating the image as invalid:")),
            Arg::Error(format!(
                "TypeError [ERR_INVALID_ARG_TYPE]: The \"path\" argument must be of type string or an instance of Buffer or URL. {received}"
            )),
        ]));
        IsoValidity::Invalid
    }

    async fn run_check(&self, iso_path: &str, game_data: GameDataFn) -> IsoValidity {
        match self.checked(iso_path, game_data).await {
            Ok(valid) => valid,
            Err(err) => {
                // Reading the file failed (missing, access denied, locked, ...): the player sees "will not work".
                let code = err.code.as_deref().filter(|code| !code.is_empty()).map_or(String::new(), |code| format!(" ({code})"));
                LOG.warn(format_text(&[
                    Arg::text(format!("ISO check of {iso_path} failed{code}, treating the image as invalid:")),
                    Arg::Error(err.stack()),
                ]));
                IsoValidity::Invalid
            }
        }
    }

    async fn checked(&self, iso_path: &str, game_data: GameDataFn) -> Result<IsoValidity, MainError> {
        let cache_file = ppo_dolphin_base::node_path::join(&[&self.user_data, "iso-verification.json"]);
        // Reading the 8.5 GB image takes ~25 s: report it (a cache hit reports nothing).
        let hashed = Arc::new(AtomicBool::new(false));
        let on_progress: ByteProgress = {
            let hashed = hashed.clone();
            let events = self.events.clone();
            let path = iso_path.to_owned();
            let throttled = Mutex::new(throttle_progress_default(move |current: u64, total: u64| -> Result<(), Infallible> {
                hashed.store(true, Ordering::Relaxed);
                events.emit(
                    ISO_VERIFICATION_PROGRESS_EVENT,
                    IsoVerificationProgress {
                        path: path.clone(),
                        current: JsNumber(current as f64),
                        total: JsNumber(total as f64),
                    },
                );
                Ok(())
            }));
            Arc::new(move |current: f64, total: f64| {
                let _ = (throttled.lock().unwrap())(current as u64, total as u64);
            })
        };
        let started = date_now();
        let result = verify_iso_cached(iso_path, &cache_file, Some(on_progress), Some(game_data)).await?;
        let took = if hashed.load(Ordering::Relaxed) {
            format!(" in {} s", to_fixed((date_now() - started) / 1000.0, 1))
        } else {
            String::new()
        };
        let line = format!("ISO check of {iso_path}: {}{took}; {}", result.valid.as_str(), result.detail);
        // A rejected image is logged as a warning, which a release's log keeps.
        if result.valid == IsoValidity::Valid {
            LOG.info(line);
        } else {
            LOG.warn(line);
        }
        Ok(result.valid)
    }
}
