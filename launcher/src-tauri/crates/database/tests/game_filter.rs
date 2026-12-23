//! The filter for the game a replay was played on. The builds of the catalogue and the filter
//! `gameFilterOf` makes for each list of games are recorded in tests/golden/game_filter.json.

mod common;

use ppo_database::filters::apply_filters;
use ppo_database::kysely::SelectQueryBuilder;
use ppo_database::schema::{NewFile, NewGame};
use ppo_database::sqlite::all_objects;
use ppo_database::{Connection, FileRepository, GameRepository};
use serde_json::{json, Value};

use common::{filters, golden_json, init_test_db};

struct Games {
    db: Connection,
    golden: Value,
}

impl Games {
    fn new() -> Self {
        let db = init_test_db();
        let golden = golden_json("game_filter.json");
        // Each file is named for the game it was played on.
        for file in golden["files"].as_array().unwrap() {
            let name = file[0].as_str().unwrap();
            let build = file[1].as_str().map(str::to_owned);
            let new_file = NewFile { _id: None, name: name.into(), folder: "/test".into(), size_bytes: Some(1), birth_time: None };
            let file_id = FileRepository::insert_file(&db, &new_file).unwrap()._id;
            GameRepository::insert_game(&db, &NewGame { file_id, game_build: build, ..NewGame::default() }).unwrap();
        }
        Games { db, golden }
    }

    /// `gameFilterOf(games)`.
    fn game_filter_of(&self, games: &[&str]) -> Value {
        self.golden["filters"][games.join(",").as_str()].clone()
    }

    fn names(&self, filter: Value) -> Vec<String> {
        let query = apply_filters(SelectQueryBuilder::file_inner_join_game(), &filters(json!([filter])));
        let rows = all_objects(&self.db, &query.select(&["file.name"])).unwrap();
        let mut names: Vec<String> = rows.iter().map(|r| r["name"].as_str().unwrap().to_owned()).collect();
        names.sort();
        names
    }

    fn listed(&self, games: &[&str]) -> Vec<String> {
        self.names(self.game_filter_of(games))
    }
}

#[test]
fn lists_project_plus_replays_with_those_from_before_builds_were_recorded() {
    assert_eq!(Games::new().listed(&["pplus"]), ["old-pplus", "pplus"]);
}

#[test]
fn lists_a_mods_replays_of_every_boot_file_and_its_other_releases_when_its_folder_is_its_own() {
    let games = Games::new();
    assert_eq!(games.listed(&["cobalt-1.35"]), ["cobalt", "cobalt-offline"]);
    assert_eq!(games.listed(&["pex-1.8"]), ["pex", "pex-older"]);
}

#[test]
fn keeps_a_mods_releases_in_mms_table_apart_cobalt_1_34_retired() {
    assert_eq!(Games::new().listed(&["cobalt-1.34"]), ["cobalt-1.34"]);
}

#[test]
fn keeps_two_games_of_one_folder_apart_rex_and_raturdays_rex_() {
    let games = Games::new();
    assert_eq!(games.listed(&["rex-0.5"]), ["rex"]);
    assert_eq!(games.listed(&["rex-raturdays-1.2.0"]), ["raturdays"]);
}

#[test]
fn lists_several_games_replays_at_once() {
    assert_eq!(Games::new().listed(&["pplus", "rex-0.5"]), ["old-pplus", "pplus", "rex"]);
}

#[test]
fn leaves_a_games_replays_out_when_negated() {
    let games = Games::new();
    let mut filter = games.game_filter_of(&["cobalt-1.35", "rex-0.5"]);
    filter["negate"] = json!(true);
    assert_eq!(
        games.names(filter),
        ["cobalt-1.34", "cobalt-older", "old-pplus", "pex", "pex-older", "pplus", "raturdays", "rex-older"]
    );
}

#[test]
fn lists_nothing_for_a_game_no_replay_is_of() {
    let games = Games::new();
    assert_eq!(games.listed(&["vbrawl-v4"]), [] as [&str; 0]);
    assert_eq!(games.listed(&["no-such-game"]), [] as [&str; 0]);
}

#[test]
fn lists_the_games_of_the_files_named() {
    let games = Games::new();
    assert_eq!(games.names(json!({ "type": "fileName", "fileNames": ["rex", "pplus", "gone"] })), ["pplus", "rex"]);
    assert_eq!(games.names(json!({ "type": "fileName", "fileNames": [] })), [] as [&str; 0]);
}
