//! tests/game_repository_filters.test.ts, case by case ("GameRepository.searchGames with filters";
//! a module for each `describe`).

mod common;

use ppo_database::repositories::game_repository::{Direction, GameAndFileRecord, OrderBy, OrderField, SearchGamesOptions};
use ppo_database::schema::{NewGame, NewPlayer};
use ppo_database::{Connection, FileRepository, GameRepository, PlayerRepository};
use serde_json::{json, Value};

use common::{a_mock_file_with, a_mock_game_with, a_mock_player_with, filters, init_test_db};

/// The test's database with the file's helper functions.
struct Db {
    db: Connection,
}

/// `aMockPlayerWith(gameId, { ... })`: the fields a case sets.
trait With {
    fn port(self, port: i64) -> Self;
    fn connect_code(self, connect_code: &str) -> Self;
    fn display_name(self, display_name: &str) -> Self;
    fn tag(self, tag: &str) -> Self;
    fn user_id(self, user_id: &str) -> Self;
    fn character_id(self, character_id: i64) -> Self;
    fn is_winner(self, is_winner: i64) -> Self;
}

impl With for NewPlayer {
    fn port(self, port: i64) -> Self {
        NewPlayer { port, ..self }
    }
    fn connect_code(self, connect_code: &str) -> Self {
        NewPlayer { connect_code: Some(connect_code.into()), ..self }
    }
    fn display_name(self, display_name: &str) -> Self {
        NewPlayer { display_name: Some(display_name.into()), ..self }
    }
    fn tag(self, tag: &str) -> Self {
        NewPlayer { tag: Some(tag.into()), ..self }
    }
    fn user_id(self, user_id: &str) -> Self {
        NewPlayer { user_id: Some(user_id.into()), ..self }
    }
    fn character_id(self, character_id: i64) -> Self {
        NewPlayer { character_id: Some(character_id), ..self }
    }
    fn is_winner(self, is_winner: i64) -> Self {
        NewPlayer { is_winner: Some(is_winner), ..self }
    }
}

impl Db {
    fn new() -> Self {
        Db { db: init_test_db() }
    }

    fn add(&self, folder: &str, filename: &str, game: impl FnOnce(NewGame) -> NewGame) -> i64 {
        let file_id = FileRepository::insert_file(&self.db, &a_mock_file_with(folder, filename)).unwrap()._id;
        GameRepository::insert_game(&self.db, &game(a_mock_game_with(file_id))).unwrap()._id
    }

    // Helper functions
    fn add_game(&self, folder: &str, filename: &str) -> i64 {
        self.add(folder, filename, |game| game)
    }

    /// `addGameWithDuration(folder, filename, lastFrame)`: the mode is 0x02 when none is given.
    fn add_game_with_duration(&self, folder: &str, filename: &str, last_frame: Option<i64>) -> i64 {
        self.add_game_with_duration_and_mode(folder, filename, last_frame, 0x02)
    }

    fn add_game_with_mode(&self, folder: &str, filename: &str, mode: i64) -> i64 {
        self.add(folder, filename, |game| NewGame { mode: Some(mode), ..game })
    }

    fn add_game_with_stage(&self, folder: &str, filename: &str, stage: i64) -> i64 {
        self.add(folder, filename, |game| NewGame { stage: Some(stage), ..game })
    }

    fn add_game_with_duration_and_mode(&self, folder: &str, filename: &str, last_frame: Option<i64>, mode: i64) -> i64 {
        self.add(folder, filename, |game| NewGame { last_frame, mode: Some(mode), ..game })
    }

    fn add_game_with_start_time(&self, folder: &str, filename: &str, start_time: &str) -> i64 {
        self.add(folder, filename, |game| NewGame { start_time: Some(start_time.into()), ..game })
    }

    /// `PlayerRepository.insertPlayer(db, player)`.
    fn insert_player(&self, player: NewPlayer) {
        PlayerRepository::insert_player(&self.db, &[player]).unwrap();
    }

    /// `GameRepository.searchGames(db, folder, filters, { limit: 10, orderBy: { field: "startTime", direction: "desc" } })`.
    fn search_games(&self, folder: Option<&str>, list: Value) -> Vec<GameAndFileRecord> {
        self.search_games_with(folder, list, 10.0, OrderField::StartTime, Direction::Desc)
    }

    fn search_games_with(
        &self,
        folder: Option<&str>,
        list: Value,
        limit: f64,
        field: OrderField,
        direction: Direction,
    ) -> Vec<GameAndFileRecord> {
        let options =
            SearchGamesOptions { limit, order_by: OrderBy { field, direction }, continuation_value: None, next_id_inclusive: None };
        GameRepository::search_games(&self.db, folder, &filters(list), &options).unwrap()
    }
}

fn names(results: &[GameAndFileRecord]) -> Vec<&str> {
    results.iter().map(|r| r.name.as_str()).collect()
}

fn sorted_names(results: &[GameAndFileRecord]) -> Vec<&str> {
    let mut names = names(results);
    names.sort();
    names
}

/// `expect(names).toEqual(expect.arrayContaining(expected))`.
fn assert_names_contain(results: &[GameAndFileRecord], expected: &[&str]) {
    let names = names(results);
    for name in expected {
        assert!(names.contains(name), "{name} is not among {names:?}");
    }
}

const FOLDER: Option<&str> = Some("/replays");

mod duration_filter {
    use super::*;

    #[test]
    fn should_filter_games_by_minimum_duration() {
        let db = Db::new();
        let folder = "/replays";

        // Add games with different durations
        db.add_game_with_duration(folder, "short.slp", Some(1000)); // 16.6 seconds
        db.add_game_with_duration(folder, "medium.slp", Some(1800)); // 30 seconds
        db.add_game_with_duration(folder, "long.slp", Some(3600)); // 60 seconds

        let results = db.search_games(FOLDER, json!([{ "type": "duration", "minFrames": 1800 }]));

        assert_eq!(results.len(), 2);
        assert_names_contain(&results, &["medium.slp", "long.slp"]);
    }

