//! mm's games table from the server (`GET /v1/games`), in place of the copy the launcher was built with, so a new
//! release of a mod (its entry, its keys, `tables` naming the release whose launcher tables it keeps) reaches every
//! launcher once mm plays it (`pp-admin games publish`, no deploy) and needs no launcher release
//! (docs/design/mod-releases.md section 11).
//!
//! - At start, the copy kept from the last answer (`games-table.json` in the profile) is put in place at once
//!   (`ppo_common::games_catalog::install`), so a launcher started offline plays the table it last saw.
//! - Then the server's is asked for at once and every [`REFRESH`]. A table the launcher can play from that is not the
//!   one in place is put in place, kept, and sent to the page ([`GAMES_TABLE_EVENT`]); anything else is logged and the
//!   table in place stays.
//! - The page asks for the table in place at its start ([`GAMES_TABLE_GET`]), which waits for the first answer up to
//!   [`FIRST_ANSWER_WAIT`].

use crate::client::AccountsHttpClient;
use ppo_common::games_catalog;
use ppo_core::Scope;
use ppo_ipc::{Events, Registry};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::watch;

const LOG: Scope = Scope::new("games-table");

/// The page's `ipc_gamesTable` (launcher/src/common/games_table_ipc.ts): `{}` -> the table in place (JSON value).
pub const GAMES_TABLE_GET: &str = "gamesTable_get";
/// To the page: a new table was put in place (its JSON value).
pub const GAMES_TABLE_EVENT: &str = "games_table";
/// The file in the profile the last table the server gave is kept in.
pub const CACHE_FILE: &str = "games-table.json";
/// How often the server's table is asked for again. A new release is published to mm's table first and to Other
/// Games' catalog after this; a launcher left open takes it within this.
pub const REFRESH: Duration = Duration::from_secs(10 * 60);
/// How long the page's start waits for the server's first answer (the start waits 5 s for the account server too).
pub const FIRST_ANSWER_WAIT: Duration = Duration::from_secs(4);

/// Puts the table kept in `user_data` in place (when there is one the launcher can play from).
pub fn load_kept(user_data: &Path) {
    let path = user_data.join(CACHE_FILE);
    let Ok(json) = std::fs::read_to_string(&path) else {
        return;
    };
    match games_catalog::install(&json) {
        Ok(true) => LOG.info("the games table kept from the server is in place"),
        Ok(false) => {}
        Err(e) => LOG.warn(format!("{}: {e}; the built-in games table stays", path.display())),
    }
}

/// What one ask of the server did.
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    /// A table not in place was put in place.
    Changed,
    Same,
    /// No answer, or one the launcher cannot play from (logged).
    Failed,
}

/// Asks the server for its table once, puts it in place when it is new, and keeps it in `user_data`.
pub async fn ask(client: &AccountsHttpClient, user_data: &Path) -> Asked {
    let bytes = match client.games_table().await {
        Ok(bytes) => bytes,
        Err(e) => {
            LOG.warn(format!("GET /v1/games: {}", e.message()));
            return Asked::Failed;
        }
    };
    let Ok(json) = String::from_utf8(bytes) else {
        LOG.warn("GET /v1/games: not UTF-8");
        return Asked::Failed;
    };
    match games_catalog::install(&json) {
        Ok(changed) => {
            keep(user_data, &json);
            if changed {
                LOG.info("the server's games table is in place");
                Asked::Changed
            } else {
                Asked::Same
            }
        }
        Err(e) => {
            LOG.warn(format!("GET /v1/games: {e}; the games table in place stays"));
            Asked::Failed
        }
    }
}

/// Writes the table to the profile when it is not what is there (a temporary file, then renamed over it).
fn keep(user_data: &Path, json: &str) {
    let path = user_data.join(CACHE_FILE);
    if std::fs::read_to_string(&path).is_ok_and(|kept| kept == json) {
        return;
    }
    let tmp = user_data.join(format!("{CACHE_FILE}.tmp"));
    let written = ppo_common::fs_stat::create_dir_all(user_data)
        .and_then(|_| std::fs::write(&tmp, json))
        .and_then(|_| std::fs::rename(&tmp, &path));
    if let Err(e) = written {
        LOG.warn(format!("{}: {e}", path.display()));
    }
}

fn current_value() -> Value {
    serde_json::from_str(games_catalog::current_json()).unwrap_or(Value::Null)
}

/// Puts the kept table in place, registers [`GAMES_TABLE_GET`] and starts asking the server (in the tokio runtime).
pub fn setup(registry: &mut Registry, events: Events, client: AccountsHttpClient, user_data: PathBuf) {
    load_kept(&user_data);
    let (answered_tx, answered) = watch::channel(false);
    registry.handle_wire(GAMES_TABLE_GET, move |_payload: Value| {
        let mut answered = answered.clone();
        async move {
            let _ = tokio::time::timeout(FIRST_ANSWER_WAIT, answered.wait_for(|done| *done)).await;
            Ok(current_value())
        }
    });
    tokio::spawn(async move {
        loop {
            if ask(&client, &user_data).await == Asked::Changed {
                events.emit(GAMES_TABLE_EVENT, current_value());
            }
            let _ = answered_tx.send(true);
            tokio::time::sleep(REFRESH).await;
        }
    });
}
