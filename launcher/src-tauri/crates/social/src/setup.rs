//! The social client and its endpoints.
//!
//! A handler takes its payload as the page sent it (JSON) and reads the fields as the client's
//! methods do: they check what they are given, so a field of another type is refused by the
//! method, not by the endpoint.

use crate::chat_history::{ChatHistory, ChatHistoryOptions};
use crate::ipc::*;
use crate::js::safe_integer;
use crate::payload::{self, payload_hash_error};
use crate::social_client::{SocialClient, SocialClientDeps};
use crate::types::SendResult;
use futures::future::BoxFuture;
use ppo_common::constants::app_version;
use ppo_common::product::PRODUCT_SLUG;
use ppo_ipc::{Events, IpcError, IpcResult, Registry, Success};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

/// What the social client is set up with from the rest of the launcher.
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

/// What a handler is given for a payload of `null` (the handlers take the plain value, where no
/// payload is `null`): a tagged value no bridge sends, which only [`destructure`] reads.
fn null_payload() -> Value {
    json!({ "$ppo": "null" })
}

/// `async ({ first, ... }) => ...`: destructuring a payload that is not there, or `null`, throws.
fn destructure<'a>(payload: &'a Value, first: &str) -> IpcResult<&'a Value> {
    if payload.is_null() {
        return Err(IpcError::named("TypeError", format!("Cannot destructure property '{first}' of 'undefined' as it is undefined.")));
    }
    if *payload == null_payload() {
        return Err(IpcError::named("TypeError", format!("Cannot destructure property '{first}' of 'object null' as it is null.")));
    }
    Ok(payload)
}

/// A main endpoint's handler as the IPC wrapper (ppo_common::js_payload::hashed) runs it: after the handler, the payload is
/// written as JSON for its hash, which fails for a BigInt in it (the handler has run by then).
fn handle<F, Fut>(registry: &mut Registry, channel: &str, handler: F)
where
    F: Fn(Value) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = IpcResult<Value>> + Send + 'static,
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

pub fn setup(registry: &mut Registry, events: Events, deps: SocialSetup) -> SocialClient {
    setup_with_http(registry, events, deps, None)
}