    #[test]
    fn should_filter_games_by_maximum_duration() {
        let db = Db::new();
        let folder = "/replays";

        db.add_game_with_duration(folder, "short.slp", Some(1000));
        db.add_game_with_duration(folder, "medium.slp", Some(1800));
        db.add_game_with_duration(folder, "long.slp", Some(3600));

        let results = db.search_games(FOLDER, json!([{ "type": "duration", "maxFrames": 2000 }]));

        assert_eq!(results.len(), 2);
        assert_names_contain(&results, &["short.slp", "medium.slp"]);
    }

    #[test]
    fn should_filter_games_by_duration_range() {
        let db = Db::new();
        let folder = "/replays";

        db.add_game_with_duration(folder, "short.slp", Some(1000));
        db.add_game_with_duration(folder, "medium1.slp", Some(1800));
        db.add_game_with_duration(folder, "medium2.slp", Some(2400));
        db.add_game_with_duration(folder, "long.slp", Some(5000));

        let results = db.search_games(FOLDER, json!([{ "type": "duration", "minFrames": 1800, "maxFrames": 3000 }]));

        assert_eq!(results.len(), 2);
        assert_names_contain(&results, &["medium1.slp", "medium2.slp"]);
    }

    #[test]
    fn should_always_include_stadium_modes_regardless_of_duration() {
        let db = Db::new();
        let folder = "/replays";

        // Add short stadium games
        db.add_game_with_duration_and_mode(folder, "short_target.slp", Some(100), 0x0f); // TARGET_TEST = 15
        db.add_game_with_duration_and_mode(folder, "short_homerun.slp", Some(100), 0x20); // HOME_RUN_CONTEST = 32

        // Add short regular game
        db.add_game_with_duration_and_mode(folder, "short_vs.slp", Some(100), 0x02); // VS = 2

        let results = db.search_games(FOLDER, json!([{ "type": "duration", "minFrames": 1800 }]));

        // Stadium games should be included despite being short
        assert_eq!(results.len(), 2);
        assert_names_contain(&results, &["short_target.slp", "short_homerun.slp"]);
    }

    #[test]
    fn should_include_games_with_null_duration() {
        let db = Db::new();
        let folder = "/replays";

        db.add_game_with_duration(folder, "short.slp", Some(100));
        db.add_game_with_duration(folder, "unknown.slp", None);

        let results = db.search_games(FOLDER, json!([{ "type": "duration", "minFrames": 1800 }]));

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "unknown.slp");
    }
}

/// "DurationFilter orWon (Hide short games)".
mod duration_filter_or_won_hide_short_games {
    use super::*;

    #[test]
    fn keeps_a_short_game_someone_won_and_hides_a_short_one_nobody_won() {
        let db = Db::new();
        let folder = "/replays";
        let won = db.add_game_with_duration(folder, "short-won.brep", Some(1000));
        db.insert_player(a_mock_player_with(won).port(1).is_winner(1));
        db.insert_player(a_mock_player_with(won).port(2).is_winner(0));
        let quit = db.add_game_with_duration(folder, "short-quit.brep", Some(1000));
        db.insert_player(a_mock_player_with(quit).port(1).is_winner(0));
        db.add_game_with_duration(folder, "long.brep", Some(3600));

        let results = db.search_games(FOLDER, json!([{ "type": "duration", "minFrames": 1800, "orWon": true }]));

        assert_eq!(sorted_names(&results), ["long.brep", "short-won.brep"]);
    }
}

mod folder {
    use super::*;

    /// `path.join(...parts)` of parts that need no tidying.
    fn join(parts: &[&str]) -> String {
        parts.join(std::path::MAIN_SEPARATOR_STR)
    }

    #[test]
    fn includes_the_folders_subfolders_not_folders_that_only_share_its_names_start() {
        let db = Db::new();
        let root = join(&["", "replays", "Brawl Online"]);
        db.add_game(&root, "root.brep");
        db.add_game(&join(&[&root, "2026-10"]), "october.brep");
        db.add_game(&join(&[&root, "2026-10", "deeper"]), "deeper.brep");
        db.add_game(&format!("{root} 2"), "sibling.brep");

        let all = db.search_games(Some(&root), json!([]));
        assert_eq!(sorted_names(&all), ["deeper.brep", "october.brep", "root.brep"]);
        assert_eq!(GameRepository::count_games(&db.db, Some(&root), &[]).unwrap(), 3);

        let month = db.search_games(Some(&join(&[&root, "2026-10"])), json!([]));
        assert_eq!(sorted_names(&month), ["deeper.brep", "october.brep"]);
        let under = FileRepository::find_folders_under(&db.db, &root).unwrap();
        for folder in [join(&[&root, "2026-10"]), join(&[&root, "2026-10", "deeper"])] {
            assert!(under.contains(&folder), "{folder} is not among {under:?}");
        }
    }
}

mod player_filter {
    use super::*;

    #[test]
    fn should_filter_games_by_connect_code() {
        let db = Db::new();
        let folder = "/replays";
        let game1 = db.add_game(folder, "game1.slp");
        let game2 = db.add_game(folder, "game2.slp");
        let game3 = db.add_game(folder, "game3.slp");

        db.insert_player(a_mock_player_with(game1).connect_code("MANG#0"));
        db.insert_player(a_mock_player_with(game2).connect_code("PPMD#0"));
        db.insert_player(a_mock_player_with(game3).connect_code("MANG#0"));

        let results = db.search_games(FOLDER, json!([{ "type": "player", "connectCode": "MANG#0" }]));

        assert_eq!(results.len(), 2);
        assert_names_contain(&results, &["game1.slp", "game3.slp"]);
    }

