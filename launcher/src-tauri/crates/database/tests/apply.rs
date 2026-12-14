//! filters/apply.test.ts, case by case (a module for each `describe`).

mod common;

use ppo_database::schema::{NewFile, NewGame, NewPlayer};
use ppo_database::sqlite::{all_objects, Param, Statement};
use ppo_database::{Connection, FileRepository, GameRepository, PlayerRepository};
use serde_json::{json, Map, Value};

use common::{filtered_rows, filters, init_test_db, names_of};

fn insert_file(db: &Connection, name: &str, size_bytes: i64) -> i64 {
    let file = NewFile { _id: None, name: name.into(), folder: "/test".into(), size_bytes: Some(size_bytes), birth_time: None };
    FileRepository::insert_file(db, &file).unwrap()._id
}

fn insert_game(db: &Connection, game: NewGame) -> i64 {
    GameRepository::insert_game(db, &game).unwrap()._id
}

fn players_of(db: &Connection, game_id: &Value) -> Vec<Map<String, Value>> {
    let statement =
        Statement::new("select * from \"player\" where \"game_id\" = ?", vec![Param::from(game_id.as_i64().unwrap())]);
    all_objects(db, &statement).unwrap()
}

mod text_search_filter {
    use super::*;

    fn db() -> Connection {
        let db = init_test_db();
        insert_mock_data(&db);
        db
    }

    #[test]
    fn should_generate_valid_sql_for_text_search_filter() {
        let _db = db();
        let filter = filters(json!([{ "type": "textSearch", "query": "mango" }]));

        // This should not throw an error
        let sql = ppo_database::filters::apply::select_all_filtered(&filter);
        assert!(!sql.sql.is_empty());
        assert!(sql.sql.to_lowercase().contains("like"));
    }

    #[test]
    fn should_find_games_by_connect_code() {
        let results = filtered_rows(&db(), json!([{ "type": "textSearch", "query": "ALFA" }]));

        // Should only find game001.slp (ALFA only appears in connect_code)
        assert_eq!(results.len(), 1);
        assert_eq!(results[0]["name"], "game001.slp");
    }

    #[test]
    fn should_find_games_by_display_name() {
        let results = filtered_rows(&db(), json!([{ "type": "textSearch", "query": "Zain" }]));

        // Should only find game002.slp (Zain only appears in display_name)
        assert_eq!(results.len(), 1);
        assert_eq!(results[0]["name"], "game002.slp");
    }

    #[test]
    fn should_find_games_by_tag() {
        let results = filtered_rows(&db(), json!([{ "type": "textSearch", "query": "GG" }]));

        // Should only find game003.slp (GG only appears in tag)
        assert_eq!(results.len(), 1);
        assert_eq!(results[0]["name"], "game003.slp");
    }

    #[test]
    fn should_find_games_by_filename() {
        let results = filtered_rows(&db(), json!([{ "type": "textSearch", "query": "tournament" }]));

        assert!(!results.is_empty());
        assert_eq!(results[0]["name"], "tournament_finals.slp");
    }

    #[test]
    fn should_be_case_insensitive() {
        let results = filtered_rows(
            &db(),
            json!([{ "type": "textSearch", "query": "zain" /* lowercase */ }]),
        );

        // Should find game002.slp (Zain is stored with capital Z but search is lowercase)
        assert_eq!(results.len(), 1);
        assert_eq!(results[0]["name"], "game002.slp");
    }

    #[test]
    fn should_not_find_games_that_do_not_match() {
        let results = filtered_rows(&db(), json!([{ "type": "textSearch", "query": "nonexistent" }]));

        assert_eq!(results.len(), 0);
    }

    #[test]
    fn should_only_search_file_name_when_search_file_name_only_is_true() {
        let results = filtered_rows(&db(), json!([{ "type": "textSearch", "query": "ALFA", "searchFileNameOnly": true }]));

        // Should find nothing (ALFA only appears in connect_code, not filename)
        assert_eq!(results.len(), 0);
    }

    #[test]
    fn should_handle_empty_query_gracefully() {
        let results = filtered_rows(&db(), json!([{ "type": "textSearch", "query": "" }]));

        // Empty query should return all results (no filter applied)
        assert_eq!(results.len(), 4);
    }

