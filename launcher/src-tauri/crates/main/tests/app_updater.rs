//! The AppUpdater's cases. The update engine is a stand-in whose checks the tests answer; the clock
//! is tokio's, stopped.

mod common;

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_dolphin_base::node_path;
use ppo_main::app_updater::{
    describe_installer_log, installer_log_file, AppUpdater, EngineCheck, EngineConfig, EngineDownload, LauncherUpdateRequiredError, ProgressInfo,
    UpdateEngine, UpdateState, UpdateStatus, UpdaterEnv, UpdaterLog, UpdaterSettings, DOWNLOAD_MIN_BYTES_PER_STALL_WINDOW,
    DOWNLOAD_RETRY_DELAYS_MS, DOWNLOAD_STALL_MS, INSTALL_IDLE_POLL_MS, INSTALL_STARTED_FILE, START_CHECK_FALLBACK_MS, UPDATE_CHECK_INTERVAL_MS, UPDATE_DIR_ENV,
};
use ppo_main::{MainError, MainResult};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type CheckAnswer = Arc<dyn Fn(&FakeEngine) -> BoxFuture<'static, MainResult<Option<EngineCheck>>> + Send + Sync>;

/// electron-updater's autoUpdater, as an emitter whose checks the tests answer.
struct FakeEngine {
    answer: Mutex<CheckAnswer>,
    updater: Mutex<Option<AppUpdater>>,
    config: Mutex<Option<EngineConfig>>,
    /// What was called, in order: "check", "close", "quit false true".
    calls: Mutex<Vec<String>>,
}

impl FakeEngine {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            answer: Mutex::new(Arc::new(|_| async { Ok(None) }.boxed())),
            updater: Mutex::new(None),
            config: Mutex::new(None),
            calls: Mutex::new(Vec::new()),
        })
    }

    fn count(&self, call: &str) -> usize {
        self.calls.lock().unwrap().iter().filter(|c| c.starts_with(call)).count()
    }

    fn emit_version(&self, version: Option<&str>) {
        let updater = self.updater.lock().unwrap().clone().expect("an updater");
        match version {
            Some(version) => updater.on_update_available(version),
            None => updater.on_update_not_available(),
        }
    }
}

impl UpdateEngine for FakeEngine {
    fn configure(&self, config: EngineConfig) {
        *self.config.lock().unwrap() = Some(config);
    }
    fn has_install(&self) -> bool {
        true
    }
    fn check_for_updates(&self) -> BoxFuture<'static, MainResult<Option<EngineCheck>>> {
        self.calls.lock().unwrap().push("check".to_string());
        let answer = self.answer.lock().unwrap().clone();
        answer(self)
    }
    fn check_for_updates_and_notify(&self) -> BoxFuture<'static, MainResult<Option<EngineCheck>>> {
        self.check_for_updates()
    }
    fn quit_and_install(&self, is_silent: bool, is_force_run_after: bool) {
        self.calls.lock().unwrap().push(format!("quit {is_silent} {is_force_run_after}"));
    }
    fn close_connections(&self) -> BoxFuture<'static, Result<(), String>> {
        self.calls.lock().unwrap().push("close".to_string());
        async { Ok(()) }.boxed()
    }
}

static NEXT_DOWNLOAD: AtomicU64 = AtomicU64::new(1);

/// The feed offers `version` (newer than 0.1.0) on the next checks.
fn feed_offers(engine: &FakeEngine, version: Option<&'static str>, download: Option<EngineDownload>) {
    *engine.answer.lock().unwrap() = Arc::new(move |engine| {
        engine.emit_version(version);
        let check = EngineCheck { is_update_available: version.is_some(), download: download.clone() };
        async move { Ok(Some(check)) }.boxed()
    });
}

/// A download the test settles, with the cancellation token electron-updater hands out for it.
struct PendingDownload {
    download: EngineDownload,
    settle: Arc<Mutex<Option<tokio::sync::oneshot::Sender<Result<(), String>>>>>,
    cancels: Arc<AtomicUsize>,
}