    #[test]
    fn should_filter_games_by_user_id() {
        let db = Db::new();
        let folder = "/replays";
        let game1 = db.add_game(folder, "game1.slp");
        let game2 = db.add_game(folder, "game2.slp");

        db.insert_player(a_mock_player_with(game1).user_id("user123"));
        db.insert_player(a_mock_player_with(game2).user_id("user456"));

        let results = db.search_games(FOLDER, json!([{ "type": "player", "userId": "user123" }]));

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "game1.slp");
    }

    #[test]
    fn should_filter_games_by_display_name() {
        let db = Db::new();
        let folder = "/replays";
        let game1 = db.add_game(folder, "game1.slp");
        let game2 = db.add_game(folder, "game2.slp");

        db.insert_player(a_mock_player_with(game1).display_name("Mango"));
        db.insert_player(a_mock_player_with(game2).display_name("PPMD"));

        let results = db.search_games(FOLDER, json!([{ "type": "player", "displayName": "Mango" }]));

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "game1.slp");
    }

    #[test]
    fn should_filter_games_by_tag() {
        let db = Db::new();
        let folder = "/replays";
        let game1 = db.add_game(folder, "game1.slp");
        let game2 = db.add_game(folder, "game2.slp");

        db.insert_player(a_mock_player_with(game1).tag("C9"));
        db.insert_player(a_mock_player_with(game2).tag("EG"));

        let results = db.search_games(FOLDER, json!([{ "type": "player", "tag": "C9" }]));

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "game1.slp");
    }

    #[test]
    fn should_filter_games_where_player_won() {
        let db = Db::new();
        let folder = "/replays";
        let game1 = db.add_game(folder, "game1.slp");
        let game2 = db.add_game(folder, "game2.slp");
        let game3 = db.add_game(folder, "game3.slp");

        // Mango wins game1
        db.insert_player(a_mock_player_with(game1).connect_code("MANG#0").is_winner(1));

        // Mango loses game2
        db.insert_player(a_mock_player_with(game2).connect_code("MANG#0").is_winner(0));

        // Mango wins game3
        db.insert_player(a_mock_player_with(game3).connect_code("MANG#0").is_winner(1));

        let results = db.search_games(FOLDER, json!([{ "type": "player", "connectCode": "MANG#0", "mustBeWinner": true }]));

        assert_eq!(results.len(), 2);
        assert_names_contain(&results, &["game1.slp", "game3.slp"]);
    }

    #[test]
    fn should_use_and_logic_for_multiple_player_identifiers() {
        let db = Db::new();
        let folder = "/replays";
        let game1 = db.add_game(folder, "game1.slp");
        let game2 = db.add_game(folder, "game2.slp");
        let game3 = db.add_game(folder, "game3.slp");

        // Game with matching connect code but wrong display name
        db.insert_player(a_mock_player_with(game1).connect_code("MANG#0").display_name("Joseph"));

        // Game with matching connect code AND display name
        db.insert_player(a_mock_player_with(game2).connect_code("MANG#0").display_name("Mango"));

        // Game with wrong connect code but matching display name
        db.insert_player(a_mock_player_with(game3).connect_code("PPMD#0").display_name("Mango"));

        let results = db.search_games(FOLDER, json!([{ "type": "player", "connectCode": "MANG#0", "displayName": "Mango" }]));

        // Only game2 should match (both conditions must be true - AND logic)
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "game2.slp");
    }

    #[test]
    fn should_require_all_player_conditions_to_match_the_same_player() {
        let db = Db::new();
        let folder = "/replays";
        let game1 = db.add_game(folder, "game1.slp");

        // Add two players to the same game - neither individually matches all criteria
        db.insert_player(a_mock_player_with(game1).port(1).connect_code("MANG#0").display_name("Joseph").is_winner(1));
        db.insert_player(a_mock_player_with(game1).port(2).connect_code("PPMD#0").display_name("Mango").is_winner(0));

        // Filter requires all three attributes to match
        let results = db.search_games(
            FOLDER,
            json!([{ "type": "player", "connectCode": "MANG#0", "displayName": "Mango", "mustBeWinner": true }]),
        );

        // Should NOT match because no single player has all three attributes
        assert_eq!(results.len(), 0);
    }

    #[test]
    fn should_filter_games_by_port_number() {
        let db = Db::new();
        let folder = "/replays";
        let game1 = db.add_game(folder, "game1.slp");
        let game2 = db.add_game(folder, "game2.slp");
        let game3 = db.add_game(folder, "game3.slp");

        // Game 1: Mango port 1, PPMD port 2
        db.insert_player(a_mock_player_with(game1).port(1).connect_code("MANG#0"));
        db.insert_player(a_mock_player_with(game1).port(2).connect_code("PPMD#0"));

        // Game 2: Mango port 2, PPMD port 1
        db.insert_player(a_mock_player_with(game2).port(2).connect_code("MANG#0"));
        db.insert_player(a_mock_player_with(game2).port(1).connect_code("PPMD#0"));

        // Game 3: Armada port 1, PPMD port 2
        db.insert_player(a_mock_player_with(game3).port(1).connect_code("ARMA#0"));
        db.insert_player(a_mock_player_with(game3).port(2).connect_code("PPMD#0"));

        // Find games where Mango was port 1
        let results = db.search_games(FOLDER, json!([{ "type": "player", "connectCode": "MANG#0", "port": 1 }]));

        // Only game1 matches (Mango in port 1)
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "game1.slp");
    }

    #[test]
    fn should_filter_games_where_specific_port_won() {
        let db = Db::new();
        let folder = "/replays";
        let game1 = db.add_game(folder, "game1.slp");
        let game2 = db.add_game(folder, "game2.slp");

        // Game 1: Port 1 wins
        db.insert_player(a_mock_player_with(game1).port(1).connect_code("MANG#0").is_winner(1));
        db.insert_player(a_mock_player_with(game1).port(2).connect_code("PPMD#0").is_winner(0));

        // Game 2: Port 2 wins
        db.insert_player(a_mock_player_with(game2).port(1).connect_code("MANG#0").is_winner(0));
        db.insert_player(a_mock_player_with(game2).port(2).connect_code("PPMD#0").is_winner(1));

        // Find games where port 1 won
        let results = db.search_games(FOLDER, json!([{ "type": "player", "port": 1, "mustBeWinner": true }]));

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "game1.slp");
    }

    #[test]
    fn should_filter_games_where_mang0_was_port_1_and_won() {
        let db = Db::new();
        let folder = "/replays";
        let game1 = db.add_game(folder, "game1.slp");
        let game2 = db.add_game(folder, "game2.slp");
        let game3 = db.add_game(folder, "game3.slp");

        // Game 1: Mango port 1 wins
        db.insert_player(a_mock_player_with(game1).port(1).connect_code("MANG#0").is_winner(1));

        // Game 2: Mango port 2 wins (wrong port)
        db.insert_player(a_mock_player_with(game2).port(2).connect_code("MANG#0").is_winner(1));

        // Game 3: Mango port 1 loses (didn't win)
        db.insert_player(a_mock_player_with(game3).port(1).connect_code("MANG#0").is_winner(0));

        // Find games where Mango was port 1 and won
        let results =
            db.search_games(FOLDER, json!([{ "type": "player", "connectCode": "MANG#0", "port": 1, "mustBeWinner": true }]));

        // Only game1 matches all conditions
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "game1.slp");
    }

    const FOX: i64 = 2;
    const FALCO: i64 = 20;
    const MARTH: i64 = 13;
    const SHEIK: i64 = 18;
    const PEACH: i64 = 12;

    #[test]
    fn should_filter_games_by_character() {
        let db = Db::new();
        let folder = "/replays";

        let game1 = db.add_game(folder, "game1.slp");
        let game2 = db.add_game(folder, "game2.slp");
        let game3 = db.add_game(folder, "game3.slp");

        // Game 1: Fox player
        db.insert_player(a_mock_player_with(game1).connect_code("MANG#0").character_id(FOX));

        // Game 2: Falco player
        db.insert_player(a_mock_player_with(game2).connect_code("MANG#0").character_id(FALCO));

        // Game 3: Marth player
        db.insert_player(a_mock_player_with(game3).connect_code("MANG#0").character_id(MARTH));

        // Find games where anyone played Fox
        let results = db.search_games(FOLDER, json!([{ "type": "player", "characterIds": [FOX] }]));

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "game1.slp");
    }

    #[test]
    fn should_filter_games_by_multiple_characters_with_or_logic() {
        let db = Db::new();
        let folder = "/replays";

        let game1 = db.add_game(folder, "game1.slp");
        let game2 = db.add_game(folder, "game2.slp");
        let game3 = db.add_game(folder, "game3.slp");

        // Game 1: Fox player
        db.insert_player(a_mock_player_with(game1).connect_code("MANG#0").character_id(FOX));

        // Game 2: Falco player
        db.insert_player(a_mock_player_with(game2).connect_code("MANG#0").character_id(FALCO));

        // Game 3: Marth player
        db.insert_player(a_mock_player_with(game3).connect_code("MANG#0").character_id(MARTH));

        // Find games where anyone played Fox OR Falco
        let results = db.search_games(FOLDER, json!([{ "type": "player", "characterIds": [FOX, FALCO] }]));

        assert_eq!(results.len(), 2);
        assert_names_contain(&results, &["game1.slp", "game2.slp"]);
    }

    #[test]
    fn should_filter_games_where_specific_player_played_specific_character() {
        let db = Db::new();
        let folder = "/replays";

        let game1 = db.add_game(folder, "game1.slp");
        let game2 = db.add_game(folder, "game2.slp");
        let game3 = db.add_game(folder, "game3.slp");

        // Game 1: Mango plays Fox
        db.insert_player(a_mock_player_with(game1).connect_code("MANG#0").character_id(FOX));

        // Game 2: Mango plays Falco
        db.insert_player(a_mock_player_with(game2).connect_code("MANG#0").character_id(FALCO));

        // Game 3: PPMD plays Fox (wrong player)
        db.insert_player(a_mock_player_with(game3).connect_code("PPMD#0").character_id(FOX));

        // Find games where Mango played Fox
        let results = db.search_games(FOLDER, json!([{ "type": "player", "connectCode": "MANG#0", "characterIds": [FOX] }]));

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "game1.slp");
    }

    #[test]
    fn should_filter_games_where_player_played_specific_character_and_won() {
        let db = Db::new();
        let folder = "/replays";

        let game1 = db.add_game(folder, "game1.slp");
        let game2 = db.add_game(folder, "game2.slp");
        let game3 = db.add_game(folder, "game3.slp");

        // Game 1: Mango plays Fox and wins
        db.insert_player(a_mock_player_with(game1).connect_code("MANG#0").character_id(FOX).is_winner(1));

        // Game 2: Mango plays Fox and loses
        db.insert_player(a_mock_player_with(game2).connect_code("MANG#0").character_id(FOX).is_winner(0));

        // Game 3: Mango plays Falco and wins
        db.insert_player(a_mock_player_with(game3).connect_code("MANG#0").character_id(FALCO).is_winner(1));

        // Find games where Mango played Fox OR Falco and won
        let results = db.search_games(
            FOLDER,
            json!([{ "type": "player", "connectCode": "MANG#0", "characterIds": [FOX, FALCO], "mustBeWinner": true }]),
        );

        assert_eq!(results.len(), 2);
        assert_names_contain(&results, &["game1.slp", "game3.slp"]);
    }

    #[test]
    fn should_filter_games_where_mang0_played_fox_and_won_against_zains_marth() {
        let db = Db::new();
        let folder = "/replays";

        let game1 = db.add_game(folder, "game1.slp");
        let game2 = db.add_game(folder, "game2.slp");
        let game3 = db.add_game(folder, "game3.slp");
        let game4 = db.add_game(folder, "game4.slp");

        // Game 1: Mango Fox wins vs Zain Marth ✓
        db.insert_player(a_mock_player_with(game1).port(1).connect_code("MANG#0").character_id(FOX).is_winner(1));
        db.insert_player(a_mock_player_with(game1).port(2).connect_code("ZAIN#0").character_id(MARTH).is_winner(0));

        // Game 2: Mango Fox loses vs Zain Marth (didn't win)
        db.insert_player(a_mock_player_with(game2).port(1).connect_code("MANG#0").character_id(FOX).is_winner(0));
        db.insert_player(a_mock_player_with(game2).port(2).connect_code("ZAIN#0").character_id(MARTH).is_winner(1));

        // Game 3: Mango Falco wins vs Zain Marth (wrong character)
        db.insert_player(a_mock_player_with(game3).port(1).connect_code("MANG#0").character_id(FALCO).is_winner(1));
        db.insert_player(a_mock_player_with(game3).port(2).connect_code("ZAIN#0").character_id(MARTH).is_winner(0));

        // Game 4: Mango Fox wins vs Zain Sheik (wrong character for Zain)
        db.insert_player(a_mock_player_with(game4).port(1).connect_code("MANG#0").character_id(FOX).is_winner(1));
        db.insert_player(a_mock_player_with(game4).port(2).connect_code("ZAIN#0").character_id(SHEIK).is_winner(0));

        // Find games where Mango played Fox and won, and Zain played Marth
        let results = db.search_games(
            FOLDER,
            json!([
                { "type": "player", "connectCode": "MANG#0", "characterIds": [FOX], "mustBeWinner": true },
                { "type": "player", "connectCode": "ZAIN#0", "characterIds": [MARTH] },
            ]),
        );

        // Only game1 matches all conditions
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "game1.slp");
    }

    #[test]
    fn should_filter_games_where_mang0_played_fox_or_falco_and_won_against_zains_marth_or_sheik() {
        let db = Db::new();
        let folder = "/replays";

        let game1 = db.add_game(folder, "game1.slp");
        let game2 = db.add_game(folder, "game2.slp");
        let game3 = db.add_game(folder, "game3.slp");
        let game4 = db.add_game(folder, "game4.slp");

        // Game 1: Mango Fox wins vs Zain Marth ✓
        db.insert_player(a_mock_player_with(game1).port(1).connect_code("MANG#0").character_id(FOX).is_winner(1));
        db.insert_player(a_mock_player_with(game1).port(2).connect_code("ZAIN#0").character_id(MARTH).is_winner(0));

        // Game 2: Mango Falco wins vs Zain Sheik ✓
        db.insert_player(a_mock_player_with(game2).port(1).connect_code("MANG#0").character_id(FALCO).is_winner(1));
        db.insert_player(a_mock_player_with(game2).port(2).connect_code("ZAIN#0").character_id(SHEIK).is_winner(0));

        // Game 3: Mango Fox wins vs Zain Peach (wrong character for Zain)
        db.insert_player(a_mock_player_with(game3).port(1).connect_code("MANG#0").character_id(FOX).is_winner(1));
        db.insert_player(a_mock_player_with(game3).port(2).connect_code("ZAIN#0").character_id(PEACH).is_winner(0));

        // Game 4: Mango Falco wins vs PPMD Marth (wrong opponent)
        db.insert_player(a_mock_player_with(game4).port(1).connect_code("MANG#0").character_id(FALCO).is_winner(1));
        db.insert_player(a_mock_player_with(game4).port(2).connect_code("PPMD#0").character_id(MARTH).is_winner(0));

        // Find games where Mango played Fox or Falco and won, and Zain played Marth or Sheik
        let results = db.search_games(
            FOLDER,
            json!([
                { "type": "player", "connectCode": "MANG#0", "characterIds": [FOX, FALCO], "mustBeWinner": true },
                { "type": "player", "connectCode": "ZAIN#0", "characterIds": [MARTH, SHEIK] },
            ]),
        );

        // Games 1 and 2 match all conditions
        assert_eq!(results.len(), 2);
        assert_names_contain(&results, &["game1.slp", "game2.slp"]);
    }
}

