//! social/setup.ts: the social client and its endpoints.
//!
//! A handler takes its payload as the page sent it (JSON) and reads the fields as the TypeScript's
//! methods did: they check what they are given, so a field of another type is refused by the
//! method, not by the endpoint.

use crate::chat_history::{ChatHistory, ChatHistoryOptions};
use crate::ipc::*;
use crate::js::safe_integer;
use crate::social_client::{SocialClient, SocialClientDeps};
use crate::types::SendResult;
use futures::future::BoxFuture;
use ppo_common::constants::app_version;
use ppo_common::product::PRODUCT_SLUG;
use ppo_ipc::{Events, IpcError, IpcResult, Registry, Success};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

/// What `setupSocialIpc` took from the rest of the main process.
pub struct SocialSetup {
    /// The accounts server's address (`accountsApi`); slashes at its end are dropped.
    pub accounts_api: String,
    /// `app.getPath("userData")`: the chat history is kept in its `chat-history`.
    pub user_data: PathBuf,
    /// `accountsManager.sessionToken(uid)`: the account's session token, or none.
    pub session_token: Arc<dyn Fn(String) -> BoxFuture<'static, Option<String>> + Send + Sync>,
    /// `dolphinManager.netplayOnlineDir()`; its error is the one the endpoint answers with.
    pub netplay_online_dir: Arc<dyn Fn() -> IpcResult<PathBuf> + Send + Sync>,
}

/// A payload's field as a string: anything else is no string the methods take (`""`).
fn text<'a>(payload: &'a Value, key: &str) -> &'a str {
    payload.get(key).and_then(Value::as_str).unwrap_or("")
}

/// `!!v`
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

pub fn setup(registry: &mut Registry, events: Events, deps: SocialSetup) -> SocialClient {
    setup_with_http(registry, events, deps, None)
}

