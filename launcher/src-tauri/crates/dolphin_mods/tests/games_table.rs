//! plus_family under the server's games table (ppo_common::games_catalog::install): a release the launcher was not
//! built with is known by its keys. In a test program of its own: the table is the whole program's.

use ppo_common::games_catalog::{install, BUILT_IN};
use ppo_dolphin_mods::plus_family::{plus_family_build, plus_family_builds, replay_mod_build};
use serde_json::{json, Value};

#[test]
fn a_release_from_the_servers_table_is_known_by_its_keys() {
    let before = plus_family_builds();
    assert!(plus_family_build("cobalt-1.36").is_none());

    let mut table: Value = serde_json::from_str(BUILT_IN).unwrap();
    let games = table["games"].as_array_mut().unwrap();
    let at = games.iter().position(|g| g["id"] == "cobalt-1.35.2").unwrap();
    let mut new = games[at].clone();
    games[at]["retired"] = json!(true);
    games[at]["catalogRelease"] = json!("1.35.2");
    new["id"] = json!("cobalt-1.36");
    new["name"] = json!("Cobalt 1.36");
    new["codes"] = json!(["0123456789abcdef0123456789abcdef", "fedcba9876543210fedcba9876543210"]);
    games.insert(at, new);
    assert_eq!(install(&table.to_string()), Ok(true));

    let build = plus_family_build("cobalt-1.36").expect("the new release");
    assert_eq!(build.folder, "Cobalt");
    assert!(!build.retired());
    assert!(plus_family_build("cobalt-1.35.2").unwrap().retired());
    assert_eq!(
        replay_mod_build(Some("Cobalt:0123456789abcdef0123456789abcdef")).map(|b| b.id.as_str()),
        Some("cobalt-1.36")
    );
    // Read again only for a new table; the list read before stays as it was.
    assert!(std::ptr::eq(plus_family_builds(), plus_family_builds()));
    assert!(before.iter().any(|b| b.id == "cobalt-1.35.2" && !b.retired()));
}
