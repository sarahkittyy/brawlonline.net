//! The social setup: every channel of launcher/src/social/ipc.ts has its handler, and each answers
//! in the page's shape (the answers are compared as JSON text: the keys' order is the page's too).

mod common;

use common::*;
use ppo_ipc::{Events, IpcError, RecordedEvents, Registry};
use ppo_social::crypto::*;
use ppo_social::shared_files::{read_hidden, IDENTITY_FILE};
use ppo_social::{setup, setup_with_http, SocialSetup};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

struct Page {
    registry: Registry,
}

impl Page {
    async fn invoke(&self, channel: &str, payload: Value) -> Result<String, IpcError> {
        let answer = self.registry.invoke(channel, payload).unwrap_or_else(|| panic!("no handler for {channel}")).await?;
        Ok(answer.to_string())
    }

    async fn ok(&self, channel: &str, payload: Value) -> String {
        self.invoke(channel, payload).await.unwrap_or_else(|err| panic!("{channel}: {}", err.js_string()))
    }
}

fn social_setup(server: &Server, dir: &Path) -> SocialSetup {
    let online_dir = dir.join("Online");
    std::fs::create_dir_all(&online_dir).unwrap();
    SocialSetup {
        // Slashes at the end are dropped.
        accounts_api: format!("{}///", server.base_url()),
        user_data: dir.to_owned(),
        session_token: Arc::new(|_| Box::pin(async { Some("token".to_owned()) })),
        netplay_online_dir: Arc::new(move || Ok(online_dir.clone())),
    }
}