    fn insert_mock_data(db: &Connection) {
        // Insert test data with non-overlapping search terms
        // Game 1: Has unique connect code "ALFA#0" that doesn't appear anywhere else
        let file_id1 = insert_file(db, "game001.slp", 1000);
        // Game 2: Has unique display name "Zain" that doesn't appear anywhere else
        let file_id2 = insert_file(db, "game002.slp", 2000);
        // Game 3: Has unique tag "GG" that doesn't appear anywhere else
        let file_id3 = insert_file(db, "game003.slp", 3000);
        // Game 4: Has unique filename "tournament_finals" but generic player names
        let file_id4 = insert_file(db, "tournament_finals.slp", 4000);

        let game = |file_id: i64, last_frame: i64| NewGame { file_id, mode: Some(8), last_frame: Some(last_frame), ..NewGame::default() };
        let game_id1 = insert_game(db, game(file_id1, 5000));
        let game_id2 = insert_game(db, game(file_id2, 3000));
        let game_id3 = insert_game(db, game(file_id3, 4000));
        let game_id4 = insert_game(db, game(file_id4, 4500));

        // Insert players with non-overlapping identifiers
        let player = |game_id: i64, port: i64, connect_code: &str, display_name: &str, tag: &str| NewPlayer {
            game_id,
            port,
            connect_code: Some(connect_code.into()),
            display_name: Some(display_name.into()),
            tag: Some(tag.into()),
            ..NewPlayer::default()
        };
        PlayerRepository::insert_player(
            db,
            &[
                // Game 1: Has unique connect code "ALFA#0"
                player(game_id1, 1, "ALFA#0", "PlayerOne", "Team1"),
                player(game_id1, 2, "BETA#1", "PlayerTwo", "Team2"),
                // Game 2: Has unique display name "Zain"
                player(game_id2, 1, "CODE#111", "Zain", "TeamA"),
                player(game_id2, 2, "CODE#222", "PlayerB", "TeamB"),
                // Game 3: Has unique tag "GG"
                player(game_id3, 1, "TEST#333", "PlayerX", "GG"),
                player(game_id3, 2, "TEST#444", "PlayerY", "EZ"),
                // Game 4: Generic player names, searchable only by filename
                player(game_id4, 1, "PLYR#555", "Generic1", "Tag1"),
                player(game_id4, 2, "PLYR#666", "Generic2", "Tag2"),
            ],
        )
        .unwrap();
    }
}

mod filter_negation {
    use super::*;

    fn db() -> Connection {
        let db = init_test_db();
        insert_mock_data_with_characters(&db);
        db
    }

    #[test]
    fn should_exclude_games_with_specific_character_when_negated() {
        let db = db();
        // Without negation: should find games with Marth (character ID 9)
        let normal_results = filtered_rows(&db, json!([{ "type": "player", "characterIds": [9] }]));
        assert!(!normal_results.is_empty());

        // With negation: should exclude games with Marth
        let negated_results = filtered_rows(&db, json!([{ "type": "player", "characterIds": [9], "negate": true }]));

        // Total games should equal normal + negated
        let all_results = filtered_rows(&db, json!([]));
        assert_eq!(normal_results.len() + negated_results.len(), all_results.len());

        // Negated results should not contain any games from normal results
        let negated_file_ids: Vec<&Value> = negated_results.iter().map(|r| &r["_id"]).collect();
        let overlap = normal_results.iter().filter(|r| negated_file_ids.contains(&&r["_id"])).count();
        assert_eq!(overlap, 0);
    }

    #[test]
    fn should_exclude_games_on_specific_stage_when_negated() {
        let results = filtered_rows(
            &db(),
            json!([{ "type": "stage", "stageIds": [31] /* Battlefield */, "negate": true }]),
        );

        // Verify none of the results are on Battlefield
        for result in &results {
            assert_ne!(result["stage"], 31);
        }
        // (The original asserts nothing when no row comes back; two do.)
        assert_eq!(names_of(&results), ["falco_vs_sheik_fd.slp", "fox_vs_falco_yoshi.slp"]);
    }

    #[test]
    fn should_exclude_games_matching_text_search_when_negated() {
        let db = db();
        let results = filtered_rows(&db, json!([{ "type": "textSearch", "query": "MARTH", "negate": true }]));

        // Verify none of the results contain "MARTH" in connect_code
        // (We set up test data where "MARTH" only appears in connect_code)
        for result in &results {
            let players = players_of(&db, &result["_id"]);
            let has = |p: &Map<String, Value>, column: &str| p[column].as_str().is_some_and(|text| text.contains("MARTH"));
            let has_marth = players.iter().any(|p| has(p, "connect_code") || has(p, "display_name") || has(p, "tag"));
            assert!(!has_marth);
        }
        assert_eq!(names_of(&results), ["falco_vs_sheik_fd.slp", "fox_vs_falco_yoshi.slp"]);
    }