mod game_mode_filter {
    use super::*;

    #[test]
    fn should_filter_games_by_single_mode() {
        let db = Db::new();
        let folder = "/replays";

        db.add_game_with_mode(folder, "online.slp", 0x08); // ONLINE = 8
        db.add_game_with_mode(folder, "vs.slp", 0x02); // VS = 2
        db.add_game_with_mode(folder, "target.slp", 0x0f); // TARGET_TEST = 15

        let results = db.search_games(FOLDER, json!([{ "type": "gameMode", "modes": [0x08] }]));

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "online.slp");
    }

    #[test]
    fn should_filter_games_by_multiple_modes() {
        let db = Db::new();
        let folder = "/replays";

        db.add_game_with_mode(folder, "online.slp", 0x08); // ONLINE
        db.add_game_with_mode(folder, "vs.slp", 0x02); // VS
        db.add_game_with_mode(folder, "target.slp", 0x0f); // TARGET_TEST
        db.add_game_with_mode(folder, "homerun.slp", 0x20); // HOME_RUN_CONTEST

        let results = db.search_games(
            FOLDER,
            json!([
                { "type": "gameMode", "modes": [0x0f, 0x20] }, // Stadium modes
            ]),
        );

        assert_eq!(results.len(), 2);
        assert_names_contain(&results, &["target.slp", "homerun.slp"]);
    }

    #[test]
    fn should_return_all_games_if_modes_array_is_empty() {
        let db = Db::new();
        let folder = "/replays";

        db.add_game_with_mode(folder, "online.slp", 0x08);
        db.add_game_with_mode(folder, "vs.slp", 0x02);

        let results = db.search_games(FOLDER, json!([{ "type": "gameMode", "modes": [] }]));

        assert_eq!(results.len(), 2);
    }
}

