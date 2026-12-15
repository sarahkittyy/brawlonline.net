//! setup.ts: Brawlback crossplay's endpoints (Settings > Add-ons' card), the stored session, and the
//! links to the rest of the launcher: our own Unranked search (the social link's `queue`), the
//! netplay game that closes for a Brawlback match, the Settings disc.
//!
//! What setup.ts took from the Dolphin manager, the settings manager and the social client is taken
//! here as the calls it made of them: the `BrawlbackDolphin`, `BrawlbackSettings` and `BrawlbackSocial`
//! traits, each method with the TypeScript call it stands for (PORT_NOTES.md "Needs from others"). The
//! settings manager and the social client of `ppo-settings` and `ppo-social` implement theirs here.
//! Electron's parts are fields of [`BrawlbackSetup`]: `app.getPath("userData")`, `app.isPackaged`,
//! `app.whenReady()`, `safeStorage`, `shell.openExternal`, `process.env`, `process.platform`; the
//! hand-over window's `BrowserWindow`s are `transition_window::HandOverWindows`. `app.on("will-quit")`
//! is [`BrawlbackHandle::quit`], which the app calls.

use crate::auth::{OpenUrl, SignInError};
use crate::brawlback::{our_search_of, this_arch, Brawlback, BrawlbackError, BrawlbackOptions, IniSections};
use crate::install::BrawlbackRelease;
use crate::ipc::*;
use crate::jsv;
use crate::qt_geometry::{our_game_geometry, qt_geometry_rect};
use crate::server_api::{account_from, BrawlbackSession};
use crate::transition_window::{HandOverWindows, TransitionOptions, TransitionWindow};
use crate::types::{BrawlbackAccount, BrawlbackLatency};
use crate::BoxFuture;
use ppo_accounts::session_store::{Cipher, SessionStore};
use ppo_common::js;
use ppo_common::js_payload;
use ppo_common::node_path::join;
use ppo_common::test_mode::read_test_mode;
use ppo_core::Scope;
use ppo_dolphin_install::error::InstallResult;
use ppo_dolphin_install::fetch::{Fetch, NodeFetch, Request, Response, WithLocalFiles};
use ppo_ipc::{Events, IpcError, Registry, Success};
use ppo_settings::js_json;
use ppo_settings::js_value::JsValue;
use ppo_settings::{SettingUpdate, SettingsSchema};
use ppo_social::types::QueueState;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const LOG: Scope = Scope::new("dolphin/brawlback");

pub const BRAWLBACK_FOLDER: &str = "brawlback";
const SESSION_KEY: &str = "brawlback";
const FIRST_START_MS: u64 = 5 * 1000;
/// How often a newer Brawlback release is looked for.
const UPDATE_EVERY_MS: u64 = 6 * 60 * 60 * 1000;

/// What setup.ts calls of the Dolphin manager.
pub trait BrawlbackDolphin: Send + Sync {
    /// `dolphinManager.netplayFolder()`
    fn netplay_folder(&self) -> String;
    /// `dolphinManager.netplayUserFolder()`
    fn netplay_user_folder(&self) -> String;
    /// `dolphinManager.plainSdCardImage()`
    fn plain_sd_card_image(&self) -> Option<String>;
    /// `dolphinManager.closeNetplayForBrawlback(patientMs)`; its error as `String(err)`.
    fn close_netplay_for_brawlback(&self, patient_ms: Option<u64>) -> BoxFuture<'static, Result<(), String>>;
    /// `dolphinManager.isNetplayRunning()`
    fn is_netplay_running(&self) -> bool;
    /// `dolphinManager.runningOtherGame() != null`
    fn running_other_game(&self) -> bool;
    /// `dolphinManager.setBrawlbackMatch(inMatch)`
    fn set_brawlback_match(&self, in_match: Arc<dyn Fn() -> bool + Send + Sync>);
    /// `dolphinManager.events.subscribe(...)`, for the `CLOSED` events of the `NETPLAY` Dolphin: the
    /// listener is called when the manager sends one (it clears its instance right after).
    fn on_netplay_closed(&self, listener: Arc<dyn Fn() + Send + Sync>);
}

