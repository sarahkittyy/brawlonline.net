//! The spectate client, its spectator chat and their endpoints.
//!
//! What this needs of the rest of the launcher (the accounts manager, the Dolphin manager, the
//! settings manager) is taken as the calls it makes of them: `SpectateSetup`'s closures and the
//! `SpectateDolphin` and `SpectateSettings` traits. `readHidden` and `writeHidden` are
//! `ppo-social`'s `shared_files`.

use crate::chain::detach;
use crate::ipc::*;
use crate::js::truthy;
use crate::spectate_client::{SpectateClient, SpectateClientDeps};
use crate::spectator_chat::{SpectatorChat, SpectatorChatDeps};
use crate::types::WatchResult;
use crate::uid::Uid;
use futures::future::BoxFuture;
use ppo_common::constants::app_version;
use ppo_common::product::PRODUCT_SLUG;
use ppo_core::Scope;
use ppo_ipc::{Events, IpcError, IpcResult, Registry, Success};
use ppo_social::js::string_of;
use ppo_social::payload::payload_hash_error;
use serde::Serialize;
use ppo_social::shared_files::{read_hidden, write_hidden, HIDDEN_FILE};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

/// The unscoped log.
const LOG: Scope = Scope::new("");

/// The playback Dolphin's id in the Dolphin manager.
const PLAYBACK: &str = "playback";

/// `MOD_RELEASE_PREFIX`: a mod's release key is "mod:<build>".
const MOD_RELEASE_PREFIX: &str = "mod:";

/// What the spectate module calls of the Dolphin manager.
pub trait SpectateDolphin: Send + Sync {
    /// `dolphinManager.spectateDir()`: `<playback User folder>/Spectate`, or the error that there is
    /// none.
    fn spectate_dir(&self) -> IpcResult<String>;
    /// `dolphinManager.netplayOnlineDir()`.
    fn netplay_online_dir(&self) -> IpcResult<String>;
    /// `dolphinManager.writePlaybackChat(id, chat)`: false when the playback Dolphin is not open.
    fn write_playback_chat(&self, id: &str, chat: Option<Value>) -> BoxFuture<'static, IpcResult<bool>>;
    /// `dolphinManager.writePlaybackSpectators(id, list)`: false when it is not open.
    fn write_playback_spectators(&self, id: &str, list: Option<Value>) -> BoxFuture<'static, IpcResult<bool>>;
    /// `dolphinManager.launchPlaybackDolphin(id, replayComm, { pplusRelease })`.
    fn launch_playback_dolphin(&self, id: &str, comm: Value, pplus_release: Option<String>) -> BoxFuture<'static, IpcResult<()>>;
    /// `dolphinManager.playbackStatus(id)`: its status file, or null when it is not open.
    fn playback_status(&self, id: &str) -> BoxFuture<'static, Option<Value>>;
    /// `dolphinManager.isPlaybackOpen(id)`.
    fn is_playback_open(&self, id: &str) -> bool;
    /// `dolphinManager.closePlaybackDolphin(id)`.
    fn close_playback_dolphin(&self, id: &str);
    /// `dolphinManager.setPlaybackWindow(id, window)`: where its window sits (a Multiview cell's,
    /// `<comm>.window.json`), kept for the instance started later; none forgets it.
    fn set_playback_window(&self, _id: &str, _window: Option<Value>) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }
    /// Its process id while it runs.
    fn playback_pid(&self, _id: &str) -> Option<u32> {
        None
    }
}

/// What the spectate module calls of the settings manager.
pub trait SpectateSettings: Send + Sync {
    /// `settingsManager.getDisableChat()`
    fn get_disable_chat(&self) -> bool;
    /// `settingsManager.getCloseDolphinAfterSpectating()`
    fn get_close_dolphin_after_spectating(&self) -> bool;
    /// `settingsManager.onSettingChange("disableChat", listener)`: the listener lives as long as the app.
    fn on_disable_chat_change(&self, listener: Box<dyn Fn() + Send + Sync>);
    /// `settingsManager.getRootSlpPath()`: the replays folder (Multiview Replays is in it).
    fn get_root_slp_path(&self) -> String {
        String::new()
    }
}

/// What `setupSpectateIpc` took.
pub struct SpectateSetup {
    /// `accountsApi`: the accounts server's address; slashes at its end are dropped.
    pub accounts_api: String,
    /// `accountsManager.sessionToken(uid)`: the account's session token, or none.
    pub session_token: Arc<dyn Fn(String) -> BoxFuture<'static, Option<String>> + Send + Sync>,
    pub dolphin: Arc<dyn SpectateDolphin>,
    pub settings: Arc<dyn SpectateSettings>,
}

/// What a handler is given for a payload of `null` (the handlers take the plain value, where no
/// payload is `null`): a tagged value no bridge sends, which only [`destructure`] reads.
fn null_payload() -> Value {
    serde_json::json!({ "$ppo": "null" })
}

