//! mm's games table, which `online_games`, `game_stages` and `game_special` read: the copy the launcher was built with
//! (`server/config/games.json`, read at build time from where it is), until the server gives the one mm plays
//! (`GET /v1/games`, fetched by `ppo_accounts::games_table`): [`install`] puts that one in place for the whole process,
//! so a new release of a mod (a new entry, new keys, `tables` naming an older release's tables) needs no launcher
//! release (docs/design/mod-releases.md section 11).

use serde::Deserialize;
use serde_json::{Map, Value};
use std::sync::{OnceLock, RwLock};

/// The table the launcher was built with.
pub const BUILT_IN: &str = include_str!("../../../../../server/config/games.json");

/// What the launcher reads of a game in mm's table (the `CatalogGame` types of both files).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CatalogGame {
    pub id: String,
    pub name: String,
    pub folder: String,
    pub online_name: Option<String>,
    pub theme_color: Option<String>,
    pub catalog_id: Option<String>,
    pub catalog_release: Option<String>,
    pub modes: Option<Vec<String>>,
    pub ladder: Option<String>,
    /// An older release kept for its replays: not a game to switch to.
    #[serde(default)]
    pub retired: bool,
    /// The release whose launcher tables it uses (stages, fighters, Special words, netplay stage select), by id;
    /// None: its own ([`tables_of`]).
    pub tables: Option<String>,
    pub codes: Option<Vec<String>>,
    /// (read by ppo-dolphin-mods' plus_family from the same table: checked here)
    #[allow(dead_code)]
    pub own_launcher: Option<bool>,
    /// (likewise: it boots P+'s Offline Launcher, online too)
    #[allow(dead_code)]
    pub offline_boot: Option<bool>,
    pub starters: Option<Vec<u32>>,
    pub counterpicks: Option<Vec<u32>>,
    /// By mode, in the file's order.
    pub rulesets: Option<Map<String, Value>>,
    pub layout: Option<Layout>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Layout {
    pub hazards: Option<Vec<i32>>,
}

/// A mode's rules of a game (`rulesets.<mode>`).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModeRuleset {
    pub stages: Option<Vec<u32>>,
    pub starters: Option<Vec<u32>>,
    pub rules: Option<ModeRules>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModeRules {
    pub hazard_stages: Option<Vec<u32>>,
    pub auto_l_cancel: Option<bool>,
}

#[derive(Deserialize)]
struct Catalog {
    games: Vec<CatalogGame>,
}

impl CatalogGame {
    /// `g.rulesets?.<mode>`.
    pub fn ruleset(&self, mode: &str) -> Option<ModeRuleset> {
        self.rulesets.as_ref()?.get(mode).map(mode_ruleset)
    }

    /// `Object.values(g.rulesets ?? {})`.
    pub fn mode_rulesets(&self) -> Vec<ModeRuleset> {
        self.rulesets.iter().flat_map(|modes| modes.values()).map(mode_ruleset).collect()
    }
}

fn mode_ruleset(value: &Value) -> ModeRuleset {
    // (every table in place was checked: `parse`)
    ModeRuleset::deserialize(value).expect("games table: a mode's ruleset")
}

/// One games table and what is made of it (each made once per table).
pub(crate) struct Table {
    /// The table as JSON (the file, or the server's answer), and as a value (two answers are one table when their
    /// values are equal).
    pub json: String,
    pub value: Value,
    pub games: Vec<CatalogGame>,
    /// `online_games::online_games` of this table.
    pub online: OnceLock<Vec<crate::online_games::OnlineGame>>,
}

/// A table the launcher can play from: JSON with a `games` list whose first entry is Project+ (`pplus`), every entry
/// of the shape above with its modes' rulesets readable, and every `tables` naming another entry that has its own.
fn parse(json: &str) -> Result<Table, String> {
    let value: Value = serde_json::from_str(json).map_err(|e| format!("not JSON: {e}"))?;
    let catalog = Catalog::deserialize(&value).map_err(|e| format!("not a games table: {e}"))?;
    let games = catalog.games;
    match games.first() {
        Some(g) if g.id == crate::online_games::PPLUS_ONLINE_GAME => {}
        _ => return Err("the games table does not start with Project+".into()),
    }
    for g in &games {
        for value in g.rulesets.iter().flat_map(|modes| modes.values()) {
            ModeRuleset::deserialize(value).map_err(|e| format!("{}: a mode's ruleset: {e}", g.id))?;
        }
        if let Some(t) = &g.tables {
            let to = games.iter().find(|o| &o.id == t);
            // (never Project+'s: a mod on P+'s tables would be taken for P+)
            if t == &g.id || t == &games[0].id || !to.is_some_and(|o| o.tables.is_none()) {
                return Err(format!("{}: tables {t:?} is not another entry's id", g.id));
            }
        }
    }
    Ok(Table { json: json.to_owned(), value, games, online: OnceLock::new() })
}

