//! What the folder services write on the console (tests/golden/console.golden.ts): Node's text of
//! console.warn with a file system error, and generateSubFolderTree's console.log.
#![cfg(windows)]

mod common;

use common::{golden, Diffs, TempDir};
use ppo_replays::streaming_folder_service::{keep_console, list_sub_folders_async, stream_slp_files, stream_sub_folders_chunked};
use serde_json::{json, Value};

#[test]
#[allow(deprecated)]
fn the_console_has_what_nodes_console_wrote() {
    let golden = golden("console");
    let dir = TempDir::new("replays-console");
    std::fs::write(dir.path("a file.brep"), "x").unwrap();
    std::fs::create_dir(dir.path("ok")).unwrap();
    let root = dir.root();
    let doubled = root.replace('\\', "\\\\");
    let mut diffs = Diffs::default();
    keep_console(true);
    for case in golden["cases"].as_array().unwrap() {
        let folder = dir.path(case["folder"].as_str().unwrap());
        match case["op"].as_str().unwrap() {
            "list" => drop(list_sub_folders_async(&folder, "en-US")),
            "folders" => stream_sub_folders_chunked(&folder, 5, "en-US").for_each(drop),
            "files" => stream_slp_files(&folder, 5).for_each(drop),
            "tree" => drop(ppo_replays::folder_tree_service::generate_sub_folder_tree(&folder, "en-US")),
            other => panic!("{other}"),
        }
        let written: Vec<Value> = keep_console(true)
            .into_iter()
            .map(|(stream, text)| json!({ "stream": stream, "text": text.replace(&doubled, "<dir2>").replace(&root, "<dir>") }))
            .collect();
        diffs.check(&format!("{} {}", case["folder"], case["op"]), &Value::Array(written), &case["written"]);
    }
    keep_console(false);
    diffs.finish("console.json");
}