/// What setup.ts calls of the settings manager.
pub trait BrawlbackSettings: Send + Sync {
    /// `settingsManager.get().settings`
    fn settings(&self) -> SettingsSchema;
    /// `await settingsManager.updateSettings([{ key: "brawlbackCrossplay", value: true }])`; its error as its message.
    fn turn_crossplay_on(&self) -> BoxFuture<'static, Result<(), String>>;
    /// `settingsManager.onSettingChange(key, listener)`
    fn on_setting_change(&self, key: &str, listener: Arc<dyn Fn() + Send + Sync>);
}

impl BrawlbackSettings for ppo_settings::SettingsManager {
    fn settings(&self) -> SettingsSchema {
        self.get().settings
    }
    fn turn_crossplay_on(&self) -> BoxFuture<'static, Result<(), String>> {
        let saved = self.update_settings(vec![SettingUpdate { key: "brawlbackCrossplay".into(), value: Value::Bool(true) }]);
        Box::pin(async move { saved.await.map_err(|err| err.message) })
    }
    fn on_setting_change(&self, key: &str, listener: Arc<dyn Fn() + Send + Sync>) {
        // (setup.ts never takes its listeners off.)
        std::mem::forget(ppo_settings::SettingsManager::on_setting_change(self, key, move |_, _| listener()));
    }
}

/// What setup.ts calls of the social client: its state's `queue`.
pub trait BrawlbackSocial: Send + Sync {
    /// `socialClient.getState().queue`
    fn queue(&self) -> Option<QueueState>;
    /// `socialClient.onState((state) => ...)`, given `state.queue`.
    fn on_state(&self, listener: Arc<dyn Fn(Option<QueueState>) + Send + Sync>);
}

impl BrawlbackSocial for ppo_social::social_client::SocialClient {
    fn queue(&self) -> Option<QueueState> {
        self.get_state().queue.clone()
    }
    fn on_state(&self, listener: Arc<dyn Fn(Option<QueueState>) + Send + Sync>) {
        let _ = ppo_social::social_client::SocialClient::on_state(self, move |state| listener(state.queue.clone()));
    }
}

/// What `setupBrawlbackIpc` took, and what it read of Electron and the process.
pub struct BrawlbackSetup {
    pub dolphin: Arc<dyn BrawlbackDolphin>,
    pub settings: Arc<dyn BrawlbackSettings>,
    pub social: Arc<dyn BrawlbackSocial>,
    /// The hand-over window's windows (the app's `BrowserWindow`s).
    pub windows: Arc<dyn HandOverWindows>,
    /// `app.getPath("userData")`
    pub user_data: String,
    /// `app.isPackaged`
    pub is_packaged: bool,
    /// `app.whenReady()`
    pub when_ready: Arc<dyn Fn() -> BoxFuture<'static, ()> + Send + Sync>,
    /// `safeStorage` (`None`: no keychain; tokens are stored as they are).
    pub safe_storage: Option<Arc<dyn Cipher>>,
    /// `shell.openExternal(url)`
    pub open_external: OpenUrl,
    /// `process.env`
    pub env: Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    /// `process.platform`
    pub platform: String,
}

/// `fetch` with release zips from files (`withLocalFiles(fetch)`), for test set-ups.
struct LocalFiles(NodeFetch);

impl Fetch for LocalFiles {
    fn fetch<'a>(&'a self, request: Request<'a>) -> ppo_dolphin_install::BoxFuture<'a, InstallResult<Response>> {
        Box::pin(async move { WithLocalFiles(&self.0).fetch(request).await })
    }

