//! Recorded answers (tests/golden/*.json) against this crate's: files.json (24 runs of 191 steps of
//! a live game's file, and 512 chunks read by `frmsLastFrame`), pick.json (318 lists, 41 entries for
//! `startPlace`, 4 of `liveGameOf`) and js.json.

mod common;

use common::*;
use ppo_spectate::js::path_join;
use ppo_spectate::live_game_file::{frms_last_frame, LiveGameFile};


/// files.json: what frmsLastFrame reads from each chunk.
#[test]
fn an_frms_chunks_last_frame_is_read_as_the_typescript_reads_it() {
    let golden = golden("files.json");
    let frames = golden["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 512);
    let mut read = 0;
    for frame in frames {
        let name = frame["name"].as_str().unwrap();
        let last = frms_last_frame(&unhex(frame["hex"].as_str().unwrap()));
        assert_eq!(last, frame["last"].as_f64(), "{name}");
        read += usize::from(last.is_some());
    }
    assert_eq!(read, 49);
}

/// files.json: the file after every step of each run, byte for byte, and the errors.
#[tokio::test]
async fn a_live_game_file_is_written_as_the_typescript_writes_it() {
    let golden = golden("files.json");
    if golden["sep"].as_str() != Some(std::path::MAIN_SEPARATOR_STR) {
        // The file was made on a system with other paths (an error's text has one).
        return;
    }
    let dir = temp_dir("golden-spectate-files-");
    let dir_text = dir.to_str().unwrap().to_owned();
    let runs = golden["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 24);
    let mut steps_seen = 0;
    for run in runs {
        let run_name = run["name"].as_str().unwrap();
        let mut f: Option<LiveGameFile> = None;
        // A file made again: the recording's first handle stayed open (nothing closed it).
        let mut replaced: Vec<LiveGameFile> = Vec::new();
        let mut file = String::new();
        for (i, step) in run["steps"].as_array().unwrap().iter().enumerate() {
            let at = format!("{run_name}, step {i} ({})", step["op"].as_str().unwrap());
            let result = match step["op"].as_str().unwrap() {
                "create" => {
                    file = path_join(&[&dir_text, step["file"].as_str().unwrap()]);
                    match LiveGameFile::create(&file, step["uid"].as_str().unwrap()).await {
                        Ok(made) => {
                            replaced.extend(f.replace(made));
                            Ok(())
                        }
                        Err(err) => Err(err),
                    }
                }
                "append" => f.as_mut().unwrap().append(&unhex(step["hex"].as_str().unwrap())).await,
                "end" => f.as_mut().unwrap().end().await,
                "close" => f.as_mut().unwrap().close().await,
                other => panic!("{other}"),
            };
            let error = result.err().map(|err| format!("{}: {}", err.name, err.message.replace(&dir_text, "<dir>")));
            assert_eq!(error.as_deref(), step["error"].as_str(), "the error: {at}");
            assert_eq!(f.as_ref().map(|f| f.size()), step["size"].as_f64(), "the size: {at}");
            assert_eq!(f.as_ref().map(|f| f.ended()), step["ended"].as_bool(), "ended: {at}");
            let bytes = if file.is_empty() { None } else { std::fs::read(&file).ok().map(|b| hex(&b)) };
            assert_eq!(bytes.as_deref(), step["bytes"].as_str(), "the file: {at}");
            steps_seen += 1;
        }
    }
    assert_eq!(steps_seen, 191);
    let _ = std::fs::remove_dir_all(&dir);
}


/// js.json: Node's own answers.
#[test]
fn nodes_own_answers_are_given() {
    use ppo_spectate::js::*;
    let golden = golden("js.json");
    let joins = golden["joins"].as_array().unwrap();
    assert_eq!(joins.len(), 45);
    for join in joins {
        let parts: Vec<&str> = join["parts"].as_array().unwrap().iter().map(|p| p.as_str().unwrap()).collect();
        assert_eq!(join_win32(&parts), join["win32"].as_str().unwrap(), "win32 {parts:?}");
        assert_eq!(join_posix(&parts), join["posix"].as_str().unwrap(), "posix {parts:?}");
    }
    let base64 = golden["base64"].as_array().unwrap();
    assert_eq!(base64.len(), 326);
    for case in base64 {
        let text = case["text"].as_str().unwrap();
        assert_eq!(hex(&buffer_from_base64(text)), case["hex"].as_str().unwrap(), "base64 {text:?}");
    }
    let uris = golden["uris"].as_array().unwrap();
    assert_eq!(uris.len(), 12);
    for case in uris {
        let text = case["text"].as_str().unwrap();
        assert_eq!(encode_uri_component(text), case["encoded"].as_str().unwrap(), "{text:?}");
    }
    let radix = golden["radix"].as_array().unwrap();
    assert_eq!(radix.len(), 9);
    for case in radix {
        assert_eq!(to_string_36(case["n"].as_f64().unwrap()), case["text"].as_str().unwrap());
    }
    let ranges = golden["ranges"].as_array().unwrap();
    assert_eq!(ranges.len(), 8);
    for case in ranges {
        let err = out_of_range_u32(case["n"].as_f64().unwrap());
        assert_eq!(format!("{}: {}", err.name, err.message), case["error"].as_str().unwrap());
    }
    let sorts = golden["sorts"].as_array().unwrap();
    assert_eq!(sorts.len(), 304);
    for (i, case) in sorts.iter().enumerate() {
        let table: Vec<Vec<f64>> = case["table"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                row.as_str()
                    .unwrap()
                    .chars()
                    .map(|c| match c {
                        '-' => -1.0,
                        '+' => 1.0,
                        '0' => 0.0,
                        _ => f64::NAN,
                    })
                    .collect()
            })
            .collect();
        let mut items: Vec<usize> = (0..case["n"].as_u64().unwrap() as usize).collect();
        sort_by(&mut items, |a, b| table[*a][*b]);
        let want: Vec<usize> = case["order"].as_array().unwrap().iter().map(|n| n.as_u64().unwrap() as usize).collect();
        assert_eq!(items, want, "sort {i}");
    }
}

/// pick.json: what Auto play picks and where a watch starts, also from damaged lists.
#[test]
fn picks_what_the_typescript_picks() {
    use ppo_social::js::json_stringify;
    use ppo_spectate::spectate_client::{pick_auto_play, start_place};
    use ppo_spectate::types::live_game_of;
    let golden = golden("pick.json");
    let said = |result: Result<Option<serde_json::Value>, ppo_ipc::IpcError>| match result {
        Ok(Some(value)) => (Some(json_stringify(&value)), None),
        Ok(None) => (Some("null".to_owned()), None),
        Err(err) => (None, Some(format!("{}: {}", err.name, err.message))),
    };
    let starts = golden["starts"].as_array().unwrap();
    assert_eq!(starts.len(), 41);
    for case in starts {
        let (result, error) = said(start_place(&case["entry"]));
        assert_eq!(result.as_deref(), case["result"].as_str(), "start of {}", case["entry"]);
        assert_eq!(error.as_deref(), case["error"].as_str(), "start of {}", case["entry"]);
    }
    let picks = golden["picks"].as_array().unwrap();
    assert_eq!(picks.len(), 318);
    let mut errors = 0;
    for case in picks {
        let name = case["name"].as_str().unwrap();
        let games: Vec<serde_json::Value> = case["games"].as_array().cloned().unwrap_or_default();
        let (result, error) = said(pick_auto_play(&case["list"], case["skip"].as_str(), case["uid"].as_str().unwrap(), &games, &[]));
        assert_eq!(result.as_deref(), case["result"].as_str(), "{name}");
        assert_eq!(error.as_deref(), case["error"].as_str(), "{name}");
        errors += usize::from(error.is_some());
    }
    assert!(errors > 50);
    for case in golden["liveGameOf"].as_array().unwrap() {
        ppo_common::assert_json_eq!(live_game_of(&case["entry"]), case["game"]);
    }
}
