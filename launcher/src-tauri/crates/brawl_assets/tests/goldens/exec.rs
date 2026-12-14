//! `default_exec` through `DiscIsoSource::read` against tests/golden/exec.json: programs that do not start, fail,
//! succeed, or print more than 16 MiB, as the original's `execFile` ran them (Windows only, as the script).

use ppo_brawl_assets::sources::{DiscIsoOptions, DiscIsoSource, GameFileSource};
use serde_json::{json, Value};

use crate::common::{self, path_text, TempDir};

/// The script's `shown`: a text longer than 400 UTF-16 units as its length, SHA-256, start and end.
fn shown(text: &str) -> Value {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() <= 400 {
        return json!(text);
    }
    json!({
        "length": units.len(),
        "sha256": common::sha256(text.as_bytes()),
        "start": String::from_utf16_lossy(&units[..200]),
        "end": String::from_utf16_lossy(&units[units.len() - 200..]),
    })
}

/// The script's `repeated`: `start`, then `line` over and over, cut anywhere.
fn repeated(text: &str, start: &str, line: &str, mask: &dyn Fn(&str) -> String) -> Option<Value> {
    let body = text.strip_prefix(start)?;
    let whole = body.len() / line.len();
    let cut = body.len() - whole * line.len();
    (body == format!("{}{}", line.repeat(whole), &line[..cut]))
        .then(|| json!({ "start": start, "line": mask(line), "length": body.encode_utf16().count() }))
}

#[test]
fn programs_that_do_not_start_fail_or_print_too_much_say_what_the_original_says() {
    let tmp = TempDir::new("exec-golden-");
    let dir = path_text(tmp.path());
    let mask = |s: &str| s.replace(&dir, "<dir>");
    std::fs::write(tmp.join("disc.iso"), "a disc\r\n").unwrap();
    let line = "extract this line of the disc\r\n";
    std::fs::write(tmp.join("big.iso"), line.repeat((20 * 1024 * 1024usize).div_ceil(line.len()))).unwrap();
    std::fs::write(tmp.join("tool.txt"), "not a program\r\n").unwrap();
    std::fs::write(tmp.join("tool"), "not a program either\r\n").unwrap();
    std::fs::write(tmp.join("tool.bat"), "@echo off\r\necho from a batch file\r\nexit /b 3\r\n").unwrap();
    std::fs::create_dir(tmp.join("a folder")).unwrap();
    std::fs::write(tmp.join("pair"), "not a program\r\n").unwrap();
    std::fs::write(tmp.join("pair.exe"), "not a program\r\n").unwrap();

    common::run_cases("exec.json", |_, case| {
        let tool = case["tool"].as_str().unwrap().replace("<dir>", &dir);
        let iso = case["iso"].as_str().unwrap();
        let iso_path = path_text(&tmp.join(iso));
        let got = match DiscIsoSource::open(DiscIsoOptions {
            iso_path: iso_path.clone(),
            dolphin_tool_path: tool,
            tmp_dir: Some(path_text(&tmp.join("tmp"))),
            exec: None,
        }) {
            Ok(mut src) => {
                let result = match src.read("a.pac") {
                    Ok(data) => json!({ "ok": data.map(|d| d.len()) }),
                    Err(e) => {
                        let start = "DolphinTool failed to extract /a.pac: ";
                        let error = repeated(&e.message, start, &format!("{iso_path}:{line}"), &mask)
                            .unwrap_or_else(|| shown(&mask(&e.message)));
                        json!({ "error": error })
                    }
                };
                src.close().unwrap();
                result
            }
            Err(e) => json!({ "openError": shown(&mask(&e.message)) }),
        };
        let want = &case["out"];
        (common::canon(&got) != common::canon(want)).then(|| {
            let mut text = common::canon(&got);
            text.truncate(600);
            format!("gave {text}, the original gave {}", common::canon(want))
        })
    });
}