    fn fetch_manual<'a>(&'a self, url: &'a str) -> ppo_dolphin_install::BoxFuture<'a, InstallResult<Response>> {
        Box::pin(async move { WithLocalFiles(&self.0).fetch_manual(url).await })
    }
}

struct HandleInner {
    dolphin: Arc<dyn BrawlbackDolphin>,
    settings: Arc<dyn BrawlbackSettings>,
    social: Arc<dyn BrawlbackSocial>,
    events: Events,
    transition: TransitionWindow,
    /// The options every store is made with; `root` and the callbacks are set per store.
    base: BrawlbackOptions,
    /// The netplay folder can move (Settings > Dolphin): one store per folder.
    store: Mutex<Option<Brawlback>>,
}

/// What `setupBrawlbackIpc` returns (`() => Brawlback`), and the app's `will-quit`.
#[derive(Clone)]
pub struct BrawlbackHandle {
    inner: Arc<HandleInner>,
}

impl BrawlbackHandle {
    fn is_pplus_running(&self) -> bool {
        self.inner.dolphin.is_netplay_running() && !self.inner.dolphin.running_other_game()
    }

    /// The store of the netplay folder now (`brawlback()`).
    pub fn brawlback(&self) -> Brawlback {
        let i = &self.inner;
        let root = join(&[&i.dolphin.netplay_folder(), BRAWLBACK_FOLDER]);
        let (store, made) = {
            let mut store = i.store.lock().unwrap();
            match store.as_ref() {
                Some(current) if current.files().root == root => (current.clone(), false),
                _ => {
                    if let Some(old) = store.take() {
                        old.dispose();
                    }
                    let mut options = i.base.clone();
                    options.root = root;
                    let dolphin = i.dolphin.clone();
                    options.netplay_user_folder = Arc::new(move || dolphin.netplay_user_folder());
                    let dolphin = i.dolphin.clone();
                    options.local_card = Arc::new(move || dolphin.plain_sd_card_image());
                    let settings = i.settings.clone();
                    options.iso_path = Arc::new(move || settings.settings().iso_path);
                    let settings = i.settings.clone();
                    options.enabled = Arc::new(move || settings.settings().brawlback_crossplay);
                    let settings = i.settings.clone();
                    options.save_replays = Arc::new(move || settings.settings().enable_netplay_replays);
                    let settings = i.settings.clone();
                    options.music = Some(Arc::new(move || settings.settings().enable_music));
                    let settings = i.settings.clone();
                    options.latency = Some(Arc::new(move || {
                        let s = settings.settings();
                        BrawlbackLatency { delay: s.brawlback_delay, buffer: s.brawlback_buffer, max_ping: s.brawlback_max_ping }
                    }));
                    let dolphin = i.dolphin.clone();
                    options.close_our_game = Arc::new(move |patient| dolphin.close_netplay_for_brawlback(patient.then_some(8000)));
                    // warn: main.log keeps warn and up in packaged builds; a match that did not start belongs in bug reports.
                    options.log = Arc::new(|message| LOG.warn(message));
                    let (transition, events) = (i.transition.clone(), i.events.clone());
                    options.on_change = Arc::new(move |state| {
                        // The hand-over window first: it is what the player sees while the game changes hands.
                        transition.follow(state.r#match.as_ref());
                        events.emit(BRAWLBACK_STATE, state);
                    });
                    let made = Brawlback::new(options);
                    *store = Some(made.clone());
                    (made, true)
                }
            }
        };
        if made {
            store.set_our_search(our_search_of(i.social.queue().as_ref(), self.is_pplus_running()));
        }
        store
    }

    /// The app's `will-quit`: the hand-over window closes, the store is disposed of.
    pub fn quit(&self) {
        self.inner.transition.close();
        let store = self.inner.store.lock().unwrap().clone();
        if let Some(store) = store {
            store.dispose();
        }
    }
}

/// The message of a thrown error (`err instanceof Error ? err.message : String(err)`).
fn message_of(err: &BrawlbackError) -> String {
    err.message()
}

fn ipc_error(err: BrawlbackError) -> IpcError {
    IpcError::new(err.message())
}


/// setup.ts.
pub fn setup(registry: &mut Registry, events: Events, deps: BrawlbackSetup) -> BrawlbackHandle {
    let BrawlbackSetup { dolphin, settings, social, windows, user_data, is_packaged, when_ready, safe_storage, open_external, env, platform } = deps;
    // (readTestMode throws only for a test mode that is on, and setup.ts threw with it.)
    let test = read_test_mode(&|k| env(k), is_packaged).map(|t| t.active).unwrap_or(true);
    let testing = test || !is_packaged;
    let read_env = |name: &str| -> Option<String> {
        if !testing {
            return None;
        }
        env(name).map(|v| js::trim(&v).to_owned()).filter(|v| !v.is_empty())
    };

    // The session: the token encrypted like the account sessions, the account's name beside it.
    let mock_keychain = test && platform == "darwin";
    let tokens = Arc::new(SessionStore::new(join(&[&user_data, "brawlback-session.json"]), if mock_keychain { None } else { safe_storage }));
    let account_file = join(&[&user_data, "brawlback-account.json"]);
    let tokens_loaded = Arc::new(AtomicBool::new(false));
    let load_session: crate::brawlback::LoadSession = {
        let (tokens, account_file) = (tokens.clone(), account_file.clone());
        Arc::new(move || {
            let (tokens, account_file, tokens_loaded, when_ready) = (tokens.clone(), account_file.clone(), tokens_loaded.clone(), when_ready.clone());
            Box::pin(async move {
                if !tokens_loaded.load(Ordering::SeqCst) {
                    when_ready().await;
                    tokens.load_sync();
                    tokens_loaded.store(true, Ordering::SeqCst);
                }
                let Some(token) = tokens.get(SESSION_KEY).await.filter(|t| !t.is_empty()) else { return Ok(None) };
                let account = match tokio::fs::read(&account_file).await {
                    Ok(bytes) => js_json::parse(&String::from_utf8_lossy(&bytes)).ok().and_then(|value| account_from(&value).ok()),
                    Err(_) => None,
                };
                let account = account.unwrap_or_else(|| BrawlbackAccount { id: String::new(), username: String::new(), display_name: String::new(), avatar_url: None });
                Ok(Some(BrawlbackSession { token, account }))
            })
        })
    };
    let save_session: crate::brawlback::SaveSession = {
        let (tokens, account_file) = (tokens.clone(), account_file.clone());
        Arc::new(move |session: Option<BrawlbackSession>| {
            let (tokens, account_file) = (tokens.clone(), account_file.clone());
            Box::pin(async move {
                let Some(session) = session else {
                    tokens.delete(SESSION_KEY).await?;
                    return match tokio::fs::remove_file(&account_file).await {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                            Err(ppo_dolphin_install::error::InstallError::io(&e, "rm", &account_file).message)
                        }
                        _ => Ok(()),
                    };
                };
                tokens.set(SESSION_KEY, &session.token).await?;
                let a = &session.account;
                let mut text = format!("{{\"id\":{},\"username\":{},\"display_name\":{}", js::json_string(&a.id), js::json_string(&a.username), js::json_string(&a.display_name));
                if let Some(avatar) = a.avatar_url.as_ref().filter(|url| !url.is_empty()) {
                    text.push_str(&format!(",\"avatar_url\":{}", js::json_string(avatar)));
                }
                text.push('}');
                tokio::fs::write(&account_file, text).await.map_err(|e| ppo_dolphin_install::error::InstallError::io(&e, "open", &account_file).message)
            })
        })
    };