/// The table in place. Each table put in place is kept for the rest of the process (`&'static`): what was read of
/// one stays valid, and a table changes only with a server deploy.
static CURRENT: RwLock<Option<&'static Table>> = RwLock::new(None);

pub(crate) fn table() -> &'static Table {
    if let Some(t) = *CURRENT.read().unwrap_or_else(|e| e.into_inner()) {
        return t;
    }
    let mut current = CURRENT.write().unwrap_or_else(|e| e.into_inner());
    *current.get_or_insert_with(|| Box::leak(Box::new(parse(BUILT_IN).expect("server/config/games.json"))))
}

/// Puts this games table in place of the one the launcher plays from, if it is one it can play from and not the one in
/// place: true when it changed. A table it cannot read is an error, and the one in place stays.
pub fn install(json: &str) -> Result<bool, String> {
    let parsed = parse(json)?;
    if table().value == parsed.value {
        return Ok(false);
    }
    let mut slot = CURRENT.write().unwrap_or_else(|e| e.into_inner());
    if slot.is_some_and(|t| t.value == parsed.value) {
        return Ok(false);
    }
    *slot = Some(Box::leak(Box::new(parsed)));
    Ok(true)
}

/// Whether this JSON is a games table the launcher can play from ([`install`] would take it).
pub fn readable(json: &str) -> Result<(), String> {
    parse(json).map(|_| ())
}

/// The table in place, as JSON (the page reads the same one).
pub fn current_json() -> &'static str {
    &table().json
}

/// `catalog.games`.
pub(crate) fn games() -> &'static [CatalogGame] {
    &table().games
}

/// `catalog.games.find((g) => g.id === id)`.
pub(crate) fn game(id: &str) -> Option<&'static CatalogGame> {
    games().iter().find(|g| g.id == id)
}

/// The id whose launcher tables a game uses: its entry's `tables`, else its own.
pub fn tables_of(id: &str) -> &str {
    match game(id).and_then(|g| g.tables.as_deref()) {
        Some(tables) => tables,
        None => id,
    }
}

/// Whether the table has this mod (not Project+).
pub fn is_mod(id: &str) -> bool {
    id != crate::online_games::PPLUS_ONLINE_GAME && game(id).is_some()
}

/// A text that JavaScript takes as true: one that is there and not empty.
pub(crate) fn truthy(text: &Option<String>) -> Option<&str> {
    text.as_deref().filter(|text| !text.is_empty())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The built-in table with `edit` done to its JSON value.
    pub(crate) fn edited(edit: impl FnOnce(&mut Value)) -> String {
        let mut v: Value = serde_json::from_str(BUILT_IN).unwrap();
        edit(&mut v);
        v.to_string()
    }

    #[test]
    fn takes_only_a_table_it_can_play_from() {
        assert!(readable(BUILT_IN).is_ok());
        assert!(readable("[]").is_err());
        assert!(readable(r#"{"games": []}"#).is_err());
        let no_pplus = edited(|v| {
            v["games"].as_array_mut().unwrap().remove(0);
        });
        assert!(readable(&no_pplus).unwrap_err().contains("Project+"));
        let bad_rules = edited(|v| v["games"][2]["rulesets"]["ranked"] = serde_json::json!({"stages": "all"}));
        assert!(readable(&bad_rules).unwrap_err().contains("ruleset"));
        for bad in ["nothing-1.0", "pplus", "cobalt-1.35.2"] {
            let bad_tables = edited(|v| v["games"][2]["tables"] = serde_json::json!(bad));
            assert!(readable(&bad_tables).unwrap_err().contains("tables"), "{bad}");
        }
        // A field the launcher does not know is left alone (a newer server's).
        let newer = edited(|v| v["games"][2]["somethingNew"] = serde_json::json!([1, 2]));
        assert!(readable(&newer).is_ok());
    }

    #[test]
    fn a_release_uses_the_tables_it_names() {
        assert_eq!(tables_of("cobalt-1.35.2"), "cobalt-1.35");
        assert_eq!(tables_of("cobalt-1.35"), "cobalt-1.35");
        assert_eq!(tables_of("gone-9.9"), "gone-9.9");
    }
}
