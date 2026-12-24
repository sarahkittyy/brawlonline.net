//! What a build's stage code is proven with (docs/design/stages.md §1.1): for each module that isn't in
//! `src/proven.txt`, some of its layouts' own files, and two made for each by the launcher's own steps from a skin that
//! is as unlike the stock stage as one can be: one with nothing to see, and one whose animations take half as long.
//! `harness/tools/stage_modules.py` plays them.
//!
//!     cargo run --release -p ppo-stages --example module_proofs -- <card> <the build's pf folder> <extracted disc> <out folder> [all]
//!
//! One JSON object a line for each layout. `all`: the proven ones too.

use ppo_stages::check::{card_path, dressed};
use ppo_stages::collision;
use ppo_stages::fit::{compare, Read};
use ppo_stages::model::Models;
use ppo_stages::layouts::{open, Stock};
use ppo_stages::pac::{Entry, StageFile, MODEL};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Layouts of one module that are played.
const EACH: usize = 3;

/// The animations' magics, whose frames are counted at 0x20 (at 0x1C before the user data came in).
const ANIMATIONS: [&[u8; 4]; 6] = [b"CHR0", b"PAT0", b"SRT0", b"CLR0", b"VIS0", b"SHP0"];

/// Every animation of a BRRES half as long.
fn hurried(file: &mut [u8]) {
    for at in (0..file.len().saturating_sub(0x28)).step_by(4) {
        if !ANIMATIONS.iter().any(|m| file[at..].starts_with(*m)) {
            continue;
        }
        let version = u32::from_be_bytes([file[at + 8], file[at + 9], file[at + 10], file[at + 11]]);
        let newest = match &file[at..at + 4] {
            b"CHR0" => version >= 5,
            b"SRT0" => version >= 5,
            b"PAT0" | b"CLR0" | b"VIS0" | b"SHP0" => version >= 4,
            _ => false,
        };
        let n = at + if newest { 0x20 } else { 0x1C };
        let frames = u16::from_be_bytes([file[n], file[n + 1]]);
        file[n..n + 2].copy_from_slice(&(frames / 2).max(1).to_be_bytes());
    }
}

/// The stage `bytes` with every model file that no ground hangs on changed; the first that is drawn is left as it is
/// when `leave_one`.
fn unlike(bytes: &[u8], leave_one: bool, change: impl Fn(&mut Vec<u8>)) -> Option<Vec<u8>> {
    let file = StageFile::read(bytes)?;
    let ground = collision::read(&file.stage);
    let mut left = !leave_one;
    let mut stage = file.stage.clone();
    let entries: Vec<Entry> = file.stage.entries.iter().map(|e| {
        if e.kind != MODEL || (e.index >= 100 && e.index != 101) {
            return e.clone();
        }
        let Some(real) = file.stage.resolve(e).and_then(Entry::unpacked) else { return e.clone() };
        let Some(models) = Models::read(&real) else { return e.clone() };
        if models.are_positions() || ground.bound.iter().chain(&ground.loose).any(|b| models.has_bone(&b.model, &b.bone)) {
            return e.clone();
        }
        if !left && models.draws {
            left = true;
            return e.clone();
        }
        let mut data = real.to_vec();
        change(&mut data);
        Entry { data: data.into(), redirect: -1, ..e.clone() }
    }).collect();
    stage.entries = entries;
    Some(file.with(&stage, file.effects()))
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [card, root, disc, out, ..] = &args[..] else { return Err("module_proofs <card> <pf folder> <extracted disc> <out> [all]".into()) };
    let (card, disc, out) = (Path::new(card), Path::new(disc), Path::new(out));
    let all = args.get(4).is_some();
    let stock = Stock::read(card, root)?;
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut by: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, l) in stock.layouts.iter().enumerate().filter(|(_, l)| all || !l.proven) {
        by.entry(l.module.to_lowercase()).or_default().push(i);
    }
    let mut todo: Vec<(String, usize)> = Vec::new();
    for (module, of) in by {
        // (Spread over them: the first, the middle and the last.)
        let picked: BTreeSet<usize> = (0..EACH).map(|k| of[k * (of.len() - 1) / (EACH - 1)]).collect();
        todo.extend(picked.into_iter().map(|i| (module.clone(), i)));
    }
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                while let Some((module, i)) = todo.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let one = proof(card, &stock, disc, out, module, *i);
                    println!("{}", one.unwrap_or_else(|e| json!({ "module": module, "layout": stock.layouts[*i].id, "error": e })));
                }
            });
        }
    });
    Ok(())
}

/// The files of the `i`th layout, which runs `module`.
fn proof(card: &Path, stock: &Stock, disc: &Path, out: &Path, module: &str, i: usize) -> Result<serde_json::Value, String> {
    let (vol, root, l) = (open(card)?, &stock.root, &stock.layouts[i]);
    let on_card = vol.read_file(&format!("{root}/module/{module}")).ok();
    let from_disc = on_card.is_none();
    let code = on_card.or_else(|| std::fs::read(disc.join("module").join(module)).ok()).ok_or("no such module")?;
    let code_file = out.join(format!("{i}-{module}"));
    std::fs::write(&code_file, &code).map_err(|e| e.to_string())?;
    let mut sets = serde_json::Map::new();
    let mut save = |set: &str, files: Vec<(String, Vec<u8>)>| -> Result<(), String> {
        let mut paths = Vec::new();
        for (name, data) in files {
            let host = out.join(format!("{i}-{set}-{name}"));
            std::fs::write(&host, &data).map_err(|e| e.to_string())?;
            paths.push(json!([name, host, Read::new(&data).map(|r| r.outline.built())]));
        }
        sets.insert(set.into(), paths.into());
        Ok(())
    };
    let mut stocks = Vec::new();
    for f in &l.files {
        stocks.push((f.clone(), vol.read_file(&card_path(root, f)).map_err(|e| e.to_string())?));
    }
    let own = stocks[0].1.clone();
    save("stock", stocks)?;
    let mut why = Vec::new();
    let bare = |b: &mut Vec<u8>| {
        ppo_skins::thumbnails::blank_models(b);
    };
    for (set, made) in [("bare", unlike(&own, true, bare)), ("hurried", unlike(&own, false, |b| hurried(b)))] {
        let made = made.ok_or("unreadable")?;
        match dressed(root, &vol, l, &made) {
            Ok(files) => save(set, files)?,
            Err(e) => {
                let found: Vec<_> = l.files.iter().filter_map(|f| Some(compare(&Read::new(&made)?.outline, stock.outline(f)?, l.place).findings)).collect();
                why.push(format!("{set}: {e} {found:?}"));
            }
        }
    }
    Ok(json!({ "module": module, "disc": from_disc, "code": code_file, "key": l.code, "layout": l.id, "stage": l.stage, "param": l.param, "sets": sets, "why": why }))
}
