//! The accounts endpoints.

use crate::accounts_manager::AccountsManager;
use crate::client::AccountsHttpClient;
use crate::config::{resolve_service_urls, service_urls_value};
use crate::ipc::*;
use crate::safe_storage::SafeStorage;
use crate::session_store::{Cipher, SessionStore};
use crate::types::{result_value, BrowseRulesetsQuery, ChangelogPageQuery, Js, LeaderboardQuery, MatchHistoryQuery};
use ppo_common::constants::app_version;
use ppo_common::js_payload;
use ppo_common::product::{ServiceUrls, PRODUCT_SLUG};
use ppo_core::{AppInfo, Platform, Scope};
use ppo_ipc::{Events, Registry};
use serde_json::Value;
use std::sync::Arc;

const LOG: Scope = Scope::new("accounts");

/// What the accounts take from the rest of the launcher.
pub struct AccountsSetup {
    /// The app: its name (the Keychain item is named after it on macOS), its platform and the
    /// profile folder, where `sessions.json` and (on Windows) the key's `Local State` are.
    pub app: AppInfo,
    /// The environment (`ppo_common::test_mode::process_env`): the service URLs' overrides.
    pub env: Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    /// Whether the test mode is on.
    pub test_mode_active: bool,
}

/// What [`setup`] returns.
pub struct Accounts {
    pub accounts_manager: AccountsManager,
    pub service_urls: ServiceUrls,
}

/// `payload.uid`, as the key the sessions are kept under.
fn uid(payload: &Value) -> String {
    Js::field(payload, "uid").to_js_string()
}

fn f(payload: &Value, key: &str) -> Js {
    Js::field(payload, key)
}

