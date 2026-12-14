//! Holds the repositories to a golden file of tests/golden/queries.golden.ts: the same rows are
//! added through them, then every call must compile the SQL kysely compiled (text and parameters)
//! and answer what the TypeScript answered, key order, row order and types included.

use ppo_database::filters::types::ReplayFilter;
use ppo_database::repositories::{OrderBy, SearchGamesOptions};
use ppo_database::schema::{NewFile, NewGame, NewPlayer};
use ppo_database::sqlite::{all_objects, capture_statements, Statement};
use ppo_database::{Connection, DatabaseError, FileRepository, GameRepository, PlayerRepository};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use super::{golden_json, init_test_db};

fn parse<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap_or_else(|err| panic!("{err}: {value}"))
}

/// JSON text, where a number is written as JavaScript writes it (1677 for 1677.0).
fn text(value: &Value) -> String {
    serde_json::to_string(&normal(value)).unwrap()
}

fn normal(value: &Value) -> Value {
    match value {
        Value::Number(number) => match number.as_f64() {
            Some(float) if number.is_f64() && float.trunc() == float && float.abs() < 9.0e15 => json!(float as i64),
            _ => value.clone(),
        },
        Value::Array(list) => Value::Array(list.iter().map(normal).collect()),
        Value::Object(map) => Value::Object(map.iter().map(|(key, value)| (key.clone(), normal(value))).collect()),
        other => other.clone(),
    }
}

fn same_statements(what: &str, ours: &[Statement], theirs: &[(String, Value)]) {
    assert_eq!(ours.len(), theirs.len(), "{what}: statements {ours:?}");
    for (ours, (sql, parameters)) in ours.iter().zip(theirs) {
        assert_eq!(&ours.sql, sql, "{what}");
        let ours_parameters = Value::Array(ours.parameters.iter().map(|p| p.to_json()).collect());
        assert_eq!(text(&ours_parameters), text(parameters), "{what}: parameters of {sql}");
    }
}

fn folder_of(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn dump(db: &Connection, table: &str) -> Value {
    let rows = all_objects(db, &Statement::raw(format!("select * from {table} order by _id"))).unwrap();
    Value::Array(rows.into_iter().map(Value::Object).collect())
}

/// One call of `calls`: its answer as JSON, or its error as the TypeScript's `String(err)`.
fn call(db: &Connection, name: &str, args: &[Value]) -> Result<Value, DatabaseError> {
    let strings = |value: &Value| value.as_str().unwrap().to_string();
    let ids = || args.iter().map(|id| id.as_i64().unwrap()).collect::<Vec<i64>>();
    Ok(match name {
        "FileRepository.findAllFilesInFolder" => json!(FileRepository::find_all_files_in_folder(db, &strings(&args[0]))?),
        "FileRepository.findFoldersUnder" => json!(FileRepository::find_folders_under(db, &strings(&args[0]))?),
        "FileRepository.findTotalSizeByFolder" => json!(FileRepository::find_total_size_by_folder(db, &strings(&args[0]))?),
        "FileRepository.deleteFileById" => {
            json!([{ "numDeletedRows": FileRepository::delete_file_by_id(db, &ids())?.num_deleted_rows }])
        }
        "FileRepository.insertFile" => json!(FileRepository::insert_file(db, &parse::<NewFile>(&args[0]))?),
        "GameRepository.insertGame" => json!(GameRepository::insert_game(db, &parse::<NewGame>(&args[0]))?),
        "GameRepository.findGameByFileId" => json!(GameRepository::find_game_by_file_id(db, args[0].as_i64().unwrap())?),
        "GameRepository.findGameByFolderAndFilename" => {
            json!(GameRepository::find_game_by_folder_and_filename(db, &strings(&args[0]), &strings(&args[1]))?)
        }
        "GameRepository.gameBuilds" => json!(GameRepository::game_builds(db, folder_of(&args[0]).as_deref())?),
        "GameRepository.countGames" => {
            json!(GameRepository::count_games(db, folder_of(&args[0]).as_deref(), &parse::<Vec<ReplayFilter>>(&args[1]))?)
        }
        "GameRepository.getAllFilePaths" => json!(GameRepository::get_all_file_paths(
            db,
            folder_of(&args[0]).as_deref(),
            &parse::<Vec<ReplayFilter>>(&args[1]),
            parse::<OrderBy>(&args[2]),
        )?),
        "GameRepository.versionCounts" => json!(GameRepository::version_counts(db)?),
        "PlayerRepository.searchPlayers" => {
            json!(PlayerRepository::search_players(db, &strings(&args[0]), args[1].as_f64().unwrap())?)
        }
        "PlayerRepository.insertPlayer" => {
            let players: Vec<NewPlayer> = args.iter().map(parse).collect();
            json!(PlayerRepository::insert_player(db, &players)?)
        }
        "PlayerRepository.findAllPlayersByGame" => {
            let map = PlayerRepository::find_all_players_by_game(db, &ids())?;
            // A Map's entries.
            Value::Array(map.into_iter().map(|(game, players)| json!([game, players])).collect())
        }
        other => panic!("no such call: {other}"),
    })
}

fn check_call(db: &Connection, entry: &Value) {
    let name = entry["fn"].as_str().unwrap();
    let args = entry["args"].as_array().unwrap();
    let what = format!("{name}({})", serde_json::to_string(args).unwrap().chars().take(300).collect::<String>());
    let (answer, statements) = capture_statements(|| call(db, name, args));
    let theirs: Vec<(String, Value)> = entry["sql"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["sql"].as_str().unwrap().to_string(), s["parameters"].clone()))
        .collect();
    match (&answer, entry.get("error")) {
        (Err(error), Some(expected)) => assert_eq!(error.to_string(), expected.as_str().unwrap(), "{what}"),
        (Ok(answer), None) => assert_eq!(text(answer), text(&entry["result"]), "{what}"),
        (ours, theirs) => panic!("{what}: {ours:?} but the original gave {theirs:?}"),
    }
    same_statements(&what, &statements, &theirs);
}

