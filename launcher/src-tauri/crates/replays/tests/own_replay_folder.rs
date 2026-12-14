//! launcher/src/replays/own_replay_folder.test.ts, case by case.

mod common;

use common::TempDir;
use ppo_replays::node_path;
use ppo_replays::own_replay_folder::{own_replay_folder, with_own_replay_folder};

struct Folders {
    tmp: TempDir,
    user: String,
    root: String,
}

fn folders() -> Folders {
    let tmp = TempDir::new("own-replays-");
    let user = node_path::join(&[&tmp.root(), "User"]);
    let root = node_path::join(&["C:", "Users", "player", "Documents", "Brawl Online"]);
    Folders { tmp, user, root }
}

fn mkdir(path: &str) {
    std::fs::create_dir_all(path).unwrap();
}

fn write_file(path: &str) {
    std::fs::write(path, "").unwrap();
}

#[test]
fn lists_the_folder_once_dolphin_saved_a_replay_in_a_monthly_folder_there() {
    let f = folders();
    let month = node_path::join(&[&own_replay_folder(&f.user), "2026-10"]);
    mkdir(&month);
    write_file(&node_path::join(&[&month, "2026-10-21 2102 Ranked G1 - a (Mario) vs b (Marth).brep"]));
    assert_eq!(
        with_own_replay_folder(&f.user, &f.root, &["D:\\more".to_string()]),
        Some(vec!["D:\\more".to_string(), own_replay_folder(&f.user)])
    );
}

#[test]
fn lists_a_replay_saved_straight_in_the_folder() {
    let f = folders();
    mkdir(&own_replay_folder(&f.user));
    write_file(&node_path::join(&[&own_replay_folder(&f.user), "game.brep"]));
    assert_eq!(with_own_replay_folder(&f.user, &f.root, &[]), Some(vec![own_replay_folder(&f.user)]));
}

#[test]
fn changes_nothing_without_replays_there() {
    let f = folders();
    assert_eq!(with_own_replay_folder(&f.user, &f.root, &[]), None);
    mkdir(&node_path::join(&[&own_replay_folder(&f.user), "2026-10"]));
    write_file(&node_path::join(&[&own_replay_folder(&f.user), "2026-10", "notes.txt"]));
    assert_eq!(with_own_replay_folder(&f.user, &f.root, &[]), None);
}

#[test]
fn changes_nothing_when_the_folder_is_already_listed_or_is_the_replay_folder_or_inside_it() {
    let f = folders();
    mkdir(&own_replay_folder(&f.user));
    write_file(&node_path::join(&[&own_replay_folder(&f.user), "game.brep"]));
    assert_eq!(with_own_replay_folder(&f.user, &f.root, &[own_replay_folder(&f.user)]), None);
    assert_eq!(with_own_replay_folder(&f.user, &own_replay_folder(&f.user), &[]), None);
    assert_eq!(with_own_replay_folder(&f.user, &f.tmp.root(), &[]), None);
}

/// tests/golden/folders.golden.ts `folders`: 15 trees, each with the replay folders listed 21 ways.
/// The answers are Windows' (a path's case does not matter there), so this runs there only.
#[cfg(windows)]
#[test]
fn golden_folders() {
    use serde_json::{json, Value};

    let golden = common::golden("folders");
    let listed = golden["listed"].as_array().unwrap();
    let dir = TempDir::new("ppo-own-golden-");
    let mut diffs = common::Diffs::default();
    let sep = node_path::sep().to_string();
    for (n, case) in golden["folders"].as_array().unwrap().iter().enumerate() {
        let tree = case["tree"].as_str().unwrap();
        let tmp = node_path::join(&[&dir.root(), &format!("t{n}")]);
        let user = node_path::join(&[&tmp, "User"]);
        for file in case["files"].as_array().unwrap() {
            let file = file.as_str().unwrap();
            let mut parts: Vec<&str> = vec![&user];
            parts.extend(file.split('/'));
            let full = node_path::join(&parts);
            if file.ends_with('/') {
                mkdir(&full);
            } else {
                mkdir(std::path::Path::new(&full).parent().unwrap().to_str().unwrap());
                write_file(&full);
            }
        }
        let root_of = &tmp[..3]; // path.parse(tmp).root: "C:\"
        let real = |p: &str| {
            let text = p
                .replacen("<user>", &user, 1)
                .replacen("<USER>", &user.to_uppercase(), 1)
                .replacen("<tmp>", &tmp, 1)
                .replacen("<root>", root_of, 1);
            if p.starts_with('<') {
                text.split('/').collect::<Vec<_>>().join(&sep)
            } else {
                text
            }
        };
        let shown = |p: &str| match p.strip_prefix(tmp.as_str()) {
            Some(rest) => format!("<tmp>{rest}").split(sep.as_str()).collect::<Vec<_>>().join("/"),
            None => p.to_string(),
        };
        let answers: Vec<Value> = listed
            .iter()
            .map(|entry| {
                let root = real(entry[0].as_str().unwrap());
                let extra: Vec<String> = entry[1].as_array().unwrap().iter().map(|p| real(p.as_str().unwrap())).collect();
                match with_own_replay_folder(&user, &root, &extra) {
                    Some(folders) => json!(folders.iter().map(|p| shown(p)).collect::<Vec<_>>()),
                    None => Value::Null,
                }
            })
            .collect();
        diffs.check(tree, &json!({ "own": shown(&own_replay_folder(&user)), "answers": answers }), &json!({ "own": case["own"], "answers": case["answers"] }));
    }
    diffs.finish("folders.json folders");
}