impl PendingDownload {
    fn new() -> Self {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let settle = Arc::new(Mutex::new(Some(sender)));
        let cancels = Arc::new(AtomicUsize::new(0));
        let (cancelled, token) = (cancels.clone(), settle.clone());
        let download = EngineDownload {
            id: NEXT_DOWNLOAD.fetch_add(1, Ordering::SeqCst),
            promise: async move { receiver.await.unwrap_or(Ok(())) }.boxed().shared(),
            cancel: Arc::new(move || {
                cancelled.fetch_add(1, Ordering::SeqCst);
                if let Some(sender) = token.lock().unwrap().take() {
                    let _ = sender.send(Err("cancelled".to_string()));
                }
            }),
        };
        Self { download, settle, cancels }
    }

    fn resolve(&self) {
        if let Some(sender) = self.settle.lock().unwrap().take() {
            let _ = sender.send(Ok(()));
        }
    }

    fn reject(&self, message: &str) {
        if let Some(sender) = self.settle.lock().unwrap().take() {
            let _ = sender.send(Err(message.to_string()));
        }
    }

    fn cancels(&self) -> usize {
        self.cancels.load(Ordering::SeqCst)
    }
}

/// Every check from now on starts a new download that fails at once.
fn downloads_fail(engine: &FakeEngine) {
    *engine.answer.lock().unwrap() = Arc::new(|engine| {
        engine.emit_version(Some("0.2.0"));
        let download = EngineDownload {
            id: NEXT_DOWNLOAD.fetch_add(1, Ordering::SeqCst),
            promise: async { Err("net::ERR_QUIC_PROTOCOL_ERROR".to_string()) }.boxed().shared(),
            cancel: Arc::new(|| ()),
        };
        async move { Ok(Some(EngineCheck { is_update_available: true, download: Some(download) })) }.boxed()
    });
}

struct FakeSettings {
    auto_update: AtomicBool,
    pending: Mutex<Option<String>>,
}

impl UpdaterSettings for FakeSettings {
    fn auto_update_launcher(&self) -> bool {
        self.auto_update.load(Ordering::SeqCst)
    }
    fn pending_update_version(&self) -> Option<String> {
        self.pending.lock().unwrap().clone()
    }
    fn clear_pending_update_version(&self) -> BoxFuture<'static, MainResult<()>> {
        *self.pending.lock().unwrap() = None;
        async { Ok(()) }.boxed()
    }
}

/// Settings with auto updates `auto_update` and `pending` downloaded (pendingUpdateVersion).
fn settings_with(auto_update: bool, pending: Option<&str>) -> Arc<FakeSettings> {
    Arc::new(FakeSettings { auto_update: AtomicBool::new(auto_update), pending: Mutex::new(pending.map(str::to_string)) })
}

struct Rig {
    engine: Arc<FakeEngine>,
    updater: AppUpdater,
    failed: Arc<AtomicUsize>,
    lines: Arc<Mutex<Vec<String>>>,
}

/// `new AppUpdater(settings, stateDir)` on a launcher of version 0.1.0; `engine`: the autoUpdater it wraps.
fn rig_on(engine: Arc<FakeEngine>, settings: Arc<FakeSettings>, state_dir: &str) -> Rig {
    let failed = Arc::new(AtomicUsize::new(0));
    let lines = Arc::new(Mutex::new(Vec::new()));
    let line = |level: &'static str| -> Arc<dyn Fn(&str) + Send + Sync> {
        let lines = lines.clone();
        Arc::new(move |m: &str| lines.lock().unwrap().push(format!("{level} {m}")))
    };
    let started = tokio::time::Instant::now();
    let failed_event = failed.clone();
    let env = UpdaterEnv {
        platform: if cfg!(windows) { "win32" } else if cfg!(target_os = "macos") { "darwin" } else { "linux" }.to_string(),
        is_packaged: true,
        version: "0.1.0".to_string(),
        exec_path: std::env::current_exe().unwrap().to_string_lossy().into_owned(),
        state_dir: state_dir.to_string(),
        temp_dir: std::env::temp_dir().to_string_lossy().into_owned(),
        updates_url: "https://example.test/updates".to_string(),
        updates_url_overridden: false,
        // (The tests' fake timers move Date.now too.)
        now: Arc::new(move || 1_700_000_000_000.0 + started.elapsed().as_millis() as f64),
        log: UpdaterLog { debug: line("debug"), info: line("info"), warn: line("warn"), error: line("error") },
        failed_event: Arc::new(move || {
            failed_event.fetch_add(1, Ordering::SeqCst);
        }),
    };
    let updater = AppUpdater::new(engine.clone(), settings, env);
    *engine.updater.lock().unwrap() = Some(updater.clone());
    Rig { engine, updater, failed, lines }
}