    // Test set-ups (staging, e2e): a Brawlback stand-in on this computer, its numbered test players,
    // release zips from files, and Dolphin's window placed and silent.
    let server_url = read_env("PPO_BRAWLBACK_SERVER");
    let test_player = read_env("PPO_BRAWLBACK_TEST_PLAYER").map_or(f64::NAN, |v| js::string_to_number(&v));
    let test_name = read_env("PPO_BRAWLBACK_TEST_NAME");
    let local_release = read_env("PPO_BRAWLBACK_ZIP").map(|zip| BrawlbackRelease {
        version: read_env("PPO_BRAWLBACK_ZIP_VERSION").unwrap_or_else(|| "local".into()),
        url: file_url(&zip),
        size: 0.0,
    });
    let pplus_zip = read_env("PPO_BRAWLBACK_PPLUS_ZIP");
    let mut dolphin_args: Vec<String> = Vec::new();
    match js_json::parse(read_env("PPO_BRAWLBACK_DOLPHIN_ARGS").as_deref().unwrap_or("[]")) {
        Ok(JsValue::Array(items)) => {
            if items.iter().all(|arg| matches!(arg, JsValue::String(_))) {
                dolphin_args = items.iter().map(jsv::js_string).collect();
            }
        }
        Ok(_) => {}
        Err(_) => LOG.warn("PPO_BRAWLBACK_DOLPHIN_ARGS is not a JSON array of strings"),
    }
    // Dolphin.ini settings for Brawlback's Dolphin, over everything else (staging: no sound; its
    // Dolphin does not take them as arguments the way ours does).
    let mut dolphin_ini: Option<IniSections> = None;
    match js_json::parse(read_env("PPO_BRAWLBACK_DOLPHIN_INI").as_deref().unwrap_or("null")) {
        Ok(parsed @ JsValue::Object(_)) => {
            let mut sections: IniSections = Vec::new();
            for (section, values) in entries(&parsed) {
                if matches!(values, JsValue::Object(_) | JsValue::Array(_)) {
                    sections.push((section, entries(&values).into_iter().map(|(key, value)| (key, jsv::js_string(&value))).collect()));
                }
            }
            dolphin_ini = Some(sections);
        }
        Ok(_) => {}
        Err(_) => LOG.warn("PPO_BRAWLBACK_DOLPHIN_INI is not a JSON object of sections"),
    }
    if let Some(url) = &server_url {
        LOG.warn(format!("Brawlback's server is {url} (PPO_BRAWLBACK_SERVER)"));
    }