/// `async ({ first, ... }) =>`: destructuring a payload the page did not send, or `null`, throws.
pub(crate) fn destructure(payload: &Value, first: &str) -> IpcResult<()> {
    if payload.is_null() {
        return Err(IpcError::named("TypeError", format!("Cannot destructure property '{first}' of 'undefined' as it is undefined.")));
    }
    if *payload == null_payload() {
        return Err(IpcError::named("TypeError", format!("Cannot destructure property '{first}' of 'object null' as it is null.")));
    }
    Ok(())
}

/// A main endpoint's handler as the IPC wrapper (ppo_common::js_payload::hashed) runs it: after the handler, the payload is
/// written as JSON for its hash, which fails for a BigInt in it (the handler has run by then).
pub(crate) fn handle<O, F, Fut>(registry: &mut Registry, channel: &str, handler: F)
where
    O: Serialize + 'static,
    F: Fn(Value) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = IpcResult<O>> + Send + 'static,
{
    // (The bridge's value: `null` and no payload are two things there.)
    registry.handle_wire(channel, move |wire: Value| {
        let payload = if wire.is_null() { null_payload() } else { ppo_ipc::js::plain(wire) };
        let answer = handler(payload.clone());
        async move {
            let answer = answer.await?;
            if let Some(err) = payload_hash_error(&payload) {
                return Err(err);
            }
            Ok(answer)
        }
    });
}

/// `modReleaseKey(build)`: `${MOD_RELEASE_PREFIX}${buildId}` of whatever the server sent for the build.
fn mod_release_key(build: &Value) -> String {
    format!("{MOD_RELEASE_PREFIX}{}", string_of(build))
}

/// What every spectate client of the module is made of: the main one (`playback`) and Multiview's
/// cells (multiview.rs), each with its own playback instance and chat.
#[derive(Clone)]
pub(crate) struct Parts {
    pub base_url: String,
    pub user_agent: String,
    pub session_token: Arc<dyn Fn(String) -> BoxFuture<'static, Option<String>> + Send + Sync>,
    pub dolphin: Arc<dyn SpectateDolphin>,
    pub settings: Arc<dyn SpectateSettings>,
    pub http: Option<Arc<ppo_http::undici::Fetch>>,
}

