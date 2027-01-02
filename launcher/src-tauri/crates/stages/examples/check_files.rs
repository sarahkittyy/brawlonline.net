//! The launcher's checks of stage files, and what it would put on the card for them:
//!
//!     cargo run --release -p ppo-stages --example check_files -- <Project+ card> <list of stage files> [<folder for the files made>]
//!
//! One JSON object a line: the file, its checks, and for the first stage it fits the card's files with what was made
//! for them. (harness/tests/test_stages.py plays them.)

use ppo_stages::check::{card_path, check, instead};
use ppo_stages::layouts::{open, Stock};
use ppo_stages::platforms::dressed;
use serde_json::json;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (card, list) = (Path::new(args.first().ok_or("no card")?), args.get(1).ok_or("no list")?);
    let at = std::time::Instant::now();
    let stock = Stock::read(card, "/Project+/pf")?;
    eprintln!("{} layouts read in {:?}", stock.layouts.len(), at.elapsed());
    let text = std::fs::read_to_string(list).map_err(|e| e.to_string())?;
    let files: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
    let next = AtomicUsize::new(0);
    let one = |n: usize, file: &str| -> Result<serde_json::Value, String> {
        let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
        let at = std::time::Instant::now();
        let checks = check(&stock, &file.replace('\\', "/"), &bytes);
        let took = at.elapsed().as_millis() as u64;
        let mut made = Vec::new();
        let layout = checks.as_ref().and_then(|c| stock.layout(c.fits.first().or(c.offline.as_ref())?));
        if let (Some(out), Some(l), Some(c)) = (args.get(2), layout, &checks) {
            let files = if c.online() { dressed(&stock.root, &open(card)?, l, &bytes)? } else { instead(l, &bytes) };
            for (file, data) in files {
                let host = Path::new(out).join(format!("{n}-{file}"));
                std::fs::write(&host, ppo_stages::scenery::marked(data)).map_err(|e| e.to_string())?;
                made.push(json!([card_path(&stock.root, &file), host]));
            }
        }
        let on = layout.map(|l| json!({ "id": l.id, "stage": l.stage, "keys": l.keys, "module": l.module, "param": l.base_param }));
        Ok(json!({ "n": n, "file": file, "checks": checks, "layout": on, "made": made, "ms": took }))
    };
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                while let Some((n, file)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|n| Some((n, *files.get(n)?))) {
                    println!("{}", one(n, file).unwrap_or_else(|e| json!({ "n": n, "file": file, "error": e })));
                }
            });
        }
    });
    Ok(())
}