    let transition = {
        let (settings, dolphin) = (settings.clone(), dolphin.clone());
        TransitionWindow::new(
            windows,
            TransitionOptions {
                theme_color: Arc::new(move || settings.settings().theme_color),
                near: Arc::new(move || {
                    // The middle of our game's window as our Dolphin last saved it (qt_geometry.ts).
                    let config = join(&[&dolphin.netplay_user_folder(), "Config"]);
                    let read = |name: &str| std::fs::read(join(&[&config, name])).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
                    let raw = our_game_geometry(&read("Qt.ini"), &read("Dolphin.ini"))?;
                    let rect = qt_geometry_rect(&raw)?;
                    Some((js::math_round(rect.x as f64 + rect.width as f64 / 2.0), js::math_round(rect.y as f64 + rect.height as f64 / 2.0)))
                }),
                log: Arc::new(|message| LOG.warn(message)),
            },
        )
    };

    let app_version = ppo_common::constants::app_version();
    let mut base = BrawlbackOptions::new("", Arc::new(|_: &str| {}), Arc::new(|_| {}));
    // The x64 launcher under Rosetta or on an ARM PC still runs x64 programs.
    base.arch = Some(this_arch().into());
    base.server_url = server_url;
    base.launcher_version = Some(app_version.into());
    base.user_agent = Some(format!("{}-launcher/{app_version}", ppo_common::product::PRODUCT_SLUG));
    if testing {
        base.fetch = Some(Arc::new(LocalFiles(NodeFetch)));
    }
    base.open_url = open_external;
    base.load_session = load_session;
    base.save_session = save_session;
    if js::is_integer(test_player) && test_player > 0.0 {
        base.test_player = Some(test_player);
        base.test_name = test_name;
    }
    base.release = local_release;
    base.pplus_zip_url = pplus_zip.map(|zip| file_url(&zip));
    base.dolphin_args = dolphin_args;
    base.dolphin_ini = dolphin_ini;

