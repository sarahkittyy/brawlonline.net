//! The games the whole client can switch to.

use crate::games_catalog::{self, truthy};
use crate::product::PRODUCT_NAME;
use serde::Serialize;

/// The games the whole client can switch to (the logo's menu, docs/design/pplus-mods.md §8):
/// Project+, and the mods of it in mm's games table (server/config/games.json) that have an
/// `onlineName`. The id is mm's (`cobalt-1.34`); Project+'s is `pplus`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineGame {
    pub id: String,
    /// The name the menu and the sidebar show ("Cobalt Online").
    pub online_name: String,
    /// The build's own name ("Cobalt 1.34").
    pub name: String,
    /// The game's colour (`themeColor`, "#rrggbb"): its chips are filled with it when ticked. The launcher's own colour
    /// does not follow the game (it did, and changing it with the chips was odd). None for Project+.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_color: Option<String>,
    /// Its id in Other Games' catalog (`cobalt-x`): downloaded from there while switched to it. None for Project+.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub catalog_id: Option<String>,
    /// It has the 2v2 queue (mm's `twos` mode; a mod plays it only when its `modes` list it).
    pub twos: bool,
    /// It has Ranked (mm's `ranked` mode), and so a ladder of its own.
    pub ranked: bool,
    /// The Ranked ladder it plays on, when it is an older release's (mm's `ladder`: a new release of a mod keeps its
    /// ratings and leaderboard).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ladder: Option<String>,
}

pub const PPLUS_ONLINE_GAME: &str = "pplus";

/// `ONLINE_GAMES`.
pub fn online_games() -> &'static [OnlineGame] {
    // (made once per games table: games_catalog::install puts the server's in place)
    games_catalog::table().online.get_or_init(|| {
        let mut games = vec![OnlineGame {
            id: PPLUS_ONLINE_GAME.to_owned(),
            online_name: PRODUCT_NAME.to_owned(),
            name: "Project+".to_owned(),
            theme_color: None,
            catalog_id: None,
            twos: true,
            ranked: true,
            ladder: None,
        }];
        for g in games_catalog::games() {
            let Some(online_name) = truthy(&g.online_name) else {
                continue;
            };
            if g.id == PPLUS_ONLINE_GAME || g.retired {
                continue;
            }
            let has_mode = |mode: &str| g.modes.as_ref().is_some_and(|modes| modes.iter().any(|m| m == mode));
            games.push(OnlineGame {
                id: g.id.clone(),
                online_name: online_name.to_owned(),
                name: g.name.clone(),
                theme_color: g.theme_color.clone(),
                catalog_id: g.catalog_id.clone(),
                twos: has_mode("twos"),
                ranked: has_mode("ranked"),
                ladder: truthy(&g.ladder).map(str::to_owned),
            });
        }
        games
    })
}

/// The game with this id; for a release of a mod the table has since retired (the setting from before the server's
/// table took a newer release: games_catalog), the release of its catalog game the menu has; Project+ for any other id
/// the menu has not.
pub fn online_game(id: Option<&str>) -> &'static OnlineGame {
    let games = online_games();
    let Some(id) = id else {
        return &games[0];
    };
    if let Some(g) = games.iter().find(|g| g.id == id) {
        return g;
    }
    let catalog_id = games_catalog::game(id).and_then(|g| truthy(&g.catalog_id));
    catalog_id.and_then(|c| games.iter().find(|g| g.catalog_id.as_deref() == Some(c))).unwrap_or(&games[0])
}

/// The `game` the servers take for it (`?game=` on the Ranked endpoints): its ladder (mm's `ladder`, else its id);
/// none for Project+.
pub fn ranked_game_param(id: Option<&str>) -> Option<&'static str> {
    let g = online_game(id);
    if g.id == PPLUS_ONLINE_GAME {
        None
    } else {
        Some(g.ladder.as_deref().unwrap_or(&g.id))
    }
}

/// What [`build_catalog_release`] gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildCatalogRelease {
    pub catalog_id: String,
    pub release: Option<String>,
}

/// Where a build of mm's games table comes from in Other Games' catalog: its game there and the catalog's release it
/// is (none: whichever is the catalog's newest). None for a build the catalog has not (Project+, P+ Ex).
pub fn build_catalog_release(id: &str) -> Option<BuildCatalogRelease> {
    let g = games_catalog::game(id)?;
    let catalog_id = truthy(&g.catalog_id)?;
    Some(BuildCatalogRelease { catalog_id: catalog_id.to_owned(), release: g.catalog_release.clone() })
}

/// The name of a build of mm's games table by its id ("Project+ Ex 1.8"), whether or not the client can switch to it;
/// None for an id it has not (a newer server's).
pub fn build_name(id: &str) -> Option<&'static str> {
    games_catalog::game(id).map(|g| g.name.as_str())
}