mod stage_filter {
    use super::*;

    #[test]
    fn should_filter_games_by_single_stage() {
        let db = Db::new();
        let folder = "/replays";

        db.add_game_with_stage(folder, "battlefield.slp", 31); // Battlefield
        db.add_game_with_stage(folder, "fd.slp", 32); // Final Destination
        db.add_game_with_stage(folder, "yoshis.slp", 8); // Yoshi's Story

        let results = db.search_games(FOLDER, json!([{ "type": "stage", "stageIds": [31] }]));

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "battlefield.slp");
    }

    #[test]
    fn should_filter_games_by_multiple_stages() {
        let db = Db::new();
        let folder = "/replays";

        db.add_game_with_stage(folder, "battlefield.slp", 31); // Battlefield
        db.add_game_with_stage(folder, "fd.slp", 32); // Final Destination
        db.add_game_with_stage(folder, "yoshis.slp", 8); // Yoshi's Story
        db.add_game_with_stage(folder, "pokemon.slp", 3); // Pokémon Stadium

        let results = db.search_games(
            FOLDER,
            json!([
                { "type": "stage", "stageIds": [31, 32] }, // Legal stages only
            ]),
        );

        assert_eq!(results.len(), 2);
        assert_names_contain(&results, &["battlefield.slp", "fd.slp"]);
    }

    #[test]
    fn should_return_all_games_if_stage_ids_array_is_empty() {
        let db = Db::new();
        let folder = "/replays";

        db.add_game_with_stage(folder, "battlefield.slp", 31);
        db.add_game_with_stage(folder, "fd.slp", 32);

        let results = db.search_games(FOLDER, json!([{ "type": "stage", "stageIds": [] }]));

        assert_eq!(results.len(), 2);
    }
}

