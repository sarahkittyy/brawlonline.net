//! The small parts of the replay list against what the TypeScript gave (tests/golden/list_units.golden.ts):
//! a page's token, the truncation of a page, a game's start time, a row as the page's FileResult, a
//! game's ending; and what they take from JavaScript and Node (`parseInt`, `path.dirname`, the order
//! of an object's keys).

mod common;

use common::{golden, Diffs};
use ppo_database::repositories::GameAndFileRecord;
use ppo_database::schema::PlayerRecord;
use ppo_replays::database_replay_provider::continuation::Continuation;
use ppo_replays::database_replay_provider::game_ending_of;
use ppo_replays::database_replay_provider::infer_start_time::infer_start_time_in;
use ppo_replays::database_replay_provider::record_mapper::map_game_record_to_file_result;
use ppo_replays::js;
use ppo_common::node_path::Flavor;
use ppo_replays::replay_format::ReplayEnd;
use serde_json::{json, Value};

/// A number as the golden files write one (NaN and -0 tagged).
fn number(n: f64) -> Value {
    let mut out = Vec::new();
    let mut serializer = serde_json::Serializer::new(&mut out);
    ppo_ipc::js::number::serialize(&n, &mut serializer).unwrap();
    serde_json::from_slice(&out).unwrap()
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
}

#[test]
fn a_pages_token_reads_as_the_typescript_reads_it() {
    let file = golden("list_units");
    let mut diffs = Diffs::default();
    for case in file["continuation"].as_array().unwrap() {
        let token = case["token"].as_str().unwrap();
        let ours = match Continuation::from_string(Some(token)) {
            Some(c) => json!({ "value": c.get_value(), "nextIdInclusive": number(c.get_next_id_inclusive()) }),
            None => Value::Null,
        };
        diffs.check(&format!("token {token:?}"), &ours, &case["parsed"]);
    }
    assert!(Continuation::from_string(None).is_none());
    diffs.finish("continuation");
}

#[test]
fn a_page_is_cut_and_its_token_made_as_the_typescript_does() {
    let file = golden("list_units");
    let mut diffs = Diffs::default();
    for case in file["truncate"].as_array().unwrap() {
        if let Some(n) = case.get("n") {
            let (n, limit) = (n.as_u64().unwrap(), case["limit"].as_f64().unwrap());
            // (`{ value: "v<i>", id: i * 3 }`)
            let records: Vec<(String, f64)> = (0..n).map(|i| (format!("v{i}"), (i * 3) as f64)).collect();
            let truncated = Continuation::truncate(records, limit, |item| match item {
                Some((value, id)) => Ok((value.clone(), *id)),
                None => Err("Cannot read properties of undefined (reading 'value')"),
            });
            let ours = match truncated {
                Ok((kept, token)) => json!({
                    "kept": kept.iter().map(|(_, id)| number(*id)).collect::<Vec<_>>(),
                    "token": token.map_or_else(ppo_ipc::js::undefined, Value::String),
                }),
                Err(message) => json!({ "error": message }),
            };
            diffs.check(&format!("truncate {n} to {limit}"), &ours, &case["result"]);
        } else {
            let (value, id) = (case["value"].as_str().unwrap().to_string(), case["id"].as_f64().unwrap());
            let (_, token) =
                Continuation::truncate(vec![(value.clone(), id)], 0.0, |item| Ok::<_, ()>(item.cloned().unwrap())).unwrap();
            diffs.check(&format!("token of {value:?}, {id}"), &json!(token), &case["token"]);
        }
    }
    diffs.finish("truncate");
}

#[test]
fn parse_int_is_javascripts() {
    let file = golden("list_units");
    let mut diffs = Diffs::default();
    for case in file["parseInt"].as_array().unwrap() {
        let text = case["text"].as_str().unwrap();
        diffs.check(&format!("parseInt({text:?}, 10)"), &number(js::parse_int_10(text)), &case["value"]);
    }
    diffs.finish("parseInt");
}