/// `setup` with the fetch its requests are made with (none: Node's global fetch), as
/// `SocialClientDeps::http`: the tests' stand-in server is not reached as a real one is.
pub fn setup_with_http(registry: &mut Registry, events: Events, deps: SocialSetup, http: Option<Arc<ppo_http::undici::Fetch>>) -> SocialClient {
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
    // Only the parts that changed go to the page, which keeps the whole (state_changes.rs). The
    // state sent is kept, and the changes are sent, under one lock: two changes reach the page in
    // the order they were made.
    let sent: std::sync::Mutex<Option<serde_json::Map<String, Value>>> = std::sync::Mutex::new(None);
    let _ = client.on_state(move |state| {
        let Value::Object(now) = serde_json::to_value(state).expect("the social state serializes") else { return };
        let mut sent = sent.lock().unwrap();
        let changes = crate::state_changes::state_changes(sent.as_ref(), &now);
        *sent = Some(now);
        if !changes.is_empty() {
            to_page.emit(SOCIAL_STATE_CHANGED, json!({ "changes": changes }));
        }
    });
    let _ = client.on_event(move |event| events.emit(SOCIAL_EVENT, json!({ "event": event })));

    let c = client.clone();
    handle(registry, SOCIAL_CONNECT, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "uid")?;
            c.connect(text(payload, "uid")).await?;
            Ok(json!(Success::OK))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_DISCONNECT, move |_| {
        let c = c.clone();
        async move {
            c.disconnect();
            Ok(json!(Success::OK))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_GET_STATE, move |_| {
        let c = c.clone();
        async move { Ok(json!({ "state": &*c.get_state() })) }
    });
    let c = client.clone();
    handle(registry, SOCIAL_SEND_MESSAGE, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "to")?;
            Ok(json!({ "result": c.send_message(text(payload, "to"), text(payload, "text")).await }))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_INVITE, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "to")?;
            Ok(json!({ "result": c.invite(text(payload, "to")).await }))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_ANSWER_INVITE, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "id")?;
            Ok(json!({ "result": c.answer_invite(text(payload, "id"), payload.get("accept").cloned()).await }))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_DISMISS_INVITE, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "id")?;
            c.dismiss_invite(text(payload, "id"));
            Ok(json!(Success::OK))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_SET_IGNORED, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "uid")?;
            c.set_ignored(text(payload, "uid"), payload.get("ignored").is_some_and(payload::truthy)).await?;
            Ok(json!(Success::OK))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_SEND_FRIEND_REQUEST, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "to")?;
            Ok(json!({ "result": c.send_friend_request(payload.get("to").and_then(Value::as_str)).await }))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_FRIEND_ACTION, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "action")?;
            let uid = text(payload, "uid");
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
    handle(registry, SOCIAL_DISMISS_REQUEST_POPUP, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "uid")?;
            c.dismiss_request_popup(text(payload, "uid"));
            Ok(json!(Success::OK))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_MARK_READ, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "uid")?;
            // `conversations[uid]`: the key is `String(uid)` (`[uid]` finds the uid's conversation).
            let key = payload.get("uid").map_or(Some("undefined".to_owned()), payload::string_of);
            if let Some(key) = key {
                c.mark_read(&key);
            }
            Ok(json!(Success::OK))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_SET_FEEDS, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "want")?;
            let want = match payload.get("want") {
                // `want[feed]` of nothing.
                None => return Err(IpcError::named("TypeError", "Cannot read properties of undefined (reading 'rooms')")),
                Some(Value::Null) => {
                    return Err(IpcError::named("TypeError", "Cannot read properties of null (reading 'rooms')"))
                }
                Some(want) => want,
            };
            // A tagged value (a Date, bytes, a Map) has no `rooms` or `live`.
            let field = |key: &str| if payload::is_tagged(want) { None } else { want.get(key).cloned() };
            c.set_feeds([field("rooms"), field("live")]);
            Ok(json!(Success::OK))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_HISTORY, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "uid")?;
            let before = match payload.get("before") {
                Some(Value::Null) => Ok(None),
                Some(Value::String(before)) => Ok(Some(before.as_str())),
                _ => Err(()),
            };
            Ok(json!({ "page": c.history(text(payload, "uid"), before).await }))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_CONVERSATIONS, move |_| {
        let c = c.clone();
        async move { Ok(json!({ "conversations": c.conversations().await })) }
    });
    let c = client.clone();
    handle(registry, SOCIAL_IGNORED_PLAYERS, move |_| {
        let c = c.clone();
        async move { Ok(json!({ "players": c.ignored_players().await })) }
    });
    let c = client.clone();
    handle(registry, SOCIAL_SEND_GLOBAL, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "text")?;
            Ok(json!({ "result": c.send_global(text(payload, "text")).await }))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_LOAD_OLDER_GLOBAL, move |_| {
        let c = c.clone();
        async move {
            c.load_older_global().await;
            Ok(json!(Success::OK))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_DELETE_GLOBAL, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "id")?;
            Ok(json!({ "result": c.delete_global(safe_integer(payload.get("id"))).await }))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_SEND_NOTICE, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "text")?;
            let sound = payload.get("sound") == Some(&Value::Bool(true));
            let to = payload.get("to").and_then(Value::as_str);
            Ok(json!({ "result": c.send_notice(text(payload, "text"), sound, to).await }))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_REPORT_GLOBAL, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "id")?;
            Ok(json!({ "result": c.report_global(safe_integer(payload.get("id"))).await }))
        }
    });
    let c = client.clone();
    handle(registry, SOCIAL_REPORT_DM, move |payload| {
        let c = c.clone();
        async move {
            let payload = destructure(&payload, "uid")?;
            let lines = payload.get("lines").and_then(Value::as_array).map(Vec::as_slice);
            Ok(json!({ "result": c.report_dm(text(payload, "uid"), lines).await }))
        }
    });
    client
}