/// A search of `searches` or of a walk's `pages`.
fn check_search(db: &Connection, folder: Option<&str>, filters: &[ReplayFilter], entry: &Value, what: &str) {
    let options: SearchGamesOptions = parse(&entry["options"]);
    let (answer, statements) = capture_statements(|| GameRepository::search_games(db, folder, filters, &options));
    if let Some(expected) = entry.get("error") {
        assert_eq!(answer.unwrap_err().to_string(), expected.as_str().unwrap(), "{what}");
        return;
    }
    let rows = answer.unwrap_or_else(|err| panic!("{what}: {err:?}"));
    same_statements(what, &statements, &[(entry["sql"].as_str().unwrap().to_string(), entry["parameters"].clone())]);
    let ids: Vec<i64> = rows.iter().map(|row| row._id).collect();
    ppo_common::assert_json_eq!(json!(ids), entry["ids"], "{what}: {}", entry["sql"]);
    if let Some(full) = entry.get("rowsFull") {
        assert_eq!(text(&json!(rows)), text(full), "{what}");
    }
}

/// One entry of `inserts`: a row (or a game's players) through its repository.
pub fn insert(db: &Connection, insert: &Value) -> Result<(), DatabaseError> {
    let args = insert["args"].as_array().unwrap();
    match insert["fn"].as_str().unwrap() {
        "insertFile" => drop(FileRepository::insert_file(db, &parse::<NewFile>(&args[0]))?),
        "insertGame" => {
            let new_game: NewGame = parse(&args[0]);
            let game = GameRepository::insert_game(db, &new_game)?;
            assert_eq!(game.file_id, new_game.file_id);
        }
        "insertPlayer" => {
            let players: Vec<NewPlayer> = args.iter().map(parse).collect();
            let records = PlayerRepository::insert_player(db, &players)?;
            // In the order given.
            assert_eq!(records.iter().map(|r| r.port).collect::<Vec<_>>(), players.iter().map(|p| p.port).collect::<Vec<_>>());
        }
        other => panic!("{other}"),
    }
    Ok(())
}

