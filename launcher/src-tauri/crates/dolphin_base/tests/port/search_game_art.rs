//! tests/golden/art.json (launcher/src/dolphin/search_game_art.ts has no tests of its own).

use crate::support::{assert_json, golden, TempDir};
use futures::future::BoxFuture;
use ppo_dolphin_base::node_path;
use ppo_dolphin_base::search_game_art::{file_url_to_path, keep_search_game_art, ArtImage, ArtResponse, SearchGameArtHost, SEARCH_GAME_ART_FOLDER};
use ppo_dolphin_base::{DolphinError, DolphinResult};
use serde_json::{json, Value};

/// The golden script's stand-in for a picture: the text of its size; its "PNG" says what was asked of it.
struct Fake {
    size: Option<(f64, f64)>,
    tag: String,
    how: String,
}

impl ArtImage for Fake {
    fn is_empty(&self) -> bool {
        self.size.is_none()
    }
    fn size(&self) -> (f64, f64) {
        self.size.unwrap()
    }
    fn resize_best(&self, width: f64, height: f64) -> Box<dyn ArtImage> {
        Box::new(Fake { size: Some((width, height)), tag: self.tag.clone(), how: "best".into() })
    }
    fn to_png(&self) -> Vec<u8> {
        let (w, h) = self.size.unwrap();
        format!("PNG {w}x{h} {} {}", self.how, self.tag).into_bytes()
    }
}

/// The download: the call's recorded response.
struct Host(Value);

impl SearchGameArtHost for Host {
    fn fetch(&self, _url: &str, timeout_ms: u64) -> BoxFuture<'_, DolphinResult<ArtResponse>> {
        assert_eq!(timeout_ms, 8000);
        Box::pin(async move {
            if let Some(throws) = self.0["throws"].as_str() {
                return Err(DolphinError::new(throws));
            }
            Ok(ArtResponse {
                ok: self.0["ok"].as_bool().unwrap(),
                status: self.0["status"].as_u64().unwrap() as u16,
                body: self.0["body"].as_str().unwrap().as_bytes().to_vec(),
            })
        })
    }

    fn create_image(&self, bytes: &[u8]) -> Box<dyn ArtImage> {
        match serde_json::from_slice::<Value>(bytes) {
            Ok(p) if p.is_object() => {
                Box::new(Fake { size: Some((p["w"].as_f64().unwrap(), p["h"].as_f64().unwrap())), tag: p["tag"].as_str().unwrap().into(), how: "as it is".into() })
            }
            _ => Box::new(Fake { size: None, tag: String::new(), how: String::new() }),
        }
    }
}

#[test]
fn the_folders_name() {
    assert_eq!(SEARCH_GAME_ART_FOLDER, "search-games-art");
}

#[tokio::test]
async fn golden_kept_pictures() {
    let g = golden("art");
    let cases = g["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 90);
    let mut kept = 0;
    for (i, case) in cases.iter().enumerate() {
        let root = TempDir::new("art-golden-");
        let dir = root.join(&["art"]);
        let id = case["id"].as_str().unwrap();
        if case["made"].as_bool().unwrap() {
            std::fs::create_dir(&dir).unwrap();
            for name in case["before"].as_array().unwrap() {
                let name = name.as_str().unwrap();
                match name.strip_suffix('/') {
                    Some(folder) => std::fs::create_dir(node_path::join(&[&dir, folder])).unwrap(),
                    None => std::fs::write(node_path::join(&[&dir, name]), "old").unwrap(),
                }
            }
        }
        for (k, call) in case["calls"].as_array().unwrap().iter().enumerate() {
            let from = call["from"].as_str().unwrap();
            let url = match call["fileName"].as_str() {
                Some(name) => {
                    let file = root.path().join(if from == "file" { name.to_string() } else { format!("no {name}") });
                    if from == "file" {
                        std::fs::write(&file, call["body"].as_str().unwrap()).unwrap();
                    }
                    url::Url::from_file_path(&file).unwrap().to_string()
                }
                None => format!("https://art.example/{i}/{k}.jpg"),
            };
            let result = match keep_search_game_art(&Host(call["response"].clone()), &url, &dir, id).await {
                Ok(file) => {
                    kept += usize::from(file.is_some());
                    json!({ "file": file.as_deref().map(node_path::basename), "inDir": file.as_deref().is_some_and(|f| node_path::dirname(f) == dir) })
                }
                Err(err) => json!({ "error": if err.code.is_some() { "io".to_string() } else { err.message } }),
            };
            assert_json(&result, &call["result"], format!("case {i}, call {k}: {call}"));
            let files: Option<Vec<String>> = std::fs::read_dir(&dir).ok().map(|entries| {
                let mut files: Vec<String> = entries
                    .map(|e| {
                        let e = e.unwrap();
                        let name = e.file_name().to_string_lossy().into_owned();
                        if e.path().is_dir() {
                            format!("{name}/")
                        } else {
                            format!("{name}: {}", std::fs::read_to_string(e.path()).unwrap())
                        }
                    })
                    .collect();
                // (As JavaScript sorts: by UTF-16 units.)
                files.sort_by(|a, b| ppo_dolphin_base::js::cmp_utf16(a, b));
                files
            });
            assert_json(&json!(files), &call["files"], format!("case {i}, call {k}: {call}"));
        }
    }
    assert!(kept > 60, "{kept}");
}

/// tests/golden/file_url.json: Node's fileURLToPath (the launcher's Electron, Windows' rules) of the file URLs a
/// search game's picture can have, the path or the error as `${err}` prints it.
#[cfg(windows)]
#[test]
fn golden_file_urls() {
    let g = golden("file_url");
    let cases = g["cases"].as_array().unwrap();
    assert!(cases.len() > 80);
    let mut wrong = Vec::new();
    for case in cases {
        let url = case["url"].as_str().unwrap();
        let got = match file_url_to_path(url) {
            Ok(path) => json!({ "url": url, "path": path }),
            Err(err) => json!({ "url": url, "error": err.js_string() }),
        };
        if got != *case {
            wrong.push(format!("{url:?}: got {got}, want {case}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}