    #[test]
    fn should_combine_positive_and_negative_filters() {
        let db = db();
        // Find games with Fox (character ID 2) but not on Battlefield (stage ID 31)
        let results = filtered_rows(
            &db,
            json!([
                { "type": "player", "characterIds": [2] /* Fox */ },
                { "type": "stage", "stageIds": [31] /* Battlefield */, "negate": true },
            ]),
        );

        // Verify all results:
        // 1. Have at least one player with Fox (character ID 2)
        // 2. Are not on Battlefield (stage ID 31)
        for result in &results {
            assert_ne!(result["stage"], 31);

            let players = players_of(&db, &result["_id"]);
            let has_fox = players.iter().any(|p| p["character_id"] == 2);
            assert!(has_fox);
        }
        assert_eq!(names_of(&results), ["fox_vs_falco_yoshi.slp"]);
    }

    fn insert_mock_data_with_characters(db: &Connection) {
        let game = |file_id: i64, stage: i64, last_frame: i64| NewGame {
            file_id,
            mode: Some(8),
            stage: Some(stage),
            last_frame: Some(last_frame),
            ..NewGame::default()
        };
        let player = |game_id: i64, port: i64, connect_code: &str, character_id: i64, display_name: &str, tag: &str| NewPlayer {
            game_id,
            port,
            connect_code: Some(connect_code.into()),
            character_id: Some(character_id),
            display_name: Some(display_name.into()),
            tag: Some(tag.into()),
            ..NewPlayer::default()
        };

        // Game 1: Fox vs Marth on Battlefield
        let file_id1 = insert_file(db, "fox_vs_marth_bf.slp", 1000);
        let game_id1 = insert_game(db, game(file_id1, 31, 5000));
        PlayerRepository::insert_player(
            db,
            &[player(game_id1, 1, "FOX#123", 2, "Player1", "FOX"), player(game_id1, 2, "MARTH#456", 9, "Player2", "MARTH")],
        )
        .unwrap();

        // Game 2: Falco vs Sheik on Final Destination
        let file_id2 = insert_file(db, "falco_vs_sheik_fd.slp", 2000);
        let game_id2 = insert_game(db, game(file_id2, 32, 4000));
        PlayerRepository::insert_player(
            db,
            &[player(game_id2, 1, "FALCO#789", 20, "Player3", "FALCO"), player(game_id2, 2, "SHEIK#101", 19, "Player4", "SHEIK")],
        )
        .unwrap();

        // Game 3: Fox vs Falco on Yoshis Story
        let file_id3 = insert_file(db, "fox_vs_falco_yoshi.slp", 3000);
        let game_id3 = insert_game(db, game(file_id3, 8, 3500));
        PlayerRepository::insert_player(
            db,
            &[player(game_id3, 1, "FOX#999", 2, "Player5", "FOX"), player(game_id3, 2, "FALCO#888", 20, "Player6", "FALCO")],
        )
        .unwrap();
    }
}

mod duration_filter {
    use super::*;
    use ppo_database::filters::DURATION_OFFSET;

    fn game(db: &Connection, file_id: i64, last_frame: f64) {
        insert_game(db, NewGame { file_id, mode: Some(8), last_frame: Some(last_frame as i64), ..NewGame::default() });
    }

    #[test]
    fn should_filter_games_by_minimum_duration_accounting_for_offset() {
        let db = init_test_db();
        // User searches for 30s (1800 frames)
        // Backend applies: last_frame >= 1800 + DURATION_OFFSET = 1800 - 123 = 1777
        // So raw last_frame must be >= 1777 to be included
        let user_search_frames = 1800.0;
        let min_raw_frame = user_search_frames + DURATION_OFFSET;

        let file_id1 = insert_file(&db, "just_under.slp", 1000);
        let file_id2 = insert_file(&db, "at_boundary.slp", 2000);
        let file_id3 = insert_file(&db, "just_over.slp", 3000);

        // Game at boundary: last_frame = 1777 should be included (1777 >= 1777)
        game(&db, file_id2, min_raw_frame);
        // Game just under: last_frame = 1776 should be excluded (1776 < 1777)
        game(&db, file_id1, min_raw_frame - 1.0);
        // Game just over: last_frame = 1778 should be included (1778 >= 1777)
        game(&db, file_id3, min_raw_frame + 1.0);

        let results = filtered_rows(&db, json!([{ "type": "duration", "minFrames": user_search_frames }]));

        assert_eq!(results.len(), 2);
        let names = names_of(&results);
        assert!(["at_boundary.slp", "just_over.slp"].iter().all(|name| names.iter().any(|n| n == name)));
        assert!(!names.iter().any(|n| n == "just_under.slp"));
    }

