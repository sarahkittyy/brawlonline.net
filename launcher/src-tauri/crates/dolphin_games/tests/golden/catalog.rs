//! catalog.json.gz (the catalog's parsers, recorded): parseCatalog, parseCatalogIcons and
//! parseCatalogHome over the same texts must give the recorded games (or error), icons and chips,
//! key order included; catalogGameName and the constants the recorded values.

use crate::{golden, Diffs};
use ppo_dolphin_games::catalog::{
    catalog_game_name, parse_catalog_at, parse_catalog_home, parse_catalog_icons, CATALOG_AHEAD_LEVEL, CATALOG_FORMAT,
};
use serde_json::Value;

/// Ids whose recorded shown name is a property of Object.prototype (a function, or the prototype
/// itself): this launcher shows the catalog's name (a decided behaviour, see lib.rs).
const OBJECT_PROTOTYPE_NAMES: [&str; 5] = ["constructor", "__proto__", "toString", "hasOwnProperty", "valueOf"];

#[test]
fn catalog_answers_as_recorded() {
    // (A big stack: js_json::parse recurses, and one text has 5,000 brackets, which V8 reads.)
    std::thread::Builder::new().stack_size(256 << 20).spawn(run).unwrap().join().unwrap();
}

fn run() {
    let g = golden("catalog.json.gz");
    ppo_common::assert_json_eq!(g["CATALOG_FORMAT"], serde_json::json!(CATALOG_FORMAT));
    // Recorded by a level 2 launcher: the cases are read as one reads them (catalog_and_pack.rs has this one's level).
    let level = g["CATALOG_AHEAD_LEVEL"].as_f64().unwrap();
    assert!(level <= CATALOG_AHEAD_LEVEL, "{level}");
    let mut diffs = Diffs::default();
    for n in g["names"].as_array().unwrap() {
        let id = n["id"].as_str().unwrap();
        if OBJECT_PROTOTYPE_NAMES.contains(&id) {
            // (The recorded name is Object.prototype's own.)
            continue;
        }
        diffs.check(id, "catalogGameName", &serde_json::to_string(&catalog_game_name(id, "Its Name")).unwrap(), &n["shown"].to_string());
    }
    let cases = g["cases"].as_array().unwrap();
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let json = c["json"].as_str().unwrap();
        let base = c["base"].as_str().unwrap();
        if name.starts_with("id \"constructor\"") {
            // (The recorded game's name is the function Object.)
            continue;
        }
        match (parse_catalog_at(json, base, level), c.get("games")) {
            (Ok(games), Some(want)) => diffs.check(name, "games", &serde_json::to_string(&games).unwrap(), &want.to_string()),
            (Err(err), None) => diffs.check(name, "error", &err.message, c["error"].as_str().unwrap()),
            (Ok(games), None) => diffs.check(name, "games", &serde_json::to_string(&games).unwrap(), &format!("error {}", c["error"])),
            (Err(err), Some(want)) => diffs.check(name, "games", &format!("error {}", err.message), &want.to_string()),
        }
        diffs.check(name, "icons", &serde_json::to_string(&parse_catalog_icons(json, base)).unwrap(), &c["icons"].to_string());
        let home = parse_catalog_home(json).map_or(Value::Null, |h| serde_json::to_value(h).unwrap());
        diffs.check(name, "home", &home.to_string(), &c["home"].to_string());
    }
    diffs.finish(cases.len());
}