fn rig() -> Rig {
    rig_on(FakeEngine::new(), settings_with(true, None), "/nonexistent/app-updater-test")
}

impl Rig {
    fn failed(&self) -> usize {
        self.failed.load(Ordering::SeqCst)
    }

    fn progress(&self, percent: f64) {
        let total = 145_000_000.0;
        self.updater.on_download_progress(&ProgressInfo { percent, total, transferred: (total * percent) / 100.0 });
    }
}

async fn flush() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

/// `await vi.advanceTimersByTimeAsync(ms)`.
async fn advance(ms: f64) {
    flush().await;
    tokio::time::sleep(Duration::from_millis(ms as u64)).await;
    flush().await;
}

// describe("AppUpdater")

#[cfg(windows)]
#[tokio::test(start_paused = true)]
async fn tells_the_windows_installer_the_folder_it_runs_from_bug_report_359() {
    let _rig = rig();
    let exec_path = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    assert_eq!(std::env::var(UPDATE_DIR_ENV).unwrap(), node_path::dirname(&exec_path));
}

#[tokio::test(start_paused = true)]
async fn lets_dolphin_start_while_no_newer_launcher_is_out() {
    let rig = rig();
    feed_offers(&rig.engine, None, None);
    assert_eq!(rig.updater.assert_up_to_date().await, Ok(()));
    assert_eq!(rig.engine.count("check"), 1);
}

#[tokio::test(start_paused = true)]
async fn stops_dolphin_while_a_newer_launcher_is_out_checking_again_first() {
    let rig = rig();
    feed_offers(&rig.engine, Some("0.2.0"), None);
    let err = rig.updater.assert_up_to_date().await.unwrap_err();
    assert_eq!(err, LauncherUpdateRequiredError { version: "0.2.0".to_string() });
    assert_eq!(err.message(), "Version 0.2.0 of the launcher is out. Update before starting Dolphin.");
    assert_eq!(rig.updater.required_update().await.as_deref(), Some("0.2.0"));
    // The check a moment ago is recent enough.
    assert_eq!(rig.engine.count("check"), 1);
}

#[tokio::test(start_paused = true)]
async fn finds_a_release_from_a_launcher_left_open_with_its_periodic_checks() {
    let rig = rig();
    feed_offers(&rig.engine, None, None);
    rig.updater.check_for_updates(false).await.unwrap();
    rig.updater.start_periodic_checks();
    assert_eq!(rig.updater.required_update().await, None);

    feed_offers(&rig.engine, Some("0.2.0"), None);
    advance(UPDATE_CHECK_INTERVAL_MS).await;
    assert_eq!(rig.engine.count("check"), 2);
    assert_eq!(rig.updater.required_update().await.as_deref(), Some("0.2.0"));
    rig.updater.stop();
}

#[tokio::test(start_paused = true)]
async fn checks_by_itself_soon_after_the_start_when_the_page_made_no_check() {
    // 0.2.56's page threw before it mounted, so it never made the start's check: the window stayed
    // black and the release that fixed it was found only by a launcher left open 5 minutes.
    let rig = rig();
    feed_offers(&rig.engine, Some("0.2.0"), None);
    rig.updater.start_periodic_checks();
    advance(START_CHECK_FALLBACK_MS - 1000.0).await;
    assert_eq!(rig.engine.count("check"), 0);
    advance(1000.0).await;
    assert_eq!(rig.engine.count("check"), 1);
    assert_eq!(rig.updater.required_update().await.as_deref(), Some("0.2.0"));
    assert!(rig.lines.lock().unwrap().iter().any(|l| l.starts_with("warn No launcher update check in the 30 s")));
    // The periodic checks keep their interval from the start.
    advance(UPDATE_CHECK_INTERVAL_MS - START_CHECK_FALLBACK_MS - 1000.0).await;
    assert_eq!(rig.engine.count("check"), 1);
    advance(1000.0).await;
    assert_eq!(rig.engine.count("check"), 2);
    rig.updater.stop();
}

