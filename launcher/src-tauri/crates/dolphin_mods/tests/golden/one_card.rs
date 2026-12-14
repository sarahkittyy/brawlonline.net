//! one_card.json: one_card (the original has no test file).

use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use ppo_common::js_value::JsValue;
use ppo_common::node_path::{dirname, join};
use ppo_dolphin_mods::one_card::*;
use serde_json::{json, Value};

use crate::common::{golden, TempDir};

fn number(n: f64) -> String {
    ppo_common::js::number_to_string(n)
}

fn list_tree(root: &str, rel: &str, out: &mut Vec<Value>, mask: &dyn Fn(&str) -> String) {
    let dir = if rel.is_empty() { root.to_owned() } else { join(&[root, rel]) };
    for e in std::fs::read_dir(&dir).unwrap() {
        let e = e.unwrap();
        let name = e.file_name().to_string_lossy().into_owned();
        let r = if rel.is_empty() { name } else { format!("{rel}\\{name}") };
        if e.file_type().unwrap().is_dir() {
            out.push(json!([format!("{r}\\"), ""]));
            list_tree(root, &r, out, mask);
        } else {
            let text: String = std::fs::read(join(&[root, &r])).unwrap().iter().map(|&b| b as char).collect();
            out.push(json!([r, mask(&text)]));
        }
    }
}

#[cfg(windows)]
#[test]
fn card_copies() {
    let g = golden("one_card.json");
    let base = TempDir::new("golden-one-card-");
    for (i, result) in g["results"].as_array().unwrap().iter().enumerate() {
        let s = &result["scenario"];
        let root = join(&[&base.str(), &format!("s{i}")]);
        let escaped = serde_json::to_string(&root).unwrap();
        let escaped = escaped[1..escaped.len() - 1].to_owned();
        let mask = |t: &str| t.replace(&escaped, "<root>").replace(&root, "<root>");
        let fill = |t: &str| {
            let mut t = t.replace("<root>", &escaped);
            while let Some(at) = t.find("<mtime:") {
                let end = at + t[at..].find('>').unwrap();
                let rel = &t[at + 7..end];
                let meta = std::fs::metadata(join(&[&root, rel])).unwrap();
                let ms = number(ppo_common::node_fs::mtime_ms(&meta));
                t = format!("{}{ms}{}", &t[..at], &t[end + 1..]);
            }
            t
        };
        let files: Vec<(&str, &str)> = s["files"].as_array().unwrap().iter().map(|f| (f[0].as_str().unwrap(), f[1].as_str().unwrap())).collect();
        let write = |rel: &str, text: &str| {
            let p = join(&[&root, rel]);
            std::fs::create_dir_all(dirname(&p)).unwrap();
            std::fs::write(&p, text).unwrap();
        };
        for (rel, text) in files.iter().filter(|(_, t)| !t.contains("<mtime:")) {
            write(rel, &text.replace("<root>", &escaped));
        }
        for m in s["mtimes"].as_array().unwrap() {
            let f = std::fs::File::options().write(true).open(join(&[&root, m[0].as_str().unwrap()])).unwrap();
            let t = UNIX_EPOCH + Duration::from_secs(m[1].as_u64().unwrap());
            f.set_times(std::fs::FileTimes::new().set_modified(t).set_accessed(t)).unwrap();
        }
        for (rel, text) in files.iter().filter(|(_, t)| t.contains("<mtime:")) {
            write(rel, &fill(text));
        }
        let mut owns: Vec<OwnGame> = Vec::new();
        let plan = match plan_card_copies_sync(&join(&[&root, "netplay"]), &join(&[&root, "games"])) {
            Ok(copies) => {
                owns = copies.iter().filter_map(|c| c.takes.as_ref().and_then(|t| t.own.clone())).collect();
                let text = serde_json::to_string(&Value::Array(copies.iter().map(CardCopy::to_json).collect())).unwrap();
                serde_json::from_str::<Value>(&mask(&text)).unwrap()
            }
            Err(e) => json!({ "error": mask(&e.message), "code": if e.code.is_empty() { Value::Null } else { json!(e.code) } }),
        };
        assert_eq!(serde_json::to_string(&plan).unwrap(), serde_json::to_string(&result["plan"]).unwrap(), "scenario {i}");
        let logs = Arc::new(Mutex::new(Vec::<String>::new()));
        let l = logs.clone();
        let log = move |m: &str| l.lock().unwrap().push(m.to_owned());
        let mut steps = Vec::new();
        for a in s["adopt"].as_array().map(Vec::as_slice).unwrap_or_default() {
            let launcher_path = match &a["launcherPath"] {
                Value::String(p) => JsValue::String(fill(p)),
                other => JsValue::from_wire(other),
            };
            owns.push(OwnGame { game_dir: fill(a["gameDir"].as_str().unwrap()), launcher_path });
        }
        let adopted: Vec<Value> = owns
            .iter()
            .map(|o| {
                let lp = match &o.launcher_path {
                    JsValue::String(p) => json!(mask(p)),
                    other => other.to_wire(),
                };
                json!({ "gameDir": mask(&o.game_dir), "launcherPath": lp })
            })
            .collect();
        ppo_common::assert_json_eq!(json!(adopted), result["adopted"], "scenario {i}");
        for own in &owns {
            match adopt_own_game_sync(own, &log) {
                Ok(()) => steps.push(json!({ "adopt": mask(&own.game_dir), "ok": true })),
                Err(e) => steps.push(json!({ "adopt": mask(&own.game_dir), "error": mask(&e.message), "code": if e.code.is_empty() { Value::Null } else { json!(e.code) } })),
            }
        }
        match release_own_games_sync(&join(&[&root, "games"]), &log) {
            Ok(()) => steps.push(json!({ "release": true })),
            Err(e) => steps.push(json!({ "release": mask(&e.message) })),
        }
        ppo_common::assert_json_eq!(json!(steps), result["steps"], "scenario {i}");
        let logs: Vec<String> = logs.lock().unwrap().iter().map(|m| mask(m)).collect();
        ppo_common::assert_json_eq!(json!(logs), result["logs"], "scenario {i}");
        let mut tree = Vec::new();
        list_tree(&root, "", &mut tree, &mask);
        ppo_common::assert_json_eq!(json!(tree), result["tree"], "scenario {i}");
    }
    ppo_common::assert_json_eq!(json!(plan_card_copies_sync(&join(&[&base.str(), "none"]), &join(&[&base.str(), "none"])).unwrap().len()), json!(g["missing"].as_array().unwrap().len()));
}