/// "Multiple filters (AND logic)".
mod multiple_filters_and_logic {
    use super::*;

    #[test]
    fn should_apply_multiple_filters_with_and_logic() {
        let db = Db::new();
        let folder = "/replays";

        // Long online game with Mango winning
        let game1 = db.add_game_with_duration_and_mode(folder, "match.slp", Some(3600), 0x08);
        db.insert_player(a_mock_player_with(game1).connect_code("MANG#0").is_winner(1));

        // Short online game with Mango winning
        let game2 = db.add_game_with_duration_and_mode(folder, "short.slp", Some(100), 0x08);
        db.insert_player(a_mock_player_with(game2).connect_code("MANG#0").is_winner(1));

        // Long VS game with Mango winning
        let game3 = db.add_game_with_duration_and_mode(folder, "vs.slp", Some(3600), 0x02);
        db.insert_player(a_mock_player_with(game3).connect_code("MANG#0").is_winner(1));

        // Long online game with Mango losing
        let game4 = db.add_game_with_duration_and_mode(folder, "loss.slp", Some(3600), 0x08);
        db.insert_player(a_mock_player_with(game4).connect_code("MANG#0").is_winner(0));

        let results = db.search_games(
            FOLDER,
            json!([
                { "type": "duration", "minFrames": 1800 },
                { "type": "gameMode", "modes": [0x08] },
                { "type": "player", "connectCode": "MANG#0", "mustBeWinner": true },
            ]),
        );

        // Only game1 satisfies all conditions
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "match.slp");
    }

    #[test]
    fn should_exclude_stadium_modes_when_game_mode_filter_is_applied() {
        let db = Db::new();
        let folder = "/replays";

        // Short online game
        db.add_game_with_duration_and_mode(folder, "short_online.slp", Some(100), 0x08); // ONLINE

        // Long online game
        db.add_game_with_duration_and_mode(folder, "long_online.slp", Some(3600), 0x08); // ONLINE

        // Short stadium games (these normally bypass duration filtering)
        db.add_game_with_duration_and_mode(folder, "short_target.slp", Some(100), 0x0f); // TARGET_TEST
        db.add_game_with_duration_and_mode(folder, "short_homerun.slp", Some(100), 0x20); // HOME_RUN_CONTEST

        // Long stadium games
        db.add_game_with_duration_and_mode(folder, "long_target.slp", Some(3600), 0x0f); // TARGET_TEST

        let results = db.search_games(
            FOLDER,
            json!([
                { "type": "gameMode", "modes": [0x08] }, // Only online games
                { "type": "duration", "minFrames": 1800 }, // At least 30 seconds
            ]),
        );

        // Only long_online.slp should match
        // Stadium games are excluded by game mode filter even though duration filter normally includes them
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "long_online.slp");
    }

    #[test]
    fn should_find_multiple_specific_players_in_the_same_game() {
        let db = Db::new();
        let folder = "/replays";
        let game1 = db.add_game(folder, "mang0_vs_armada.slp");
        let game2 = db.add_game(folder, "mang0_vs_ppmd.slp");
        let game3 = db.add_game(folder, "armada_vs_ppmd.slp");

        // Game 1: Mango vs Armada
        db.insert_player(a_mock_player_with(game1).port(1).connect_code("MANG#0"));
        db.insert_player(a_mock_player_with(game1).port(2).connect_code("ARMA#0"));

        // Game 2: Mango vs PPMD
        db.insert_player(a_mock_player_with(game2).port(1).connect_code("MANG#0"));
        db.insert_player(a_mock_player_with(game2).port(2).connect_code("PPMD#0"));

        // Game 3: Armada vs PPMD
        db.insert_player(a_mock_player_with(game3).port(1).connect_code("ARMA#0"));
        db.insert_player(a_mock_player_with(game3).port(2).connect_code("PPMD#0"));

        // Find games with both Mango AND Armada
        let results = db.search_games(
            FOLDER,
            json!([
                { "type": "player", "connectCode": "MANG#0" },
                { "type": "player", "connectCode": "ARMA#0" },
            ]),
        );

        // Only game1 has both players
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "mang0_vs_armada.slp");
    }
}

mod folder_filtering {
    use super::*;

    #[test]
    fn should_search_all_folders_when_folder_is_null() {
        let db = Db::new();
        // Add games to multiple folders
        let game1 = db.add_game("/folder1", "game1.slp");
        let game2 = db.add_game("/folder2", "game2.slp");
        let game3 = db.add_game("/folder3", "game3.slp");

        db.insert_player(a_mock_player_with(game1).connect_code("MANG#0"));
        db.insert_player(a_mock_player_with(game2).connect_code("MANG#0"));
        db.insert_player(a_mock_player_with(game3).connect_code("MANG#0"));

        // Search across all folders
        let results = db.search_games(None, json!([{ "type": "player", "connectCode": "MANG#0" }]));

        // Should find games from all folders
        assert_eq!(results.len(), 3);
        assert_names_contain(&results, &["game1.slp", "game2.slp", "game3.slp"]);
    }