#[tokio::test(start_paused = true)]
async fn leaves_the_start_check_to_the_page_when_it_made_one() {
    let rig = rig();
    feed_offers(&rig.engine, None, None);
    rig.updater.start_periodic_checks();
    rig.updater.check_for_updates(true).await.unwrap();
    advance(START_CHECK_FALLBACK_MS).await;
    assert_eq!(rig.engine.count("check"), 1);
    assert!(!rig.lines.lock().unwrap().iter().any(|l| l.contains("No launcher update check")));
    rig.updater.stop();
}

#[tokio::test(start_paused = true)]
async fn does_not_hold_dolphin_back_when_the_check_does_not_answer_offline() {
    let rig = rig();
    *rig.engine.answer.lock().unwrap() = Arc::new(|_| futures::future::pending().boxed());
    let updater = rig.updater.clone();
    let start = tokio::spawn(async move { updater.assert_up_to_date().await });
    advance(5000.0).await;
    assert!(start.is_finished());
    assert_eq!(start.await.unwrap(), Ok(()));
}

#[tokio::test(start_paused = true)]
async fn does_not_hold_dolphin_back_when_the_check_fails() {
    let rig = rig();
    *rig.engine.answer.lock().unwrap() = Arc::new(|_| async { Err(MainError::new("net::ERR_INTERNET_DISCONNECTED")) }.boxed());
    assert_eq!(rig.updater.assert_up_to_date().await, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn tries_a_failed_download_again_before_telling_the_renderer_it_failed() {
    let rig = rig();
    downloads_fail(&rig.engine);
    rig.updater.check_for_updates(false).await.unwrap();
    for delay in DOWNLOAD_RETRY_DELAYS_MS {
        advance(delay - 1.0).await;
        assert_eq!(rig.failed(), 0);
        advance(1.0).await;
    }
    advance(0.0).await;
    assert_eq!(rig.engine.count("check"), 1 + DOWNLOAD_RETRY_DELAYS_MS.len());
    assert_eq!(rig.failed(), 1);
    assert_eq!(
        rig.lines.lock().unwrap().iter().filter(|l| l.contains("download failed")).cloned().collect::<Vec<_>>(),
        vec![
            "warn Launcher update download failed (net::ERR_QUIC_PROTOCOL_ERROR): trying again in 5 s",
            "warn Launcher update download failed (net::ERR_QUIC_PROTOCOL_ERROR): trying again in 30 s",
            "warn Launcher update download failed (net::ERR_QUIC_PROTOCOL_ERROR): trying again in 120 s",
            "error Launcher update download failed 4 times in a row (net::ERR_QUIC_PROTOCOL_ERROR)",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn does_not_tell_the_renderer_when_a_download_tried_again_succeeds() {
    let rig = rig();
    downloads_fail(&rig.engine);
    rig.updater.check_for_updates(false).await.unwrap();
    let done = EngineDownload { id: NEXT_DOWNLOAD.fetch_add(1, Ordering::SeqCst), promise: async { Ok(()) }.boxed().shared(), cancel: Arc::new(|| ()) };
    feed_offers(&rig.engine, Some("0.2.0"), Some(done));
    advance(DOWNLOAD_RETRY_DELAYS_MS[0]).await;
    assert_eq!(rig.engine.count("check"), 2);
    advance(10.0 * 60.0 * 1000.0).await;
    assert_eq!(rig.failed(), 0);
}

#[tokio::test(start_paused = true)]
async fn starts_a_stalled_download_again_bug_report_119() {
    let rig = rig();
    let first = PendingDownload::new();
    feed_offers(&rig.engine, Some("0.2.0"), Some(first.download.clone()));
    rig.updater.check_for_updates(false).await.unwrap();
    rig.progress(10.0);
    advance(DOWNLOAD_STALL_MS - 1000.0).await;
    rig.progress(11.0);
    advance(DOWNLOAD_STALL_MS - 1000.0).await;
    assert_eq!(first.cancels(), 0);

    let second = PendingDownload::new();
    feed_offers(&rig.engine, Some("0.2.0"), Some(second.download.clone()));
    advance(1000.0).await;
    assert_eq!(first.cancels(), 1);
    advance(DOWNLOAD_RETRY_DELAYS_MS[0]).await;
    assert_eq!(rig.engine.count("check"), 2);
    assert_eq!(rig.failed(), 0);
    second.resolve();
    let lines = rig.lines.lock().unwrap().clone();
    assert_eq!(
        lines,
        vec![
            "warn Launcher update 0.2.0 downloading (145000000 bytes)",
            "warn Launcher update download received nothing for 60 s at 11%: starting it again",
            "warn Launcher update download failed (stalled): trying again in 5 s",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn starts_a_crawling_download_again_on_new_connections_bug_report_385() {
    let rig = rig();
    let first = PendingDownload::new();
    feed_offers(&rig.engine, Some("0.2.0"), Some(first.download.clone()));
    rig.updater.check_for_updates(false).await.unwrap();
    // Some data every 10 s (so the stall check never fires), 0.5% (725 KB) a minute: the bar stays at 0%.
    rig.progress(0.1);
    for i in 1..6 {
        advance(10_000.0).await;
        rig.progress(0.1 + i as f64 * 0.08);
        assert_eq!(first.cancels(), 0);
    }
    let second = PendingDownload::new();
    feed_offers(&rig.engine, Some("0.2.0"), Some(second.download.clone()));
    advance(10_000.0).await;
    rig.progress(0.6);
    assert_eq!(first.cancels(), 1);
    advance(DOWNLOAD_RETRY_DELAYS_MS[0]).await;
    // (The session named "electron-updater" is the engine's own: its connections are closed, once, before the check.)
    assert_eq!(*rig.engine.calls.lock().unwrap(), ["check", "close", "check"]);
    assert_eq!(rig.failed(), 0);
    second.resolve();
    assert_eq!(rig.lines.lock().unwrap()[1], "warn Launcher update download received 708 KB in 60 s at 0%: starting it again");
}

#[tokio::test(start_paused = true)]
async fn lets_a_slow_download_that_keeps_going_finish() {
    let rig = rig();
    let download = PendingDownload::new();
    feed_offers(&rig.engine, Some("0.2.0"), Some(download.download.clone()));
    rig.updater.check_for_updates(false).await.unwrap();
    // 1% (1.45 MB) a minute, over the minimum.
    assert!(145_000_000.0 / 100.0 > DOWNLOAD_MIN_BYTES_PER_STALL_WINDOW);
    let mut second = 0;
    while second <= 10 * 60 {
        rig.progress(second as f64 / 60.0);
        advance(5000.0).await;
        second += 5;
    }
    assert_eq!(download.cancels(), 0);
    download.resolve();
}

#[tokio::test(start_paused = true)]
async fn does_not_cancel_a_download_once_all_of_it_has_arrived_macos_then_installs_it_with_no_progress() {
    let rig = rig();
    let download = PendingDownload::new();
    feed_offers(&rig.engine, Some("0.2.0"), Some(download.download.clone()));
    rig.updater.check_for_updates(false).await.unwrap();
    rig.progress(100.0);
    advance(DOWNLOAD_STALL_MS * 3.0).await;
    assert_eq!(download.cancels(), 0);
    download.resolve();
}

#[tokio::test(start_paused = true)]
async fn handles_a_download_once_when_another_check_joins_it() {
    let rig = rig();
    let download = PendingDownload::new();
    // electron-updater hands a check made during a download the same promise (a new, unused token).
    feed_offers(&rig.engine, Some("0.2.0"), Some(download.download.clone()));
    rig.updater.check_for_updates(false).await.unwrap();
    feed_offers(&rig.engine, Some("0.2.0"), Some(EngineDownload { cancel: Arc::new(|| ()), ..download.download.clone() }));
    rig.updater.check_for_updates(false).await.unwrap();
    downloads_fail(&rig.engine);
    download.reject("net::ERR_QUIC_PROTOCOL_ERROR");
    advance(DOWNLOAD_RETRY_DELAYS_MS[0]).await;
    // One retry, not one per check.
    assert_eq!(rig.engine.count("check"), 3);
    rig.updater.stop();
}

// describe("AppUpdater installing a downloaded update by itself")

#[tokio::test(start_paused = true)]
async fn installs_and_restarts_as_soon_as_it_is_downloaded_while_nothing_runs() {
    let rig = rig_on(FakeEngine::new(), settings_with(true, Some("0.2.0")), "/nonexistent/app-updater-test");
    rig.updater.install_when_idle("0.2.0");
    // Not silent, and the new launcher starts after (the same as Install update).
    assert_eq!(*rig.engine.calls.lock().unwrap(), ["quit false true"]);
}

#[tokio::test(start_paused = true)]
async fn waits_for_dolphin_or_an_install_to_finish_first() {
    let rig = rig_on(FakeEngine::new(), settings_with(true, Some("0.2.0")), "/nonexistent/app-updater-test");
    let busy = Arc::new(AtomicBool::new(true));
    let is_busy = busy.clone();
    rig.updater.set_busy_check(move || is_busy.load(Ordering::SeqCst));
    rig.updater.install_when_idle("0.2.0");
    advance(INSTALL_IDLE_POLL_MS * 3.0).await;
    assert_eq!(rig.engine.count("quit"), 0);

    busy.store(false, Ordering::SeqCst);
    advance(INSTALL_IDLE_POLL_MS).await;
    assert_eq!(rig.engine.count("quit"), 1);
}

#[tokio::test(start_paused = true)]
async fn installs_once_however_often_the_download_is_found_again() {
    let rig = rig_on(FakeEngine::new(), settings_with(true, Some("0.2.0")), "/nonexistent/app-updater-test");
    let busy = Arc::new(AtomicBool::new(true));
    let is_busy = busy.clone();
    rig.updater.set_busy_check(move || is_busy.load(Ordering::SeqCst));
    // The periodic checks find the same download each time (update-downloaded again).
    rig.updater.install_when_idle("0.2.0");
    rig.updater.install_when_idle("0.2.0");
    busy.store(false, Ordering::SeqCst);
    rig.updater.install_when_idle("0.2.0");
    advance(INSTALL_IDLE_POLL_MS * 2.0).await;
    rig.updater.install_when_idle("0.2.0");
    assert_eq!(rig.engine.count("quit"), 1);
}

#[tokio::test(start_paused = true)]
async fn leaves_it_to_install_update_while_auto_updates_are_off() {
    let rig = rig_on(FakeEngine::new(), settings_with(false, Some("0.2.0")), "/nonexistent/app-updater-test");
    rig.updater.install_when_idle("0.2.0");
    advance(INSTALL_IDLE_POLL_MS * 2.0).await;
    assert_eq!(rig.engine.count("quit"), 0);
}

#[tokio::test(start_paused = true)]
async fn stops_waiting_when_auto_updates_are_turned_off_meanwhile() {
    let settings = settings_with(true, Some("0.2.0"));
    let rig = rig_on(FakeEngine::new(), settings.clone(), "/nonexistent/app-updater-test");
    let busy = Arc::new(AtomicBool::new(true));
    let is_busy = busy.clone();
    rig.updater.set_busy_check(move || is_busy.load(Ordering::SeqCst));
    rig.updater.install_when_idle("0.2.0");
    settings.auto_update.store(false, Ordering::SeqCst);
    busy.store(false, Ordering::SeqCst);
    advance(INSTALL_IDLE_POLL_MS * 2.0).await;
    assert_eq!(rig.engine.count("quit"), 0);
}

#[tokio::test(start_paused = true)]
async fn does_not_install_a_version_by_itself_again_after_it_failed_to_install() {
    let state_dir = common::Scratch::new("app-updater-state-");
    let dir = state_dir.0.to_string_lossy().into_owned();
    let mark = state_dir.0.join(INSTALL_STARTED_FILE);
    // The installer of 0.2.0 was started (electron-updater's install), and the next start is on 0.1.0:
    // that install failed.
    let settings = settings_with(true, Some("0.2.0"));
    let engine = FakeEngine::new();
    rig_on(engine.clone(), settings.clone(), &dir).updater.mark_install_started();
    assert_eq!(std::fs::read_to_string(&mark).unwrap(), "0.2.0");
    let rig = rig_on(engine, settings.clone(), &dir);
    rig.updater.verify_pending_update().await.unwrap();
    assert!(!mark.exists());
    assert_eq!(rig.updater.get_update_state(), Some(UpdateState { status: UpdateStatus::Failed, version: "0.2.0".to_string() }));

    // The start's check finds the same download: no restart (it could fail at every start).
    *settings.pending.lock().unwrap() = Some("0.2.0".to_string());
    rig.updater.install_when_idle("0.2.0");
    assert_eq!(rig.engine.count("quit"), 0);
    // A newer one is installed by itself.
    rig.updater.install_when_idle("0.3.0");
    assert_eq!(rig.engine.count("quit"), 1);
}

#[tokio::test(start_paused = true)]
async fn does_not_take_a_launcher_closed_before_installing_for_a_failed_install_bug_report_434() {
    let state_dir = common::Scratch::new("app-updater-state-");
    // 0.2.0 downloaded (pendingUpdateVersion), then the launcher was closed and opened again on 0.1.0
    // without any install started.
    let settings = settings_with(false, Some("0.2.0"));
    let rig = rig_on(FakeEngine::new(), settings.clone(), &state_dir.0.to_string_lossy());
    rig.updater.verify_pending_update().await.unwrap();
    assert_eq!(rig.updater.get_update_state(), None);
    assert_eq!(*settings.pending.lock().unwrap(), None);

    // The start's check finds the download again: installed by itself as usual.
    settings.auto_update.store(true, Ordering::SeqCst);
    *settings.pending.lock().unwrap() = Some("0.2.0".to_string());
    rig.updater.install_when_idle("0.2.0");
    assert_eq!(rig.engine.count("quit"), 1);
}

#[tokio::test(start_paused = true)]
async fn marks_the_install_on_quit_too_and_clears_the_mark_once_the_new_version_runs() {
    let state_dir = common::Scratch::new("app-updater-state-");
    let dir = state_dir.0.to_string_lossy().into_owned();
    let mark = state_dir.0.join(INSTALL_STARTED_FILE);
    let settings = settings_with(true, Some("0.2.0"));
    let engine = FakeEngine::new();
    // electron-updater's quit handler: install(true, false).
    rig_on(engine.clone(), settings.clone(), &dir).updater.mark_install_started();
    assert_eq!(std::fs::read_to_string(&mark).unwrap(), "0.2.0");

    // The next start runs the new version.
    *settings.pending.lock().unwrap() = Some("0.1.0".to_string());
    let rig = rig_on(engine, settings, &dir);
    rig.updater.verify_pending_update().await.unwrap();
    assert_eq!(rig.updater.get_update_state(), Some(UpdateState { status: UpdateStatus::Succeeded, version: "0.1.0".to_string() }));
    assert!(!mark.exists());
}

// describe("describeInstallerLog")

#[test]
fn gives_the_installers_log_of_the_update_bug_report_280() {
    let dir = common::Scratch::new("installer-log-");
    assert_eq!(installer_log_file(), "Brawl Online update.log");
    dir.write(
        &installer_log_file(),
        b"2026-11-11 11:22:16.120 installer 0.1.138: started\r\n2026-11-11 11:22:30.500 installer 0.1.138: the old version's uninstaller exited with 2\r\n",
    );
    let folder = dir.0.to_string_lossy().into_owned();
    let text = describe_installer_log(&folder);
    assert!(text.contains(&format!("The installer's log ({}, written ", node_path::join(&[&folder, &installer_log_file()]))), "{text}");
    let at = text.find("started\r\n").expect("the first line");
    assert!(text[at..].ends_with("exited with 2"));
}

#[test]
fn keeps_the_end_of_a_long_log() {
    let dir = common::Scratch::new("installer-log-");
    dir.write(&installer_log_file(), format!("{}the end", "x".repeat(20000)).as_bytes());
    let text = describe_installer_log(&dir.0.to_string_lossy());
    assert!(text.ends_with("the end"));
    assert!(text.encode_utf16().count() < 8200);
}

#[test]
fn says_so_when_the_installer_left_none() {
    let dir = common::Scratch::new("installer-log-");
    assert!(describe_installer_log(&dir.0.to_string_lossy()).starts_with("The installer left no log"));
}

// What the constructor sets electron-updater up with.

#[tokio::test(start_paused = true)]
async fn the_engine_is_set_up_as_the_launcher_needs() {
    let rig = rig();
    let config = rig.engine.config.lock().unwrap().clone().unwrap();
    let mac_download_only = cfg!(target_os = "macos") && rig.updater.mode() == ppo_common::launcher_update::LauncherUpdateMode::Download;
    assert_eq!(
        config,
        EngineConfig {
            auto_install_on_app_quit: !mac_download_only,
            auto_download: !mac_download_only,
            disable_web_installer: true,
            disable_differential_download: true,
            feed_url: "https://example.test/updates".to_string(),
            force_dev_update_config: false,
        }
    );
}
