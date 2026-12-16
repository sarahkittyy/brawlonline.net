//! The repositories on the tests' database: adding, finding and deleting files, games and players.

mod common;

use ppo_database::schema::{NewFile, NewPlayer};
use ppo_database::sqlite::{run, Param, Statement};
use ppo_database::{Connection, FileRepository, GameRepository, PlayerRepository};

use common::{a_mock_file, a_mock_file_with, a_mock_game_with, a_mock_player_with, get_row_count, init_test_db};

fn add_mock_game(db: &Connection) -> (i64, i64) {
    let file_id = FileRepository::insert_file(db, &a_mock_file()).unwrap()._id;
    let game_id = GameRepository::insert_game(db, &a_mock_game_with(file_id)).unwrap()._id;
    (file_id, game_id)
}

#[test]
fn should_count_total_folder_size() {
    let db = init_test_db();
    let folder = "folder";
    let sized = |name: &str, size_bytes: i64| NewFile { size_bytes: Some(size_bytes), ..a_mock_file_with(folder, name) };
    FileRepository::insert_file(&db, &sized("foo", 10)).unwrap();
    assert_eq!(FileRepository::find_total_size_by_folder(&db, folder).unwrap(), 10);
    FileRepository::insert_file(&db, &sized("bar", 20)).unwrap();
    assert_eq!(FileRepository::find_total_size_by_folder(&db, folder).unwrap(), 30);
    FileRepository::insert_file(&db, &sized("baz", 30)).unwrap();
    assert_eq!(FileRepository::find_total_size_by_folder(&db, folder).unwrap(), 60);
}

#[test]
fn should_disallow_files_with_the_same_folder_and_filename() {
    let db = init_test_db();
    FileRepository::insert_file(&db, &a_mock_file_with("folder", "name")).unwrap();
    FileRepository::insert_file(&db, &a_mock_file_with("folder", "different_name")).unwrap();
    FileRepository::insert_file(&db, &a_mock_file_with("different_folder", "name")).unwrap();

    assert_eq!(get_row_count(&db, "file"), 3);

    let action = FileRepository::insert_file(&db, &a_mock_file_with("folder", "name"));
    assert_eq!(action.unwrap_err().to_string(), "SqliteError: UNIQUE constraint failed: file.folder, file.name");
}

#[test]
fn should_delete_games_when_files_are_deleted() {
    let db = init_test_db();
    let (file_id, _) = add_mock_game(&db);
    assert_eq!(get_row_count(&db, "file"), 1);
    assert_eq!(get_row_count(&db, "game"), 1);

    FileRepository::delete_file_by_id(&db, &[file_id]).unwrap();
    assert_eq!(get_row_count(&db, "file"), 0);
    assert_eq!(get_row_count(&db, "game"), 0);
}

#[test]
fn should_delete_players_when_games_are_deleted() {
    let db = init_test_db();
    let (_, game_id) = add_mock_game(&db);
    assert_eq!(get_row_count(&db, "game"), 1);

    PlayerRepository::insert_player(&db, &[a_mock_player_with(game_id)]).unwrap();
    assert_eq!(get_row_count(&db, "player"), 1);

    run(&db, &Statement::new("delete from \"game\" where \"_id\" = ?", vec![Param::from(game_id)])).unwrap();
    assert_eq!(get_row_count(&db, "game"), 0);
    assert_eq!(get_row_count(&db, "player"), 0);
}

#[test]
fn should_disallow_adding_the_same_player_for_the_same_game() {
    let db = init_test_db();
    let (_, game_id) = add_mock_game(&db);
    let on_port = |port: i64| NewPlayer { port, ..a_mock_player_with(game_id) };
    PlayerRepository::insert_player(&db, &[on_port(1)]).unwrap();
    PlayerRepository::insert_player(&db, &[on_port(2)]).unwrap();
    assert_eq!(get_row_count(&db, "player"), 2);

    let action = PlayerRepository::insert_player(&db, &[on_port(2)]);
    assert_eq!(action.unwrap_err().to_string(), "SqliteError: UNIQUE constraint failed: player.game_id, player.port");
}