    #[test]
    fn should_search_all_folders_when_folder_is_empty_string() {
        let db = Db::new();
        // Add games to multiple folders
        let game1 = db.add_game("/folder1", "game1.slp");
        let game2 = db.add_game("/folder2", "game2.slp");

        db.insert_player(a_mock_player_with(game1).connect_code("MANG#0"));
        db.insert_player(a_mock_player_with(game2).connect_code("MANG#0"));

        // Search across all folders with empty string
        let results = db.search_games(Some(""), json!([{ "type": "player", "connectCode": "MANG#0" }]));

        // Should find games from all folders
        assert_eq!(results.len(), 2);
        assert_names_contain(&results, &["game1.slp", "game2.slp"]);
    }

    #[test]
    fn should_respect_folder_filter_when_specified() {
        let db = Db::new();
        // Add games to multiple folders
        let game1 = db.add_game("/folder1", "game1.slp");
        let game2 = db.add_game("/folder2", "game2.slp");

        db.insert_player(a_mock_player_with(game1).connect_code("MANG#0"));
        db.insert_player(a_mock_player_with(game2).connect_code("MANG#0"));

        // Search only in folder1
        let results = db.search_games(Some("/folder1"), json!([{ "type": "player", "connectCode": "MANG#0" }]));

        // Should only find game from folder1
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "game1.slp");
        assert_eq!(results[0].folder, "/folder1");
    }
}

mod pagination_and_ordering {
    use super::*;

    #[test]
    fn should_order_by_start_time_descending() {
        let db = Db::new();
        let folder = "/replays";

        db.add_game_with_start_time(folder, "old.slp", "2023-01-01T00:00:00Z");
        db.add_game_with_start_time(folder, "new.slp", "2023-12-31T00:00:00Z");
        db.add_game_with_start_time(folder, "middle.slp", "2023-06-15T00:00:00Z");

        let results = db.search_games(FOLDER, json!([]));

        assert_eq!(names(&results), ["new.slp", "middle.slp", "old.slp"]);
    }

    #[test]
    fn should_order_by_last_frame_ascending() {
        let db = Db::new();
        let folder = "/replays";

        db.add_game_with_duration(folder, "long.slp", Some(5000));
        db.add_game_with_duration(folder, "short.slp", Some(1000));
        db.add_game_with_duration(folder, "medium.slp", Some(3000));

        let results = db.search_games_with(FOLDER, json!([]), 10.0, OrderField::LastFrame, Direction::Asc);

        assert_eq!(names(&results), ["short.slp", "medium.slp", "long.slp"]);
    }

    #[test]
    fn should_respect_limit() {
        let db = Db::new();
        let folder = "/replays";

        for i in 0..10 {
            db.add_game(folder, &format!("game{i}.slp"));
        }

        let results = db.search_games_with(FOLDER, json!([]), 5.0, OrderField::StartTime, Direction::Desc);

        assert_eq!(results.len(), 5);
    }
}

mod matchup_filter {
    use super::*;