/// Registers the 53 endpoints of ipc.ts. `events` is not used: the accounts send the page nothing.
///
/// On Windows this reads the profile's encryption key, and makes it when the profile has none
/// (see [`crate::safe_storage::windows`]).
pub fn setup(registry: &mut Registry, _events: Events, deps: AccountsSetup) -> Accounts {
    let urls = resolve_service_urls(&*deps.env);
    LOG.info(format!("Accounts API: {}", urls.accounts_api));
    let client = AccountsHttpClient::new(urls.accounts_api.clone(), format!("{PRODUCT_SLUG}-launcher/{}", app_version()));
    // macOS test mode runs on a mock keychain, whose key is not the same from one
    // start to the next: every token it encrypted failed to decrypt at the next start, so a staging
    // Mac client was logged out each time. There the tokens are kept as they are (`plain:`), as on a
    // system without encryption.
    let mock_keychain = deps.test_mode_active && deps.app.platform == Platform::Mac;
    let cipher: Option<Arc<dyn Cipher>> =
        if mock_keychain { None } else { Some(Arc::new(SafeStorage::for_app(&deps.app.name, &deps.app.paths.user_data))) };
    let sessions = Arc::new(SessionStore::new(SessionStore::default_path(&deps.app.paths.user_data), cipher));
    sessions.load_sync();
    let manager = AccountsManager::new(client, sessions);

    // `first, |m, p| call`: the endpoint's handler, with the manager and the payload. `first` is the
    // first field the handler reads: no payload or null is the TypeError naming it ("Cannot
    // destructure property ..."). A BigInt in the payload is an error after the handler ran (the
    // payload's JSON check after the handler, js_payload::hashed, fails).
    macro_rules! endpoint {
        ($channel:expr, $first:expr, |$m:ident, $p:ident| $call:expr) => {{
            let manager = manager.clone();
            registry.handle_wire($channel, move |$p: Value| {
                let $m = manager.clone();
                async move {
                    let payload = js_payload::of(&$p);
                    let first: Option<&str> = $first;
                    if let Some(key) = first {
                        js_payload::destructure(&payload, key)?;
                    }
                    let result = $call.await;
                    js_payload::hashed(&payload, result_value(&result))
                }
            });
        }};
    }

    endpoint!(ACCOUNTS_SIGN_UP, Some("req"), |m, p| m.sign_up(&f(&p, "req")));
    endpoint!(ACCOUNTS_LOGIN, Some("email"), |m, p| m.login(&f(&p, "email"), &f(&p, "password")));
    endpoint!(ACCOUNTS_LOGOUT, Some("uid"), |m, p| m.logout(&uid(&p)));
    endpoint!(ACCOUNTS_HAS_SESSION, Some("uid"), |m, p| m.has_session(&uid(&p)));
    endpoint!(ACCOUNTS_ME, Some("uid"), |m, p| m.me(&uid(&p)));
    endpoint!(ACCOUNTS_RESEND_VERIFICATION, Some("uid"), |m, p| m.resend_verification(&uid(&p)));
    endpoint!(ACCOUNTS_CHANGE_EMAIL, Some("uid"), |m, p| m.change_email(&uid(&p), &f(&p, "email")));
    endpoint!(ACCOUNTS_REQUEST_PASSWORD_RESET, Some("email"), |m, p| m.request_password_reset(&f(&p, "email")));
    endpoint!(ACCOUNTS_INIT_NETPLAY, Some("uid"), |m, p| m.init_netplay(&uid(&p), &f(&p, "codeStart")));
    endpoint!(ACCOUNTS_RENAME, Some("uid"), |m, p| m.rename(&uid(&p), &f(&p, "displayName")));
    endpoint!(ACCOUNTS_PUBLIC_USER, Some("uid"), |m, p| m.public_user(&uid(&p), &f(&p, "game")));
    endpoint!(ACCOUNTS_PROFILE, Some("id"), |m, p| m.profile(&f(&p, "id"), &f(&p, "game")));
    endpoint!(ACCOUNTS_UPDATE_PROFILE, Some("uid"), |m, p| m.update_profile(&uid(&p), &f(&p, "update")));
    endpoint!(ACCOUNTS_LAUNCHER_SETTINGS, None, |m, _p| m.launcher_settings());
    endpoint!(ACCOUNTS_COOLDOWN_NOTICE, Some("uid"), |m, p| m.cooldown_notice(&uid(&p)));
    endpoint!(ACCOUNTS_DISMISS_COOLDOWN_NOTICE, Some("uid"), |m, p| m.dismiss_cooldown_notice(&uid(&p)));
    endpoint!(ACCOUNTS_TWITCH_LINK, Some("uid"), |m, p| m.twitch_link(&uid(&p)));
    endpoint!(ACCOUNTS_TWITCH_CONNECT, Some("uid"), |m, p| m.twitch_connect(&uid(&p)));
    endpoint!(ACCOUNTS_TWITCH_DISCONNECT, Some("uid"), |m, p| m.twitch_disconnect(&uid(&p)));
    endpoint!(ACCOUNTS_TWITCH_STREAMS, Some("uid"), |m, p| m.twitch_streams(&uid(&p)));
    endpoint!(ACCOUNTS_DISCORD_LINK, Some("uid"), |m, p| m.discord_link(&uid(&p)));
    endpoint!(ACCOUNTS_DISCORD_CONNECT, Some("uid"), |m, p| m.discord_connect(&uid(&p)));
    endpoint!(ACCOUNTS_DISCORD_DISCONNECT, Some("uid"), |m, p| m.discord_disconnect(&uid(&p)));
    endpoint!(ACCOUNTS_LEADERBOARD, Some("limit"), |m, p| m.leaderboard(&LeaderboardQuery {
        limit: f(&p, "limit"),
        after: f(&p, "after"),
        from: f(&p, "from"),
        q: f(&p, "q"),
        game: f(&p, "game"),
    }));
    endpoint!(ACCOUNTS_MATCH_HISTORY, Some("uid"), |m, p| m.match_history(
        &uid(&p),
        &MatchHistoryQuery {
            mode: f(&p, "mode"),
            limit: f(&p, "limit"),
            before: f(&p, "before"),
            opponent: f(&p, "opponent"),
            matches: f(&p, "matches"),
        }
    ));
    endpoint!(ACCOUNTS_FRIENDS_LEADERBOARD, Some("uid"), |m, p| m.friends_leaderboard(&uid(&p), &f(&p, "game")));
    endpoint!(ACCOUNTS_RANK_COUNTS, Some("game"), |m, p| m.rank_counts(&f(&p, "game")));
    endpoint!(ACCOUNTS_OPPONENTS, Some("uid"), |m, p| m.opponents(&uid(&p), &f(&p, "q")));
    endpoint!(ACCOUNTS_ROOMS, Some("uid"), |m, p| m.rooms(&uid(&p)));
    endpoint!(ACCOUNTS_SET_ROOM_NAME, Some("uid"), |m, p| m.set_room_name(&uid(&p), &f(&p, "kind"), &f(&p, "name")));
    endpoint!(ACCOUNTS_START_SEARCH, Some("uid"), |m, p| m.start_search(&uid(&p), &f(&p, "mode"), &f(&p, "games")));
    endpoint!(ACCOUNTS_CANCEL_SEARCH, Some("uid"), |m, p| m.cancel_search(&uid(&p)));
    endpoint!(ACCOUNTS_SEARCH_STATUS, Some("uid"), |m, p| m.search_status(&uid(&p)));
    endpoint!(ACCOUNTS_ADMIN_PLAYERS, Some("uid"), |m, p| m.admin_players(&uid(&p), &f(&p, "q")));
    endpoint!(ACCOUNTS_ADMIN_USER, Some("uid"), |m, p| m.admin_user(&uid(&p), &f(&p, "target")));
    endpoint!(ACCOUNTS_ADMIN_SET_MUTED, Some("uid"), |m, p| m.admin_set_muted(&uid(&p), &f(&p, "target"), &f(&p, "muted")));
    endpoint!(ACCOUNTS_ADMIN_SET_BANNED, Some("uid"), |m, p| m.admin_set_banned(&uid(&p), &f(&p, "target"), &f(&p, "banned")));
    endpoint!(ACCOUNTS_ADMIN_UPDATE_USER, Some("uid"), |m, p| m.admin_update_user(&uid(&p), &f(&p, "target"), &f(&p, "update")));
    endpoint!(ACCOUNTS_ADMIN_CODE_OWNER, Some("uid"), |m, p| m.admin_code_owner(&uid(&p), &f(&p, "code")));
    endpoint!(ACCOUNTS_ADMIN_RENAME_ROOM, Some("uid"), |m, p| m.admin_rename_room(&uid(&p), &f(&p, "code"), &f(&p, "name")));
    endpoint!(ACCOUNTS_ADMIN_MODS, Some("uid"), |m, p| m.admin_mods(&uid(&p)));
    endpoint!(ACCOUNTS_ADMIN_SAVE_MOD, Some("uid"), |m, p| m.admin_save_mod(&uid(&p), &f(&p, "id"), &f(&p, "edit")));
    endpoint!(ACCOUNTS_ADMIN_DELETE_MOD, Some("uid"), |m, p| m.admin_delete_mod(&uid(&p), &f(&p, "id")));
    endpoint!(ACCOUNTS_ADMIN_UPLOAD_MOD_FILE, Some("uid"), |m, p| m.admin_upload_mod_file(&uid(&p), &f(&p, "path").to_js_string()));
    endpoint!(ACCOUNTS_TOURNAMENT, Some("uid"), |m, p| m.tournament(&f(&p, "uid"), &f(&p, "method"), &f(&p, "path"), &f(&p, "body")));
    endpoint!(ACCOUNTS_MOD_ROOM, Some("uid"), |m, p| m.mod_room(&uid(&p), &f(&p, "code").to_js_string()));
    endpoint!(ACCOUNTS_RULESET, Some("code"), |m, p| m.ruleset(&f(&p, "code")));
    endpoint!(ACCOUNTS_LATEST_CHANGELOG, None, |m, _p| m.latest_changelog());
    endpoint!(ACCOUNTS_CHANGELOGS, Some("limit"), |m, p| m.changelogs(&ChangelogPageQuery {
        limit: f(&p, "limit"),
        before: f(&p, "before"),
        after: f(&p, "after"),
        emissary: f(&p, "emissary"),
    }));
    endpoint!(ACCOUNTS_BROWSE_RULESETS, Some("q"), |m, p| m.browse_rulesets(&BrowseRulesetsQuery {
        q: f(&p, "q"),
        game: f(&p, "game"),
        limit: f(&p, "limit"),
        after: f(&p, "after"),
    }));
    endpoint!(ACCOUNTS_MY_RULESETS, Some("uid"), |m, p| m.my_rulesets(&uid(&p)));
    endpoint!(ACCOUNTS_RECENT_RULESETS, Some("uid"), |m, p| m.recent_rulesets(&uid(&p)));
    endpoint!(ACCOUNTS_PUBLISH_RULESET, Some("uid"), |m, p| m.publish_ruleset(&uid(&p), &f(&p, "req")));
    endpoint!(ACCOUNTS_SET_RULESET_HIDDEN, Some("uid"), |m, p| m.set_ruleset_hidden(&uid(&p), &f(&p, "code"), &f(&p, "hidden")));
    endpoint!(ACCOUNTS_CREATE_RULESET_DRAFT, Some("uid"), |m, p| m.create_ruleset_draft(&uid(&p), &f(&p, "req")));
    endpoint!(ACCOUNTS_UPDATE_RULESET_DRAFT, Some("uid"), |m, p| m.update_ruleset_draft(&uid(&p), &f(&p, "id"), &f(&p, "req")));
    endpoint!(ACCOUNTS_DELETE_RULESET_DRAFT, Some("uid"), |m, p| m.delete_ruleset_draft(&uid(&p), &f(&p, "id")));
    endpoint!(ACCOUNTS_REMEMBERED_RULESET, Some("uid"), |m, p| m.remembered_ruleset(&uid(&p)));
    endpoint!(ACCOUNTS_SET_REMEMBERED_RULESET, Some("uid"), |m, p| m.set_remembered_ruleset(&uid(&p), &f(&p, "code")));
    let answer = service_urls_value(&urls);
    registry.handle_wire(ACCOUNTS_SERVICE_URLS, move |raw: Value| {
        let answer = answer.clone();
        async move { js_payload::hashed(&js_payload::of(&raw), answer) }
    });

    Accounts { accounts_manager: manager, service_urls: urls }
}
