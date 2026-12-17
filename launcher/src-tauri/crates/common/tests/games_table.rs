//! games_catalog::install: the server's games table (mm's, GET /v1/games) taking the place of the one built in, as a new
//! release of a mod does with no new launcher. In a test program of its own: the table is the whole program's.

use ppo_common::game_special::pplus_special;
use ppo_common::game_stages::{game_competitive_lists, game_stage_pages, GameRef};
use ppo_common::games_catalog::{current_json, install, tables_of, BUILT_IN};
use ppo_common::online_games::{online_game, online_games, ranked_game_param, same_game_ids};
use serde_json::{json, Value};

/// The built-in table with a Cobalt 1.36 that plays 1.35's tables, and 1.35.2 retired.
fn with_a_new_cobalt() -> String {
    let mut table: Value = serde_json::from_str(BUILT_IN).unwrap();
    let games = table["games"].as_array_mut().unwrap();
    let at = games.iter().position(|g| g["id"] == "cobalt-1.35.2").unwrap();
    let mut new = games[at].clone();
    games[at]["retired"] = json!(true);
    games[at]["catalogRelease"] = json!("1.35.2");
    new["id"] = json!("cobalt-1.36");
    new["name"] = json!("Cobalt 1.36");
    new["codes"] = json!(["00000000000000000000000000000001", "00000000000000000000000000000002"]);
    games.insert(at, new);
    table.to_string()
}

#[test]
fn a_new_release_from_the_server_plays_with_the_tables_it_names() {
    let menu_before = online_games();
    let pages_before = game_stage_pages(GameRef::Id("cobalt-1.35.2"));
    assert!(pages_before.is_some());
    assert_eq!(online_game(Some("cobalt-1.36")).id, "pplus");

    assert!(install("{\"games\": 3}").is_err());
    assert_eq!(current_json(), BUILT_IN, "a table it can't read leaves the one it has");

    let table = with_a_new_cobalt();
    assert_eq!(install(&table), Ok(true));
    assert_eq!(install(&table), Ok(false), "the same table again changes nothing");
    assert_eq!(current_json(), table);

    let listed: Vec<&str> = online_games().iter().map(|g| g.id.as_str()).collect();
    assert!(listed.contains(&"cobalt-1.36") && !listed.contains(&"cobalt-1.35.2"), "{listed:?}");
    // A player switched to the release now retired is on the new one, on the same ladder.
    assert_eq!(online_game(Some("cobalt-1.35.2")).id, "cobalt-1.36");
    assert_eq!(ranked_game_param(Some("cobalt-1.36")), Some("cobalt-1.34"));
    assert_eq!(same_game_ids("cobalt-1.36")[..2], ["cobalt-1.36", "cobalt-1.35.2"]);
    // Its stage select, stage lists and rules are 1.35's.
    assert_eq!(tables_of("cobalt-1.36"), "cobalt-1.35");
    assert_eq!(game_stage_pages(GameRef::Id("cobalt-1.36")), pages_before);
    assert_eq!(game_competitive_lists(GameRef::Id("cobalt-1.36")), game_competitive_lists(GameRef::Id("cobalt-1.35")));
    assert_eq!(pplus_special(GameRef::Id("cobalt-1.36")), pplus_special(GameRef::Id("cobalt-1.35")));

    // What was read from the table before stays as it was.
    assert_eq!(menu_before.iter().find(|g| g.id == "cobalt-1.35.2").map(|g| g.name.as_str()), Some("Cobalt 1.35.2"));
}