    #[test]
    fn should_filter_games_by_maximum_duration_accounting_for_offset() {
        let db = init_test_db();
        // User searches for max 30s (1800 frames)
        // Backend applies: last_frame <= 1800 + DURATION_OFFSET = 1800 - 123 = 1777
        // So raw last_frame must be <= 1777 to be included
        let user_search_frames = 1800.0;
        let max_raw_frame = user_search_frames + DURATION_OFFSET;

        let file_id1 = insert_file(&db, "just_under.slp", 1000);
        let file_id2 = insert_file(&db, "at_boundary.slp", 2000);
        let file_id3 = insert_file(&db, "just_over.slp", 3000);

        // Game at boundary: last_frame = 1777 should be included (1777 <= 1777)
        game(&db, file_id2, max_raw_frame);
        // Game just under: last_frame = 1776 should be included (1776 <= 1777)
        game(&db, file_id1, max_raw_frame - 1.0);
        // Game just over: last_frame = 1778 should be excluded (1778 > 1777)
        game(&db, file_id3, max_raw_frame + 1.0);

        let results = filtered_rows(&db, json!([{ "type": "duration", "maxFrames": user_search_frames }]));

        assert_eq!(results.len(), 2);
        let names = names_of(&results);
        assert!(["just_under.slp", "at_boundary.slp"].iter().all(|name| names.iter().any(|n| n == name)));
        assert!(!names.iter().any(|n| n == "just_over.slp"));
    }

    #[test]
    fn should_filter_games_by_duration_range_accounting_for_offset() {
        let db = init_test_db();
        // User searches for min 10s (600 frames), max 45s (2700 frames)
        // Backend applies:
        //   min: last_frame >= 600 + DURATION_OFFSET = 600 - 123 = 477
        //   max: last_frame <= 2700 + DURATION_OFFSET = 2700 - 123 = 2577
        let user_min_frames = 600.0;
        let user_max_frames = 2700.0;
        let min_raw_frame = user_min_frames + DURATION_OFFSET;
        let max_raw_frame = user_max_frames + DURATION_OFFSET;

        let file_id1 = insert_file(&db, "below_range.slp", 1000);
        let file_id2 = insert_file(&db, "at_min_boundary.slp", 2000);
        let file_id3 = insert_file(&db, "in_range.slp", 3000);
        let file_id4 = insert_file(&db, "at_max_boundary.slp", 4000);
        let file_id5 = insert_file(&db, "above_range.slp", 5000);

        // Below range: last_frame = 476 (< 477) - should be excluded
        game(&db, file_id1, min_raw_frame - 1.0);
        // At min boundary: last_frame = 477 (>= 477 && <= 2577) - should be included
        game(&db, file_id2, min_raw_frame);
        // In range: last_frame = 1500 (>= 477 && <= 2577) - should be included
        game(&db, file_id3, 1500.0);
        // At max boundary: last_frame = 2577 (>= 477 && <= 2577) - should be included
        game(&db, file_id4, max_raw_frame);
        // Above range: last_frame = 2578 (> 2577) - should be excluded
        game(&db, file_id5, max_raw_frame + 1.0);

        let results =
            filtered_rows(&db, json!([{ "type": "duration", "minFrames": user_min_frames, "maxFrames": user_max_frames }]));

        assert_eq!(results.len(), 3);
        let names = names_of(&results);
        assert!(["at_min_boundary.slp", "in_range.slp", "at_max_boundary.slp"].iter().all(|name| names.iter().any(|n| n == name)));
        assert!(!names.iter().any(|n| n == "below_range.slp"));
        assert!(!names.iter().any(|n| n == "above_range.slp"));
    }

    #[test]
    fn should_verify_duration_offset_constant_is_minus_123() {
        assert_eq!(DURATION_OFFSET, -123.0);
    }
}