    let handle = BrawlbackHandle { inner: Arc::new(HandleInner { dolphin: dolphin.clone(), settings: settings.clone(), social: social.clone(), events, transition, base, store: Mutex::new(None) }) };

    let h = handle.clone();
    dolphin.set_brawlback_match(Arc::new(move || h.inner.store.lock().unwrap().as_ref().is_some_and(|s| s.in_match())));
    let h = handle.clone();
    social.on_state(Arc::new(move |queue| {
        let pplus = h.is_pplus_running();
        h.brawlback().set_our_search(our_search_of(queue.as_ref(), pplus));
    }));
    // A closed game searches nothing, whatever the social link last said.
    let h = handle.clone();
    dolphin.on_netplay_closed(Arc::new(move || {
        // The manager clears its instance right after it sends the event (`setImmediate`).
        let h = h.clone();
        tokio::spawn(async move {
            tokio::task::yield_now().await;
            let pplus = h.is_pplus_running();
            h.brawlback().set_our_search(our_search_of(h.inner.social.queue().as_ref(), pplus));
        });
    }));
    let h = handle.clone();
    settings.on_setting_change("isoPath", Arc::new(move || h.brawlback().disc_changed()));
    let h = handle.clone();
    settings.on_setting_change("brawlbackCrossplay", Arc::new(move || h.brawlback().enabled_changed()));