/// `setup` with the client its requests are made with (none: `fetch_client()`), as
/// `SocialClientDeps::http`: the tests' stand-in server is not reached as a real one is.
pub fn setup_with_http(registry: &mut Registry, events: Events, deps: SocialSetup, http: Option<reqwest::Client>) -> SocialClient {
    let client = SocialClient::new(SocialClientDeps {
        base_url: deps.accounts_api.trim_end_matches('/').to_owned(),
        user_agent: format!("{PRODUCT_SLUG}-launcher/{}", app_version()),
        get_token: deps.session_token,
        online_dir: deps.netplay_online_dir,
        history: Some(Arc::new(ChatHistory::new(deps.user_data.join("chat-history"), ChatHistoryOptions::default()))),
        http,
        now: None,
        sleep: None,
        random: None,
    });
    // The listeners live as long as the client: nothing takes them off.
    let to_page = events.clone();
    let _ = client.on_state(move |state| to_page.emit(SOCIAL_STATE_CHANGED, json!({ "state": state })));
    let _ = client.on_event(move |event| events.emit(SOCIAL_EVENT, json!({ "event": event })));

    let c = client.clone();
    registry.handle(SOCIAL_CONNECT, move |payload: Value| {
        let c = c.clone();
        async move {
            c.connect(text(&payload, "uid")).await?;
            Ok(Success::OK)
        }
    });
    let c = client.clone();
    registry.handle(SOCIAL_DISCONNECT, move |_: Value| {
        let c = c.clone();
        async move {
            c.disconnect();
            Ok(Success::OK)
        }
    });
    let c = client.clone();
    registry.handle(SOCIAL_GET_STATE, move |_: Value| {
        let c = c.clone();
        async move { Ok(json!({ "state": &*c.get_state() })) }
    });
    let c = client.clone();
    registry.handle(SOCIAL_SEND_MESSAGE, move |payload: Value| {
        let c = c.clone();
        async move { Ok(json!({ "result": c.send_message(text(&payload, "to"), text(&payload, "text")).await })) }
    });
    let c = client.clone();
    registry.handle(SOCIAL_INVITE, move |payload: Value| {
        let c = c.clone();
        async move { Ok(json!({ "result": c.invite(text(&payload, "to")).await })) }
    });
    let c = client.clone();
    registry.handle(SOCIAL_ANSWER_INVITE, move |payload: Value| {
        let c = c.clone();
        async move { Ok(json!({ "result": c.answer_invite(text(&payload, "id"), payload.get("accept").cloned()).await })) }
    });
    let c = client.clone();
    registry.handle(SOCIAL_DISMISS_INVITE, move |payload: Value| {
        let c = c.clone();
        async move {
            c.dismiss_invite(text(&payload, "id"));
            Ok(Success::OK)
        }
    });
    let c = client.clone();
    registry.handle(SOCIAL_SET_IGNORED, move |payload: Value| {
        let c = c.clone();
        async move {
            c.set_ignored(text(&payload, "uid"), truthy(payload.get("ignored"))).await?;
            Ok(Success::OK)
        }
    });
    let c = client.clone();
    registry.handle(SOCIAL_SEND_FRIEND_REQUEST, move |payload: Value| {
        let c = c.clone();
        async move { Ok(json!({ "result": c.send_friend_request(payload.get("to").and_then(Value::as_str)).await })) }
    });
    let c = client.clone();
    registry.handle(SOCIAL_FRIEND_ACTION, move |payload: Value| {
        let c = c.clone();
        async move {
            let uid = text(&payload, "uid");
            let result = match payload.get("action").and_then(Value::as_str) {
                Some("accept") => c.accept_friend(uid).await,
                Some("decline") => c.decline_friend(uid).await,
                Some("cancel") => c.cancel_friend_request(uid).await,
                Some("remove") => c.remove_friend(uid).await,
                _ => SendResult::refused("Unknown action."),
            };
            Ok(json!({ "result": result }))
        }
    });
    let c = client.clone();
    registry.handle(SOCIAL_DISMISS_REQUEST_POPUP, move |payload: Value| {
        let c = c.clone();
        async move {
            c.dismiss_request_popup(text(&payload, "uid"));
            Ok(Success::OK)
        }
    });
    let c = client.clone();
    registry.handle(SOCIAL_MARK_READ, move |payload: Value| {
        let c = c.clone();
        async move {
            c.mark_read(text(&payload, "uid"));
            Ok(Success::OK)
        }
    });
    let c = client.clone();
    registry.handle(SOCIAL_SET_FEEDS, move |payload: Value| {
        let c = c.clone();
        async move {
            let want = match payload.get("want") {
                // `want[feed]` of nothing.
                None => return Err(IpcError::named("TypeError", "Cannot read properties of undefined (reading 'rooms')")),
                Some(Value::Null) => {
                    return Err(IpcError::named("TypeError", "Cannot read properties of null (reading 'rooms')"))
                }
                Some(want) => want,
            };
            c.set_feeds([want.get("rooms").cloned(), want.get("live").cloned()]);
            Ok(Success::OK)
        }
    });
    let c = client.clone();
    registry.handle(SOCIAL_HISTORY, move |payload: Value| {
        let c = c.clone();
        async move {
            let before = match payload.get("before") {
                Some(Value::Null) => Ok(None),
                Some(Value::String(before)) => Ok(Some(before.as_str())),
                _ => Err(()),
            };
            Ok(json!({ "page": c.history(text(&payload, "uid"), before).await }))
        }
    });
    let c = client.clone();
    registry.handle(SOCIAL_CONVERSATIONS, move |_: Value| {
        let c = c.clone();
        async move { Ok(json!({ "conversations": c.conversations().await })) }
    });
    let c = client.clone();
    registry.handle(SOCIAL_IGNORED_PLAYERS, move |_: Value| {
        let c = c.clone();
        async move { Ok(json!({ "players": c.ignored_players().await })) }
    });
    let c = client.clone();
    registry.handle(SOCIAL_SEND_GLOBAL, move |payload: Value| {
        let c = c.clone();
        async move { Ok(json!({ "result": c.send_global(text(&payload, "text")).await })) }
    });
    let c = client.clone();
    registry.handle(SOCIAL_LOAD_OLDER_GLOBAL, move |_: Value| {
        let c = c.clone();
        async move {
            c.load_older_global().await;
            Ok(Success::OK)
        }
    });
    let c = client.clone();
    registry.handle(SOCIAL_DELETE_GLOBAL, move |payload: Value| {
        let c = c.clone();
        async move { Ok(json!({ "result": c.delete_global(safe_integer(payload.get("id"))).await })) }
    });
    let c = client.clone();
    registry.handle(SOCIAL_REPORT_GLOBAL, move |payload: Value| {
        let c = c.clone();
        async move { Ok(json!({ "result": c.report_global(safe_integer(payload.get("id"))).await })) }
    });
    let c = client.clone();
    registry.handle(SOCIAL_REPORT_DM, move |payload: Value| {
        let c = c.clone();
        async move {
            let lines = payload.get("lines").and_then(Value::as_array).map(Vec::as_slice);
            Ok(json!({ "result": c.report_dm(text(&payload, "uid"), lines).await }))
        }
    });
    client
}