    #[test]
    fn should_filter_games_where_fox_beat_marth_correlated() {
        let db = Db::new();
        let folder = "/replays";

        // Game 1: Fox beats Marth
        let game1 = db.add_game(folder, "fox_wins.slp");
        db.insert_player(a_mock_player_with(game1).character_id(2).port(1).is_winner(1)); // Fox won
        db.insert_player(a_mock_player_with(game1).character_id(9).port(2).is_winner(0)); // Marth lost

        // Game 2: Marth beats Fox
        let game2 = db.add_game(folder, "marth_wins.slp");
        db.insert_player(a_mock_player_with(game2).character_id(2).port(1).is_winner(0)); // Fox lost
        db.insert_player(a_mock_player_with(game2).character_id(9).port(2).is_winner(1)); // Marth won

        // Game 3: Fox beats Falco (not Marth)
        let game3 = db.add_game(folder, "fox_beats_falco.slp");
        db.insert_player(a_mock_player_with(game3).character_id(2).port(1).is_winner(1)); // Fox won
        db.insert_player(a_mock_player_with(game3).character_id(20).port(2).is_winner(0)); // Falco lost

        let results = db.search_games(
            FOLDER,
            json!([
                { "type": "matchup", "winnerCharIds": [2], "loserCharIds": [9] }, // Fox beat Marth
            ]),
        );

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "fox_wins.slp");
    }

    #[test]
    fn should_not_return_games_where_fox_won_but_opponent_was_not_marth() {
        let db = Db::new();
        let folder = "/replays";

        // Game: Fox beats Falco
        let game1 = db.add_game(folder, "fox_vs_falco.slp");
        db.insert_player(a_mock_player_with(game1).character_id(2).port(1).is_winner(1)); // Fox won
        db.insert_player(a_mock_player_with(game1).character_id(20).port(2).is_winner(0)); // Falco lost

        // Query: Fox beat Marth (but opponent was Falco, not Marth)
        let results = db.search_games(FOLDER, json!([{ "type": "matchup", "winnerCharIds": [2], "loserCharIds": [9] }]));

        assert_eq!(results.len(), 0);
    }

    #[test]
    fn should_not_return_game_with_fox_as_winner_and_marth_as_loser_if_they_are_the_same_player() {
        let db = Db::new();
        let folder = "/replays";

        // Game: Single player (Fox vs CPU or invalid data) - same player appears as both winner and loser
        // This shouldn't happen in practice, but the filter should handle it
        let game1 = db.add_game(folder, "invalid_game.slp");
        db.insert_player(a_mock_player_with(game1).character_id(2).port(1).is_winner(1)); // Fox won
        db.insert_player(a_mock_player_with(game1).character_id(2).port(2).is_winner(0)); // Fox also in game (but lost?) - unusual

        // Query: Fox beat Marth (but Marth wasn't in this game)
        let results = db.search_games(FOLDER, json!([{ "type": "matchup", "winnerCharIds": [2], "loserCharIds": [9] }]));

        assert_eq!(results.len(), 0); // No Marth in the game
    }

    #[test]
    fn should_filter_with_stage_filter_combined_with_matchup() {
        let db = Db::new();
        let folder = "/replays";

        // Game 1: Fox beats Marth on Dreamland
        let game1 = db.add_game_with_stage(folder, "dl_fox_wins.slp", 28); // Dreamland N64 = 28
        db.insert_player(a_mock_player_with(game1).character_id(2).port(1).is_winner(1));
        db.insert_player(a_mock_player_with(game1).character_id(9).port(2).is_winner(0));

        // Game 2: Fox beats Marth on Battlefield
        let game2 = db.add_game_with_stage(folder, "bf_fox_wins.slp", 31); // Battlefield = 31
        db.insert_player(a_mock_player_with(game2).character_id(2).port(1).is_winner(1));
        db.insert_player(a_mock_player_with(game2).character_id(9).port(2).is_winner(0));

        // Query: Fox beat Marth on Dreamland
        let results = db.search_games(
            FOLDER,
            json!([
                { "type": "matchup", "winnerCharIds": [2], "loserCharIds": [9] },
                { "type": "stage", "stageIds": [28] },
            ]),
        );

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "dl_fox_wins.slp");
    }

    #[test]
    fn should_filter_with_winner_only_using_player_filter_fox_gt_syntax() {
        let db = Db::new();
        let folder = "/replays";

        // Game 1: Fox won
        let game1 = db.add_game(folder, "fox_win1.slp");
        db.insert_player(a_mock_player_with(game1).character_id(2).port(1).is_winner(1));
        db.insert_player(a_mock_player_with(game1).character_id(9).port(2).is_winner(0));

        // Game 2: Fox lost
        let game2 = db.add_game(folder, "fox_lose.slp");
        db.insert_player(a_mock_player_with(game2).character_id(2).port(1).is_winner(0));
        db.insert_player(a_mock_player_with(game2).character_id(9).port(2).is_winner(1));

        // Game 3: Fox won again
        let game3 = db.add_game(folder, "fox_win2.slp");
        db.insert_player(a_mock_player_with(game3).character_id(2).port(1).is_winner(1));
        db.insert_player(a_mock_player_with(game3).character_id(15).port(2).is_winner(0));

        // Query: Fox won (any opponent) - uses PlayerFilter with mustBeWinner
        let results = db.search_games(FOLDER, json!([{ "type": "player", "characterIds": [2], "mustBeWinner": true }]));

        assert_eq!(results.len(), 2);
        assert_names_contain(&results, &["fox_win1.slp", "fox_win2.slp"]);
    }

    #[test]
    fn should_filter_with_loser_only_using_player_filter_gt_marth_syntax() {
        let db = Db::new();
        let folder = "/replays/losses";

        // Game 1: Marth lost (Fox won)
        let game1 = db.add_game(folder, "marth_lose1.slp");
        db.insert_player(a_mock_player_with(game1).character_id(2).port(1).is_winner(1));
        db.insert_player(a_mock_player_with(game1).character_id(9).port(2).is_winner(0));

        // Game 2: Marth won
        let game2 = db.add_game(folder, "marth_win.slp");
        db.insert_player(a_mock_player_with(game2).character_id(9).port(1).is_winner(1));
        db.insert_player(a_mock_player_with(game2).character_id(2).port(2).is_winner(0));

        // Game 3: Marth lost again (Falco won)
        let game3 = db.add_game(folder, "marth_lose2.slp");
        db.insert_player(a_mock_player_with(game3).character_id(20).port(1).is_winner(1));
        db.insert_player(a_mock_player_with(game3).character_id(9).port(2).is_winner(0));

        // Query: Marth lost (any opponent) - uses PlayerFilter with mustBeWinner: false
        let results = db.search_games(Some(folder), json!([{ "type": "player", "characterIds": [9], "mustBeWinner": false }]));

        // Should get games where Marth (character 9) was a loser
        assert_names_contain(&results, &["marth_lose1.slp", "marth_lose2.slp"]);
        // Should NOT include game2 where Marth won
        assert!(!names(&results).contains(&"marth_win.slp"));
    }

    #[test]
    fn should_not_return_same_game_for_fox_gt_and_gt_marth_queries() {
        let db = Db::new();
        let folder = "/replays";

        // Game: Fox (port 1) beat Marth (port 2)
        let game1 = db.add_game(folder, "fox_vs_marth.slp");
        db.insert_player(a_mock_player_with(game1).character_id(2).port(1).is_winner(1)); // Fox won
        db.insert_player(a_mock_player_with(game1).character_id(9).port(2).is_winner(0)); // Marth lost

        // Query 1: Fox won (any opponent) - should return game1
        let results_fox_win = db.search_games(FOLDER, json!([{ "type": "player", "characterIds": [2], "mustBeWinner": true }]));

        // The fix ensures that for full matchup (fox>marth), it uses MatchupFilter which is CORRELATED
        // So now "fox>marth" returns ONLY games where Fox beat Marth (specific matchup)
        // And "fox>" returns games where Fox won (any opponent)
        // And ">marth" returns games where Marth lost (any opponent)

        // Verify both queries return game1 (because in this game Fox won AND Marth lost)
        let results_marth_lost =
            db.search_games(FOLDER, json!([{ "type": "player", "characterIds": [9], "mustBeWinner": false }]));

        // Both should return game1
        assert_eq!(results_fox_win.len(), 1);
        assert_eq!(results_fox_win[0].name, "fox_vs_marth.slp");
        assert_eq!(results_marth_lost.len(), 1);
        assert_eq!(results_marth_lost[0].name, "fox_vs_marth.slp");

        // But now they use DIFFERENT filter types internally:
        // - fox> uses PlayerFilter with mustBeWinner: true (single-sided)
        // - >marth uses PlayerFilter with mustBeWinner: false (single-sided)
        // Both happen to return the same game here, but they're semantically different queries
    }
}