/// The builds of mm's games table that are the same game as this one (its catalog game's releases: Cobalt 1.34 and
/// 1.35), this one first; just this one for a game the catalog has not (Project+, P+ Ex).
pub fn same_game_ids(id: &str) -> Vec<String> {
    let mut ids = vec![id.to_owned()];
    if let Some(release) = build_catalog_release(id) {
        let others = games_catalog::games().iter().filter(|g| g.id != id && g.catalog_id.as_deref() == Some(&release.catalog_id));
        ids.extend(others.map(|g| g.id.clone()));
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn lists_project_plus_first_then_the_games_mms_table_names_for_the_menu() {
        let listed: Vec<(&str, &str)> = online_games().iter().map(|g| (g.id.as_str(), g.online_name.as_str())).collect();
        assert_eq!(
            listed,
            [
                ("pplus", PRODUCT_NAME),
                ("cobalt-1.35.2", "Cobalt Online"),
                ("rex-0.5", "REX Online"),
                ("rplus-2027.01.01", "R+ Online"),
                ("vbrawl-v4", "Brawl Online"),
                ("combo-1.2.1", "Combo Mode Online"),
                ("minus-5.1.5", "Brawl Minus Online"),
            ]
        );
    }

    #[test]
    fn reads_an_unknown_id_as_project_plus_whose_ranked_takes_no_game_parameter() {
        assert_eq!(online_game(Some("gone-9.9")).id, "pplus");
        assert_eq!(online_game(None).id, "pplus");
        assert_eq!(ranked_game_param(Some("pplus")), None);
        assert_eq!(ranked_game_param(Some("gone-9.9")), None);
        assert_eq!(ranked_game_param(Some("rex-0.5")), Some("rex-0.5"));
        // A new release of a mod plays on its first release's ladder; a retired release (a setting kept from before the
        // table took the new one) is read as the release of its mod the menu has.
        assert_eq!(ranked_game_param(Some("cobalt-1.35.2")), Some("cobalt-1.34"));
        assert_eq!(online_game(Some("cobalt-1.34")).id, "cobalt-1.35.2");
        assert_eq!(online_game(Some("cobalt-1.35")).id, "cobalt-1.35.2");
        assert_eq!(ranked_game_param(Some("cobalt-1.35")), Some("cobalt-1.34"));
        // R+ (2026-12-10) is REX Raturdays TE renamed: its Ranked is Raturdays'.
        assert_eq!(ranked_game_param(Some("rplus-2027.01.01")), Some("rex-raturdays-1.2.0"));
        assert_eq!(online_game(Some("rex-raturdays-1.2.0")).id, "rplus-2027.01.01");
        // P+ Ex is in the table but in no catalog: Project+.
        assert_eq!(online_game(Some("pex-1.8")).id, "pplus");
    }

    #[test]
    fn gives_the_mods_their_own_colour_their_games_download_and_the_modes_mms_table_lists_each_games_switch() {
        let listed: Vec<Value> =
            online_games().iter().map(|g| json!([g.id, g.theme_color, g.catalog_id, g.twos, g.ranked])).collect();
        crate::assert_json_eq!(
            json!(listed),
            json!([
                ["pplus", null, null, true, true],
                ["cobalt-1.35.2", "#058eaf", "cobalt-x", true, true],
                ["rex-0.5", "#7b55bc", "rex", true, true],
                ["rplus-2027.01.01", "#00b0a0", "rex-raturdays-te", true, true],
                ["vbrawl-v4", "#b8343a", "vbrawl", true, true],
                ["combo-1.2.1", "#00b471", "combo-mode", true, true],
                ["minus-5.1.5", "#8a3ffc", "brawl-minus", true, true],
            ])
        );
        // Every build's name, also one the client can't switch to.
        assert_eq!(build_name("pex-1.8"), Some("Project+ Ex 1.8"));
        assert_eq!(build_name("gone-9.9"), None);
    }

    /// tests/golden/online_games.json: every function of the file for every id of mm's table and some it has not.
    #[test]
    fn golden_online_games() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/online_games.json")).unwrap();
        assert_eq!(serde_json::to_string(online_games()).unwrap(), golden["ONLINE_GAMES"][0].to_string());
        let ids = golden["onlineGames"].as_array().unwrap();
        for case in ids {
            let id = case["id"].as_str();
            assert_eq!(serde_json::to_string(online_game(id)).unwrap(), case["onlineGame"].to_string(), "{case}");
            crate::assert_json_eq!(json!(ranked_game_param(id)), case["rankedGameParam"], "{case}");
            if let Some(id) = id {
                crate::assert_json_eq!(json!(build_catalog_release(id)), case["buildCatalogRelease"], "{case}");
                crate::assert_json_eq!(json!(build_name(id)), case["buildName"], "{case}");
                crate::assert_json_eq!(json!(same_game_ids(id)), case["sameGameIds"], "{case}");
            }
        }
        assert!(ids.len() >= 15, "{}", ids.len());
    }
}