/// The whole of `queries.<variant>.json.gz`, in a new database.
pub fn check(variant: &str) {
    let golden = golden_json(&format!("queries.{variant}.json.gz"));
    let db = init_test_db();

    // The rows, through the repositories.
    for entry in golden["inserts"].as_array().unwrap() {
        insert(&db, entry).unwrap();
    }
    check_filled(&db, &golden);
}

/// The same for a database that has the rows already: the tables, then every call, search and
/// walk, then the deletes.
pub fn check_filled(db: &Connection, golden: &Value) {
    for table in ["file", "game", "player"] {
        let ours = dump(db, table);
        let theirs = &golden["tables"][table];
        assert_eq!(ours.as_array().unwrap().len(), theirs.as_array().unwrap().len(), "{table}");
        for (ours, theirs) in ours.as_array().unwrap().iter().zip(theirs.as_array().unwrap()) {
            assert_eq!(text(ours), text(theirs), "{table}");
        }
        // Each value's storage class (integer, real, text, null).
        let columns: Vec<String> = all_objects(db, &Statement::raw(format!("select name from pragma_table_info('{table}')")))
            .unwrap()
            .into_iter()
            .map(|row| format!("substr(typeof(\"{}\"), 1, 1)", row["name"].as_str().unwrap()))
            .collect();
        let types = all_objects(db, &Statement::raw(format!("select {} as t from {table} order by _id", columns.join(" || ")))).unwrap();
        let types: Vec<Value> = types.into_iter().map(|row| row["t"].clone()).collect();
        ppo_common::assert_json_eq!(Value::Array(types), golden["types"][table], "{table}: types");
    }

    // The calls up to the ones that delete: the searches were made before those.
    let calls = golden["calls"].as_array().unwrap();
    let first_delete = calls.iter().position(|c| c["fn"] == "FileRepository.deleteFileById").unwrap();
    for entry in &calls[..first_delete] {
        check_call(db, entry);
    }

    let files = golden["tables"]["file"].as_array().unwrap();
    let searches = golden["searches"].as_array().unwrap();
    for (index, entry) in searches.iter().enumerate() {
        let folder = folder_of(&entry["folder"]);
        let filters: Vec<ReplayFilter> = parse(&entry["filters"]);
        let what = format!("search {index} {} {}", entry["filters"], entry["options"]);
        check_search(db, folder.as_deref(), &filters, entry, &what);
        if let Some(count) = entry.get("count") {
            ppo_common::assert_json_eq!(json!(GameRepository::count_games(db, folder.as_deref(), &filters).unwrap()), *count, "{what}: count");
            let order: OrderBy = parse(&entry["options"]["orderBy"]);
            let paths = GameRepository::get_all_file_paths(db, folder.as_deref(), &filters, order).unwrap();
            let ids: Vec<Value> = paths
                .iter()
                .map(|path| {
                    files.iter().find(|f| f["folder"] == path.folder.as_str() && f["name"] == path.name.as_str()).unwrap()["_id"].clone()
                })
                .collect();
            ppo_common::assert_json_eq!(Value::Array(ids), entry["pathFileIds"], "{what}: paths");
        }
    }

    for walk in golden["pages"].as_array().unwrap() {
        let folder = folder_of(&walk["folder"]);
        let filters: Vec<ReplayFilter> = parse(&walk["filters"]);
        for (index, page) in walk["pages"].as_array().unwrap().iter().enumerate() {
            let what = format!("page {index} of {} {} {}", walk["filters"], walk["orderBy"], page["options"]);
            check_search(db, folder.as_deref(), &filters, page, &what);
        }
    }

    for entry in &calls[first_delete..] {
        check_call(db, entry);
    }
    for table in ["file", "game", "player"] {
        let ids: Vec<Value> = dump(db, table).as_array().unwrap().iter().map(|row| row["_id"].clone()).collect();
        ppo_common::assert_json_eq!(Value::Array(ids), golden["after"]["ids"][table], "{table} after the deletes");
    }
}
