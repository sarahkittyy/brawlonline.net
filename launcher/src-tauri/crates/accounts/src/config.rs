//! The service URLs: the defaults, and the environment's overrides.

use ppo_common::js;
use ppo_common::product::{default_service_urls, ServiceUrls};

/// Runtime overrides for the service hosts:
///
/// - `PPO_ACCOUNTS_URL`  accounts API base URL, e.g. `http://127.0.0.1:8080` for a local server
/// - `PPO_WEBSITE_URL`   website base URL (defaults to the accounts URL)
/// - `PPO_MM_HOST`       matchmaking host
/// - `PPO_UPDATES_URL`   launcher update feed
///
/// `env` is `process.env` (`ppo_common::test_mode::process_env`, or a map's lookup in tests).
pub fn resolve_service_urls(env: &dyn Fn(&str) -> Option<String>) -> ServiceUrls {
    // value && value.trim() !== "" ? value.trim().replace(/\/+$/, "") : undefined
    let read = |name: &str| -> Option<String> {
        let value = env(name)?;
        let trimmed = js::trim(&value);
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.trim_end_matches('/').to_owned())
        }
    };
    let defaults = default_service_urls();
    let accounts_api = read("PPO_ACCOUNTS_URL").unwrap_or(defaults.accounts_api);
    // (an override that is only slashes reads as "": it is the accounts URL, and the website stays the default)
    let overridden = read("PPO_ACCOUNTS_URL").is_some_and(|url| !url.is_empty());
    ServiceUrls {
        website: read("PPO_WEBSITE_URL").unwrap_or_else(|| if overridden { accounts_api.clone() } else { defaults.website }),
        accounts_api,
        matchmaking_host: read("PPO_MM_HOST").unwrap_or(defaults.matchmaking_host),
        launcher_updates: read("PPO_UPDATES_URL").unwrap_or(defaults.launcher_updates),
    }
}

/// The URLs as `resolveServiceUrls` writes them: its object's keys in its order, which is what the
/// page gets from `accounts_serviceUrls`.
pub fn service_urls_value(urls: &ServiceUrls) -> serde_json::Value {
    let mut out = serde_json::Map::new();
    out.insert("accountsApi".into(), urls.accounts_api.clone().into());
    out.insert("website".into(), urls.website.clone().into());
    out.insert("matchmakingHost".into(), urls.matchmaking_host.clone().into());
    out.insert("launcherUpdates".into(), urls.launcher_updates.clone().into());
    serde_json::Value::Object(out)
}