#[test]
fn a_games_start_time_is_inferred_as_the_typescript_infers_it() {
    let file = golden("list_units");
    let mut diffs = Diffs::default();
    let now = ppo_common::js::date_now();
    for case in file["startTime"].as_array().unwrap() {
        let zone: chrono_tz::Tz = case["zone"].as_str().unwrap().parse().unwrap();
        let (start, name, birth) = (case["start"].as_str(), case["name"].as_str().unwrap(), case["birth"].as_str());
        let ours = match infer_start_time_in(start, name, birth, &zone, now) {
            Ok(Some(time)) => json!(time),
            Ok(None) => Value::Null,
            Err(err) => {
                assert_eq!(err.to_string(), "RangeError: Invalid time value");
                json!({ "error": "Invalid time value" })
            }
        };
        diffs.check(&format!("{zone}: start {start:?}, name {name:?}, birth {birth:?}"), &ours, &case["result"]);
    }
    diffs.finish("startTime");
}

/// (The golden file's paths are Windows': the page's `fullPath` is `path.resolve` of the row's folder and name.)
#[cfg(windows)]
#[test]
fn a_row_is_the_pages_file_result_as_the_typescript_maps_it() {
    let file = golden("list_units");
    ppo_common::assert_json_eq!(file["mapper"]["sep"], json!("\\"));
    let cwd = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    let mut diffs = Diffs::default();
    for (i, case) in file["mapper"]["cases"].as_array().unwrap().iter().enumerate() {
        let game: GameAndFileRecord = serde_json::from_value(case["game"].clone()).unwrap();
        let players: Vec<PlayerRecord> = serde_json::from_value(case["players"].clone()).unwrap();
        let mut ours = serde_json::to_value(map_game_record_to_file_result(&game, &players)).unwrap();
        let full_path = ours["fullPath"].as_str().unwrap().to_string();
        if let Some(rest) = full_path.strip_prefix(&cwd) {
            ours["fullPath"] = json!(format!("<cwd>{rest}"));
        }
        diffs.check(&format!("row {i}"), &ours, &case["result"]);
    }
    diffs.finish("mapper");
}

#[test]
fn a_games_ending_is_counted_as_the_typescript_counts_it() {
    let file = golden("list_units");
    let mut diffs = Diffs::default();
    for case in file["ending"].as_array().unwrap() {
        let end = case["end"].as_object().map(|end| ReplayEnd {
            end_method: end["endMethod"].as_str().unwrap().to_string(),
            first_frame: end["firstFrame"].as_i64().unwrap(),
            last_frame: end["lastFrame"].as_i64().unwrap(),
            final_frame: end["finalFrame"].as_i64().unwrap(),
            winner_port: end["winnerPort"].as_i64(),
            draw: end["draw"].as_bool().unwrap(),
            players: Vec::new(),
        });
        let ours = serde_json::to_value(game_ending_of(end.as_ref())).unwrap();
        diffs.check(&format!("ending of {}", case["end"]), &ours, &case["ending"]);
    }
    diffs.finish("ending");
}

#[test]
fn dirname_is_nodes() {
    let file = golden("list_units");
    let mut diffs = Diffs::default();
    for case in file["dirname"].as_array().unwrap() {
        let path = case["path"].as_str().unwrap();
        diffs.check(&format!("win32.dirname({path:?})"), &json!(Flavor::Win32.dirname(path)), &case["win32"]);
        diffs.check(&format!("posix.dirname({path:?})"), &json!(Flavor::Posix.dirname(path)), &case["posix"]);
    }
    diffs.finish("dirname");
}

#[test]
fn an_objects_keys_are_in_javascripts_order() {
    let file = golden("list_units");
    let mut diffs = Diffs::default();
    for case in file["keyOrder"].as_array().unwrap() {
        let keys = strings(&case["keys"]);
        diffs.check(&format!("keys {keys:?}"), &json!(js::own_keys_in_order(&keys)), &case["order"]);
    }
    diffs.finish("keyOrder");
}