#[tokio::test]
async fn every_channel_has_its_handler() {
    let dir = temp_dir("social-setup-");
    let server = Server::start().await;
    let mut registry = Registry::new();
    setup(&mut registry, Events::new(RecordedEvents::new()), social_setup(&server, &dir));
    let mut channels = registry.channels();
    channels.sort();
    let mut expected = [
        "social_connect",
        "social_disconnect",
        "social_getState",
        "social_sendMessage",
        "social_invite",
        "social_answerInvite",
        "social_dismissInvite",
        "social_setIgnored",
        "social_sendFriendRequest",
        "social_friendAction",
        "social_dismissRequestPopup",
        "social_markRead",
        "social_setFeeds",
        "social_history",
        "social_conversations",
        "social_ignoredPlayers",
        "social_sendGlobal",
        "social_loadOlderGlobal",
        "social_deleteGlobal",
        "social_sendNotice",
        "social_reportGlobal",
        "social_reportDm",
    ];
    expected.sort();
    assert_eq!(channels, expected);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn the_endpoints_answer_in_the_pages_shapes() {
    const SUCCESS: &str = r#"{"success":true}"#;
    const OK: &str = r#"{"result":{"ok":true}}"#;
    let refused = |message: &str| json!({ "result": { "ok": false, "message": message } }).to_string();
    let dir = temp_dir("social-setup-");
    let server = Server::start().await;
    let recorded = RecordedEvents::new();
    let mut registry = Registry::new();
    let client = setup_with_http(&mut registry, Events::new(recorded.clone()), social_setup(&server, &dir), Some(server.http()));
    let page = Page { registry };
    let empty = concat!(
        r#"{"state":{"status":"off","online":[],"room":null,"modsRoom":null,"queue":null,"ignored":[],"conversations":{},"#,
        r#""invites":[],"friends":{"loaded":false,"friends":[],"incoming":[],"outgoing":[]},"requestPopups":[]}}"#
    );
    assert_eq!(page.ok("social_getState", json!({})).await, empty);

    // Not connected yet.
    assert_eq!(page.ok("social_sendMessage", json!({ "to": BOB, "text": "hi" })).await, refused("You're not connected."));
    assert_eq!(page.ok("social_sendGlobal", json!({ "text": "hi" })).await, refused("You're not connected."));
    assert_eq!(page.ok("social_history", json!({ "uid": BOB, "before": null })).await, r#"{"page":{"lines":[],"before":null}}"#);
    assert_eq!(page.ok("social_conversations", json!({})).await, r#"{"conversations":[]}"#);
    assert_eq!(page.ok("social_ignoredPlayers", json!({})).await, r#"{"players":[]}"#);

    let err = page.invoke("social_connect", json!({ "uid": "nope" })).await.unwrap_err();
    assert_eq!(err.js_string(), "Error: Not a uid");
    let err = page.invoke("social_connect", json!({ "uid": 5 })).await.unwrap_err();
    assert_eq!(err.js_string(), "Error: Not a uid");
    assert_eq!(page.ok("social_connect", json!({ "uid": ME })).await, SUCCESS);
    until(|| server.has_stream()).await;
    // The stream is asked for at the address without the slashes, as this launcher's version.
    let stream = server.requests().into_iter().find(|r| r.line.starts_with("GET /v1/social/stream ")).unwrap();
    let agent = format!("user-agent: brawl-online-launcher/{}", ppo_common::constants::app_version());
    assert!(stream.headers.iter().any(|h| h.to_ascii_lowercase() == agent), "{:?}", stream.headers);

    let (bob_seed, bob_kx_secret) = (random_secret(), random_secret());
    let bob_kx = kx_public(&bob_kx_secret);
    let bob = json!({
        "uid": BOB,
        "displayName": "bob",
        "connectCode": "BO#7",
        "idKey": to_hex(&identity_public(&bob_seed)),
        "kx": to_hex(&bob_kx),
        "kxSig": to_hex(&sign_kx(&bob_seed, &session_group(BOB), &bob_kx)),
    });
    let earlier = recorded.take();
    // The requests of the welcome are done before the endpoints below make theirs.
    server.welcome(json!({ "type": "welcome", "you": ME, "online": [bob], "room": null })).await;
    until(|| client.with_state(|s| s.status == ppo_social::types::SocialStatus::Online)).await;
    tick().await;
    let told = recorded.take();
    let (channel, payload) = &told[0];
    assert_eq!(channel, "social_stateChanged");
    // Only the parts that changed (state_changes.rs): not the conversations, friends or invites.
    assert_eq!(payload.as_object().unwrap().keys().collect::<Vec<_>>(), ["changes"]);
    assert_eq!(payload["changes"]["status"], "online");
    ppo_common::assert_json_eq!(payload["changes"]["online"], json!([{ "uid": BOB, "displayName": "bob", "connectCode": "BO#7" }]));
    for unchanged in ["conversations", "invites", "friends", "requestPopups", "ignored"] {
        assert!(payload["changes"].get(unchanged).is_none(), "{unchanged} in {payload}");
    }
    // What the page puts together from the changes, the first ones whole, is what it reads.
    let mut put_together = serde_json::Map::new();
    for (channel, payload) in earlier.iter().chain(told.iter()) {
        if channel == "social_stateChanged" {
            put_together.extend(payload["changes"].as_object().unwrap().clone());
        }
    }
    let state: Value = serde_json::from_str(&page.ok("social_getState", json!({})).await).unwrap();
    ppo_common::assert_json_eq!(Value::Object(put_together), state["state"]);

    assert_eq!(page.ok("social_sendMessage", json!({ "to": BOB, "text": "  hello  bob " })).await, OK);
    assert_eq!(page.ok("social_sendMessage", json!({ "to": 5, "text": "x" })).await, refused("That player is offline."));
    assert_eq!(page.ok("social_sendMessage", json!({ "to": BOB, "text": 5 })).await, refused("Nothing to send."));
    assert_eq!(page.ok("social_invite", json!({ "to": BOB })).await, r#"{"result":{"ok":true,"kind":"direct"}}"#);
    assert_eq!(page.ok("social_invite", json!({ "to": CAROL })).await, refused("That player is offline."));

    recorded.take();
    server.send(json!({ "type": "invite", "from": BOB, "kind": "direct", "connectCode": "BO#7" })).await;
    until(|| client.with_state(|s| s.invites.len() == 1)).await;
    let told = recorded.take();
    let event = told.iter().find(|(channel, _)| channel == "social_event").unwrap().1.clone();
    let id = event["event"]["invite"]["id"].as_str().unwrap().to_owned();
    let invite = json!({
        "id": id,
        "from": { "uid": BOB, "displayName": "bob", "connectCode": "BO#7" },
        "kind": "direct",
        "receivedAt": event["event"]["invite"]["receivedAt"],
    });
    assert_eq!(event.to_string(), json!({ "event": { "type": "invite", "invite": invite } }).to_string());
    assert_eq!(page.ok("social_answerInvite", json!({ "id": id, "accept": true })).await, OK);
    let answer = server.posts().pop().unwrap();
    ppo_common::assert_json_eq!((answer.path.as_str(), answer.body), ("/v1/social/invite/answer", Some(json!({ "from": BOB, "accept": true }))));
    assert_eq!(page.ok("social_answerInvite", json!({ "id": id, "accept": true })).await, refused("That invite has expired."));
    assert_eq!(page.ok("social_dismissInvite", json!({ "id": id })).await, SUCCESS);

    assert_eq!(page.ok("social_setIgnored", json!({ "uid": CAROL, "ignored": true })).await, SUCCESS);
    assert_eq!(read_hidden(&dir.join("Online")), [CAROL]);
    assert_eq!(
        page.ok("social_ignoredPlayers", json!({})).await,
        json!({ "players": [{ "uid": CAROL, "displayName": "cccccccc", "connectCode": "" }] }).to_string()
    );
    assert_eq!(page.ok("social_setIgnored", json!({ "uid": CAROL, "ignored": 0 })).await, SUCCESS);
    assert!(read_hidden(&dir.join("Online")).is_empty());

    assert_eq!(page.ok("social_sendFriendRequest", json!({ "to": 7 })).await, refused("Type a player's code."));
    assert_eq!(page.ok("social_sendFriendRequest", json!({ "to": "DA#2" })).await, refused("Something went wrong."));
    assert_eq!(page.ok("social_friendAction", json!({ "action": "befriend", "uid": DAVE })).await, refused("Unknown action."));
    for action in ["accept", "decline", "cancel", "remove"] {
        assert_eq!(page.ok("social_friendAction", json!({ "action": action, "uid": "nope" })).await, refused("Not a player."));
    }
    assert_eq!(page.ok("social_friendAction", json!({ "action": "accept", "uid": DAVE })).await, OK);
    assert_eq!(page.ok("social_friendAction", json!({ "action": "remove", "uid": DAVE })).await, refused("Not found"));
    assert_eq!(page.ok("social_dismissRequestPopup", json!({ "uid": DAVE })).await, SUCCESS);
    assert_eq!(page.ok("social_markRead", json!({ "uid": BOB })).await, SUCCESS);

    let err = page.invoke("social_setFeeds", json!({})).await.unwrap_err();
    assert_eq!(err.js_string(), "TypeError: Cannot read properties of undefined (reading 'rooms')");
    let err = page.invoke("social_setFeeds", json!({ "want": null })).await.unwrap_err();
    assert_eq!(err.js_string(), "TypeError: Cannot read properties of null (reading 'rooms')");
    let asked = || server.posts().iter().filter(|p| p.path == "/v1/social/feeds").count();
    let before = asked();
    assert_eq!(page.ok("social_setFeeds", json!({ "want": { "live": true } })).await, SUCCESS);
    until(|| asked() == before + 1).await;
    ppo_common::assert_json_eq!(server.posts().pop().unwrap().body, Some(json!({ "rooms": true, "live": true })));

    // The line sent is the conversation's: the history has nothing older; the messages list has it.
    assert_eq!(page.ok("social_history", json!({ "uid": BOB, "before": null })).await, r#"{"page":{"lines":[],"before":null}}"#);
    assert_eq!(page.ok("social_history", json!({ "uid": BOB })).await, r#"{"page":{"lines":[],"before":null}}"#);
    let list: Value = serde_json::from_str(&page.ok("social_conversations", json!({})).await).unwrap();
    let line = client.get_state().conversations[BOB].lines[0].clone();
    assert_eq!(
        list.to_string(),
        json!({ "conversations": [{
            "player": { "uid": BOB, "displayName": "bob", "connectCode": "BO#7" },
            "last": { "id": line.id, "own": true, "text": "hello bob", "at": line.at as i64 },
        }] })
        .to_string()
    );

    assert_eq!(page.ok("social_sendGlobal", json!({ "text": "hi all" })).await, OK);
    assert_eq!(page.ok("social_sendGlobal", json!({ "text": null })).await, refused("Nothing to send."));
    assert_eq!(page.ok("social_loadOlderGlobal", json!({})).await, SUCCESS);
    assert_eq!(page.ok("social_deleteGlobal", json!({ "id": 0 })).await, refused("Invalid message."));
    assert_eq!(page.ok("social_deleteGlobal", json!({ "id": "3" })).await, refused("Invalid message."));
    assert_eq!(page.ok("social_deleteGlobal", json!({ "id": 3 })).await, refused("Not found"));
    assert_eq!(page.ok("social_reportGlobal", json!({ "id": 1.5 })).await, refused("Invalid message."));
    assert_eq!(page.ok("social_reportGlobal", json!({ "id": 3 })).await, OK);
    assert_eq!(page.ok("social_reportDm", json!({ "uid": BOB, "lines": "x" })).await, refused("Invalid message."));
    assert_eq!(page.ok("social_reportDm", json!({ "uid": ME, "lines": [] })).await, refused("Invalid message."));
    assert_eq!(page.ok("social_reportDm", json!({ "uid": BOB, "lines": [] })).await, OK);
    ppo_common::assert_json_eq!(server.posts().pop().unwrap().body, Some(json!({ "from": BOB, "messages": [] })));

    assert_eq!(page.ok("social_disconnect", json!({})).await, SUCCESS);
    assert_eq!(client.get_state().status, ppo_social::types::SocialStatus::Off);
    // The identity key is the online folder's, the history is in the user data folder.
    assert!(dir.join("Online").join(IDENTITY_FILE).is_file());
    until(|| dir.join("chat-history").join(ME).join(BOB).is_dir()).await;
    let _ = std::fs::remove_dir_all(&dir);
}