    let h = handle.clone();
    registry.handle_wire(BRAWLBACK_GET_STATE, move |raw: Value| {
        let h = h.clone();
        async move {
            h.brawlback().load().await;
            js_payload::hashed(&js_payload::of(&raw), h.brawlback().state())
        }
    });
    let h = handle.clone();
    registry.handle_wire(BRAWLBACK_CONNECT, move |raw: Value| {
        let h = h.clone();
        async move {
            let payload = js_payload::of(&raw);
            // `async ({ mode })` then `connect(mode)`: an undefined mode is the default, "sign-in".
            let mode = match js_payload::destructure(&payload, "mode")? {
                ppo_common::js_value::JsValue::Undefined => "sign-in".to_string(),
                other => js_payload::string_of(&other),
            };
            let connected: Result<(), BrawlbackError> = async {
                h.brawlback().connect(&mode).await?;
                // A newly connected account searches Brawlback too, whatever the switch was left at before.
                if !h.inner.settings.settings().brawlback_crossplay {
                    h.inner.settings.turn_crossplay_on().await.map_err(BrawlbackError::Error)?;
                }
                Ok(())
            }
            .await;
            let answer = match connected {
                Ok(()) => json!({ "ok": true, "state": h.brawlback().state() }),
                Err(err) => json!({ "ok": false, "cancelled": matches!(err, BrawlbackError::SignIn(SignInError::Cancelled)), "message": message_of(&err) }),
            };
            js_payload::hashed(&payload, answer)
        }
    });
    let h = handle.clone();
    registry.handle_wire(BRAWLBACK_CANCEL_CONNECT, move |raw: Value| {
        let h = h.clone();
        async move {
            h.brawlback().cancel_connect();
            js_payload::hashed(&js_payload::of(&raw), Success::OK)
        }
    });
    let h = handle.clone();
    registry.handle_wire(BRAWLBACK_DISCONNECT, move |raw: Value| {
        let h = h.clone();
        async move {
            h.brawlback().disconnect().await.map_err(ipc_error)?;
            js_payload::hashed(&js_payload::of(&raw), Success::OK)
        }
    });
    let h = handle.clone();
    registry.handle_wire(BRAWLBACK_SET_UP, move |raw: Value| {
        let h = h.clone();
        async move {
            let _ = h.brawlback().set_up(true);
            js_payload::hashed(&js_payload::of(&raw), Success::OK)
        }
    });
    let h = handle.clone();
    registry.handle_wire(BRAWLBACK_CANCEL_JOB, move |raw: Value| {
        let h = h.clone();
        async move {
            h.brawlback().cancel_job();
            js_payload::hashed(&js_payload::of(&raw), Success::OK)
        }
    });
    let h = handle.clone();
    registry.handle_wire(BRAWLBACK_REMOVE, move |raw: Value| {
        let h = h.clone();
        async move {
            h.brawlback().remove().await.map_err(ipc_error)?;
            js_payload::hashed(&js_payload::of(&raw), Success::OK)
        }
    });
    let h = handle.clone();
    registry.handle_wire(BRAWLBACK_WATCH_ROOMS, move |raw: Value| {
        let h = h.clone();
        async move {
            let payload = js_payload::of(&raw);
            // `async ({ watching })`: kept as it came (brawlback.ts compares it with `===`).
            let watching = js_payload::destructure(&payload, "watching")?;
            h.brawlback().watch_rooms_value(watching);
            js_payload::hashed(&payload, Success::OK)
        }
    });
    let h = handle.clone();
    registry.handle_wire(BRAWLBACK_JOIN_ROOM, move |raw: Value| {
        let h = h.clone();
        async move {
            let payload = js_payload::of(&raw);
            // `async ({ id, password })`.
            let id = js_payload::destructure(&payload, "id")?;
            let password = js_payload::prop(&payload, "password");
            // A room's id is text: an id that is not finds no room (`candidate.id === id`). The
            // empty text stands for it, which no listed room has.
            let id = match id {
                ppo_common::js_value::JsValue::String(id) => id,
                _ => String::new(),
            };
            // `joinRoom(id, password = "")`: an undefined password is "".
            let password = match password {
                ppo_common::js_value::JsValue::Undefined => String::new(),
                other => js_payload::string_of(&other),
            };
            let answer = match h.brawlback().join_room(&id, &password).await {
                Ok(()) => json!({ "ok": true }),
                Err(err) => json!({ "ok": false, "message": message_of(&err) }),
            };
            js_payload::hashed(&payload, answer)
        }
    });
    let h = handle.clone();
    registry.handle_wire(BRAWLBACK_LEAVE_ROOM, move |raw: Value| {
        let h = h.clone();
        async move {
            h.brawlback().leave_room();
            js_payload::hashed(&js_payload::of(&raw), Success::OK)
        }
    });

    // A connected player's session is checked and the set-up finished at start; a newer release
    // of Brawlback is looked for now and then. Nothing here runs for a player who never connected.
    let h = handle.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(FIRST_START_MS)).await;
        let started = h.brawlback();
        tokio::spawn(async move { started.start().await });
        let mut every = tokio::time::interval_at(tokio::time::Instant::now() + std::time::Duration::from_millis(UPDATE_EVERY_MS), std::time::Duration::from_millis(UPDATE_EVERY_MS));
        loop {
            every.tick().await;
            let store = h.brawlback();
            tokio::spawn(async move { store.check_for_update().await });
        }
    });

    handle
}

/// `Object.entries(value)` of an object or an array, keys in JavaScript's order.
fn entries(value: &JsValue) -> Vec<(String, JsValue)> {
    match value {
        JsValue::Object(o) => o.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        JsValue::Array(items) => items.iter().enumerate().map(|(i, v)| (i.to_string(), v.clone())).collect(),
        _ => Vec::new(),
    }
}

/// `pathToFileURL(path).toString()`.
fn file_url(path: &str) -> String {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.into());
    url::Url::from_file_path(&absolute).map(|url| url.to_string()).unwrap_or_else(|_| format!("file://{path}"))
}
