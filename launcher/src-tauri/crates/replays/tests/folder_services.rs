//! The folder scans and the Replays page's folder tree against what the TypeScript gave on the same
//! tree of folders (tests/golden/folder_services.golden.ts), and the order of names in 30 of the
//! launcher's languages.

mod common;

use common::{golden, Diffs, TempDir};
use ppo_replays::folder_tree_service::FolderTreeService;
use ppo_common::node_path;
use ppo_replays::streaming_folder_service::{
    compare_names, list_sub_folders_async, sort_folders, stream_slp_files, stream_sub_folders_chunked,
};
use ppo_replays::types::FolderResult;
use serde_json::{json, Value};
use std::cmp::Ordering;

fn folder(name: &str) -> FolderResult {
    FolderResult { name: name.to_string(), full_path: name.to_string(), subdirectories: Vec::new(), collapsed: None }
}

#[test]
fn names_are_in_the_order_of_locale_compare_in_the_launchers_languages() {
    let file = golden("folder_services");
    let names: Vec<FolderResult> = file["compare"]["names"].as_array().unwrap().iter().map(|n| folder(n.as_str().unwrap())).collect();
    let mut diffs = Diffs::default();
    for case in file["compare"]["cases"].as_array().unwrap() {
        let locale = case["locale"].as_str().unwrap();
        let sorted: Vec<String> = sort_folders(names.clone(), locale).into_iter().map(|f| f.name).collect();
        diffs.check(&format!("{locale}: the names sorted"), &json!(sorted), &case["sorted"]);
        for pair in case["pairs"].as_array().unwrap() {
            let (a, b) = (pair[0].as_str().unwrap(), pair[1].as_str().unwrap());
            let sign = match compare_names(a, b, locale) {
                Ordering::Less => -1,
                Ordering::Equal => 0,
                Ordering::Greater => 1,
            };
            diffs.check(&format!("{locale}: {a:?} and {b:?}"), &json!(sign), &pair[2]);
        }
    }
    diffs.finish("compare");
}

/// (The golden file's paths are Windows'.)
#[cfg(windows)]
#[test]
fn the_scans_and_the_tree_are_the_typescripts_on_the_same_folders() {
    let file = golden("folder_services");
    ppo_common::assert_json_eq!(file["sep"], json!("\\"));
    let default_locale = file["defaultLocale"].as_str().unwrap().to_string();
    let dir = TempDir::new("replays-folders-");
    let real = |rel: &str| -> String {
        if rel.is_empty() {
            return dir.root();
        }
        let mut parts = vec![dir.root()];
        parts.extend(rel.split('/').map(str::to_string));
        node_path::join(&parts.iter().map(String::as_str).collect::<Vec<_>>())
    };
    for entry in file["tree"].as_array().unwrap() {
        let entry = entry.as_str().unwrap();
        match entry.strip_suffix('/') {
            Some(folder) => std::fs::create_dir_all(real(folder)).unwrap(),
            None => {
                std::fs::create_dir_all(node_path::dirname(&real(entry))).unwrap();
                std::fs::write(real(entry), "x").unwrap();
            }
        }
    }
    // The folder, which is another at each run, is written <dir>.
    let told = |value: &Value| -> Value {
        let root = serde_json::to_string(&dir.root()).unwrap();
        serde_json::from_str(&serde_json::to_string(value).unwrap().replace(&root[1..root.len() - 1], "<dir>")).unwrap()
    };

    let mut service = FolderTreeService::new(&default_locale);
    let mut diffs = Diffs::default();
    for (i, step) in file["steps"].as_array().unwrap().iter().enumerate() {
        let op = step["op"].as_str().unwrap();
        let locale = step.get("locale").and_then(Value::as_str).unwrap_or(&default_locale);
        let path = step.get("folder").and_then(Value::as_str).map(|folder| {
            if step.get("raw").is_some() {
                folder.replace("<dir>", &dir.root())
            } else {
                real(folder)
            }
        });
        let path = path.as_deref().unwrap_or("");
        let chunk = step.get("chunk").and_then(Value::as_u64).map(|chunk| chunk as usize);
        let output = match op {
            "list" => json!(list_sub_folders_async(path, locale)),
            #[allow(deprecated)]
            "generate" => json!(ppo_replays::folder_tree_service::generate_sub_folder_tree(path, locale)),
            // (The original's default chunks: 50 folders, 200 entries.)
            "folders" => json!(stream_sub_folders_chunked(path, chunk.unwrap_or(50), locale).collect::<Vec<_>>()),
            "files" => json!(stream_slp_files(path, chunk.unwrap_or(200)).collect::<Vec<_>>()),
            "newService" => {
                service = FolderTreeService::new(locale);
                Value::Null
            }
            "init" => {
                let roots: Vec<String> = step["roots"].as_array().unwrap().iter().map(|root| real(root.as_str().unwrap())).collect();
                json!(service.init(&roots))
            }
            "select" => match service.select_blocking(path) {
                Ok(tree) => json!(tree),
                Err(err) => json!({ "error": err.to_string() }),
            },
            other => panic!("a step of the golden file this test does not know: {other}"),
        };
        let mut case = step.as_object().unwrap().clone();
        case.remove("output");
        diffs.check(&format!("step {i} {}", Value::Object(case)), &told(&output), &step["output"]);
    }
    diffs.finish("folder services");
}

#[tokio::test]
async fn select_is_the_same_from_a_task() {
    let dir = TempDir::new("replays-folders-task-");
    std::fs::create_dir_all(dir.path("b")).unwrap();
    std::fs::create_dir_all(dir.path("a")).unwrap();
    let service = FolderTreeService::new("en-US");
    service.init(&[dir.root()]);
    let tree = service.select(&dir.root()).await.unwrap();
    let names: Vec<&str> = tree[0].subdirectories.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["a", "b"]);
    assert_eq!(service.select("nowhere").await.unwrap_err().to_string(), "Error: Could not find folder nowhere");
}