impl Parts {
    /// The spectator chat of the playback instance `id`.
    pub(crate) fn chat(&self, id: &'static str) -> SpectatorChat {
        let dolphin = &self.dolphin;
        let (d1, d2, d3, d4, s) = (dolphin.clone(), dolphin.clone(), dolphin.clone(), dolphin.clone(), self.settings.clone());
        let chat = SpectatorChat::new(SpectatorChatDeps {
            base_url: self.base_url.clone(),
            user_agent: self.user_agent.clone(),
            get_token: self.session_token.clone(),
            write: Arc::new(move |file| d1.write_playback_chat(id, file)),
            write_list: Arc::new(move |list| d2.write_playback_spectators(id, list)),
            // The game's ignore list: the social client syncs it with the account.
            read_hidden: Arc::new(move || {
                let dir = d3.netplay_online_dir()?;
                Ok(Box::pin(async move { Ok(read_hidden(Path::new(&dir))) }) as BoxFuture<'static, IpcResult<Vec<String>>>)
            }),
            set_hidden: Arc::new(move |uid, hidden| {
                let d4 = d4.clone();
                Box::pin(async move {
                    let dir = d4.netplay_online_dir()?;
                    let dir = Path::new(&dir);
                    let mut list: Vec<String> = read_hidden(dir).into_iter().filter(|u| *u != uid).collect();
                    if hidden {
                        list.push(uid);
                    }
                    write_hidden(dir, &list, HIDDEN_FILE).await.map_err(|err| IpcError::new(err.to_string()))
                })
            }),
            disabled: Arc::new(move || s.get_disable_chat()),
            http: self.http.clone(),
        });
        let refreshed = chat.clone();
        self.settings.on_disable_chat_change(Box::new(move || refreshed.refresh()));
        chat
    }

    /// A spectate client that plays in the playback instance `id`, its games in `spectate_dir`.
    pub(crate) fn client(
        &self,
        id: &'static str,
        spectate_dir: Arc<dyn Fn() -> IpcResult<String> + Send + Sync>,
        close_on_end: Arc<dyn Fn() -> bool + Send + Sync>,
        chat: SpectatorChat,
    ) -> SpectateClient {
        let dolphin = &self.dolphin;
        let (d2, d3, d4, d5) = (dolphin.clone(), dolphin.clone(), dolphin.clone(), dolphin.clone());
        SpectateClient::new(SpectateClientDeps {
            base_url: self.base_url.clone(),
            user_agent: self.user_agent.clone(),
            get_token: self.session_token.clone(),
            spectate_dir,
            // A mod's game plays on that mod's card (mod:<id>, as its replays do; docs/design/every-game.md).
            play: Arc::new(move |comm, build| {
                let release = truthy(build.as_ref()).then(|| mod_release_key(build.as_ref().expect("truthy")));
                d2.launch_playback_dolphin(id, comm, release)
            }),
            playback_status: Arc::new(move || d3.playback_status(id)),
            is_playback_open: Arc::new(move || d4.is_playback_open(id)),
            close_playback: Arc::new(move || {
                d5.close_playback_dolphin(id);
                Box::pin(async {})
            }),
            close_on_end,
            chat: Some(chat),
            http: self.http.clone(),
            sleep: None,
            now: None,
            timer: None,
        })
    }
}

/// Sets the module up. Its error is `dolphinManager.spectateDir()`'s, asked first: nothing is
/// registered then.
pub fn setup(registry: &mut Registry, events: Events, deps: SpectateSetup) -> IpcResult<SpectateClient> {
    setup_with_http(registry, events, deps, None)
}

/// `setup` with the client the requests are made with (none: `ppo_common::node_fetch::global()`), as
/// `SpectateClientDeps::http`: the tests' stand-in server is not reached as a real one is.
pub fn setup_with_http(
    registry: &mut Registry,
    events: Events,
    deps: SpectateSetup,
    http: Option<Arc<ppo_http::undici::Fetch>>,
) -> IpcResult<SpectateClient> {
    setup_parts(registry, events, deps, http).map(|(client, _)| client)
}

/// `setup`, and Multiview (multiview.rs) beside it, whose window `window` is.
pub fn setup_with_multiview(
    registry: &mut Registry,
    events: Events,
    deps: SpectateSetup,
    window: Arc<dyn crate::multiview::MultiviewWindow>,
) -> IpcResult<(SpectateClient, crate::multiview::Multiview)> {
    let (client, parts) = setup_parts(registry, events.clone(), deps, None)?;
    let multiview = crate::multiview::setup(registry, events, parts, window);
    Ok((client, multiview))
}

fn setup_parts(
    registry: &mut Registry,
    events: Events,
    deps: SpectateSetup,
    http: Option<Arc<ppo_http::undici::Fetch>>,
) -> IpcResult<(SpectateClient, Parts)> {
    let SpectateSetup { accounts_api, session_token, dolphin, settings } = deps;
    // Spectated games are a cache, not replays: cleared at every start (docs/design/spectating.md §6.1).
    let old = dolphin.spectate_dir()?;
    detach(async move {
        if let Err(err) = ppo_common::node_fs::rm(&old, ppo_common::node_fs::RmOptions { recursive: true, force: true, ..Default::default() }).await {
            LOG.warn(format!("spectate: could not clear the old games: Error: {}", err.message));
        }
    });

    let base_url = accounts_api.trim_end_matches('/').to_owned();
    let user_agent = format!("{PRODUCT_SLUG}-launcher/{}", app_version());
    let parts = Parts { base_url, user_agent, session_token, dolphin: dolphin.clone(), settings: settings.clone(), http };
    let chat = parts.chat(PLAYBACK);
    let d1 = dolphin.clone();
    let s = settings.clone();
    let client = parts.client(PLAYBACK, Arc::new(move || d1.spectate_dir()), Arc::new(move || s.get_close_dolphin_after_spectating()), chat);
    // The listener lives as long as the client: nothing takes it off.
    let _ = client.on_state(move |state| events.emit(SPECTATE_STATE_CHANGED_EVENT, json!({ "state": state })));

    let c = client.clone();
    handle(registry, SPECTATE_LIST, move |payload: Value| {
        let c = c.clone();
        async move {
            destructure(&payload, "uid")?;
            Ok(json!({ "list": c.list(Uid::of(&payload, "uid")).await? }))
        }
    });
    let c = client.clone();
    handle(registry, SPECTATE_WATCH, move |payload: Value| {
        let c = c.clone();
        async move {
            destructure(&payload, "uid")?;
            let result = match c.watch_value(Uid::of(&payload, "uid"), payload.get("stream")).await {
                Ok(result) => result,
                Err(err) => {
                    // log.error(err)
                    LOG.error(err.js_string());
                    WatchResult::refused(err.message.clone())
                }
            };
            Ok(json!({ "result": result }))
        }
    });
    let c = client.clone();
    handle(registry, SPECTATE_STOP, move |_: Value| {
        let c = c.clone();
        async move {
            c.stop();
            Ok(Success::OK)
        }
    });
    let c = client.clone();
    handle(registry, SPECTATE_GET_STATE, move |_: Value| {
        let c = c.clone();
        async move { Ok(json!({ "state": &*c.get_state() })) }
    });
    let c = client.clone();
    handle(registry, SPECTATE_SET_AUTO_PLAY, move |payload: Value| {
        let c = c.clone();
        async move {
            destructure(&payload, "on")?;
            c.set_auto_play(payload.get("on").cloned());
            Ok(Success::OK)
        }
    });
    let c = client.clone();
    handle(registry, SPECTATE_SET_AUTO_PLAY_GAMES, move |payload: Value| {
        let c = c.clone();
        async move {
            destructure(&payload, "games")?;
            c.set_auto_play_games(payload.get("games"))?;
            Ok(Success::OK)
        }
    });
    Ok((client, parts))
}
