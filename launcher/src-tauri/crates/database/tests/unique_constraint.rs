//! tests/unique_constraint.test.ts, case by case ("file_id unique constraint").

mod common;

use ppo_database::{FileRepository, GameRepository};

use common::{a_mock_file_with, a_mock_game_with, init_test_db};

#[test]
fn should_enforce_1_to_1_relationship_between_file_and_game() {
    let db = init_test_db();
    // Create a file
    let file_id = FileRepository::insert_file(&db, &a_mock_file_with("/replays", "test.slp")).unwrap()._id;

    // Insert first game - should succeed
    GameRepository::insert_game(&db, &a_mock_game_with(file_id)).unwrap();

    // Try to insert second game with same file_id - should fail
    let action = GameRepository::insert_game(&db, &a_mock_game_with(file_id));
    assert_eq!(action.unwrap_err().to_string(), "SqliteError: UNIQUE constraint failed: game.file_id");
}

#[test]
fn should_allow_different_games_for_different_files() {
    let db = init_test_db();
    // Create two files
    let file_id1 = FileRepository::insert_file(&db, &a_mock_file_with("/replays", "test1.slp")).unwrap()._id;
    let file_id2 = FileRepository::insert_file(&db, &a_mock_file_with("/replays", "test2.slp")).unwrap()._id;

    // Insert games for both files - should succeed
    let game1 = GameRepository::insert_game(&db, &a_mock_game_with(file_id1)).unwrap();
    let game2 = GameRepository::insert_game(&db, &a_mock_game_with(file_id2)).unwrap();

    // Both games should exist with correct file_ids
    assert_eq!(game1.file_id, file_id1);
    assert_eq!(game2.file_id, file_id2);

    // Verify they have different game IDs
    assert_ne!(game1._id, game2._id);
}
