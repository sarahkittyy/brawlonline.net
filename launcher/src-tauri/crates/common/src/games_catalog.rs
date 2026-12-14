//! mm's games table, `server/config/games.json`, which `common/online_games.ts` and
//! `common/game_stages.ts` import. Not a file of the TypeScript: what their ports share. The file is
//! read at build time from where it is (no copy).

use serde::Deserialize;
use serde_json::{Map, Value};
use std::sync::OnceLock;

const GAMES_JSON: &str = include_str!("../../../../../server/config/games.json");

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
    pub codes: Option<Vec<String>>,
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
    ModeRuleset::deserialize(value).expect("server/config/games.json: a mode's ruleset")
}

/// `catalog.games`.
pub(crate) fn games() -> &'static [CatalogGame] {
    static GAMES: OnceLock<Vec<CatalogGame>> = OnceLock::new();
    GAMES.get_or_init(|| serde_json::from_str::<Catalog>(GAMES_JSON).expect("server/config/games.json").games)
}

/// `catalog.games.find((g) => g.id === id)`.
pub(crate) fn game(id: &str) -> Option<&'static CatalogGame> {
    games().iter().find(|g| g.id == id)
}

/// A text that JavaScript takes as true: one that is there and not empty.
pub(crate) fn truthy(text: &Option<String>) -> Option<&str> {
    text.as_deref().filter(|text| !text.is_empty())
}
