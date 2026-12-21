//! `brawl-pack`: the packaging tool on the command line (docs/design/skins-library.md §10), for
//! scripts and for seeding a catalog. It fetches a mod, reads its archive, checks every costume in it
//! against a Project+ card and writes a bundle for each safe one.
//!
//! ```text
//! brawl-pack <source>... --card <sd.raw> [--disc <image or folder> [--dolphin-tool <exe>]]
//!            [--out <dir>] [--name <name>] [--author <name>] [--json]
//!   <source>: https://gamebanana.com/mods/<id> | gb:<id> | https://gamebanana.com/dl/<file id>
//!           | https://brawlm.art/mod/<id>/<key> | a MediaFire / Dropbox / Drive / direct link
//!           | a file (.zip, .rar, .7z, .pac, .pcs)
//! ```
//!
//! Without `--card` nothing can be proven safe (the skeleton is checked against the card's own
//! costumes): the report says so and no bundle is written. `--disc` is the Brawl disc, for the stock
//! costumes Project+'s card leaves to it (an image needs `--dolphin-tool` to be read). Bundles go to `--out` (default
//! `bundles`) as `<fighter>-<name>-<sha8>.bundle`, with `report.json` beside them.

use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_mod_pack::sources::{fetch_link, get, parse_mart_mod, parse_source, SourceRef};
use ppo_skins::listing::{gamebanana_mod, readable_name};
use ppo_skins::pack::{disc_reader, pack, CardAndDisc, PackInfo};
use ppo_skins::sync::check::Stock;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Instant;

struct Args {
    sources: Vec<String>,
    card: Option<PathBuf>,
    disc: Option<String>,
    dolphin_tool: Option<String>,
    out: PathBuf,
    name: Option<String>,
    author: Option<String>,
    json: bool,
}

fn args() -> Result<Args, String> {
    let mut a = Args { sources: Vec::new(), card: None, disc: None, dolphin_tool: None, out: PathBuf::from("bundles"), name: None, author: None, json: false };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--card" => a.card = Some(PathBuf::from(value()?)),
            "--disc" => a.disc = Some(value()?),
            "--dolphin-tool" => a.dolphin_tool = Some(value()?),
            "--out" => a.out = PathBuf::from(value()?),
            "--name" => a.name = Some(value()?),
            "--author" => a.author = Some(value()?),
            "--json" => a.json = true,
            "-h" | "--help" => return Err(String::new()),
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            s => a.sources.push(s.to_owned()),
        }
    }
    if a.sources.is_empty() {
        return Err(String::new());
    }
    Ok(a)
}

/// One fetched file of a source: its bytes, its name, the source reference and the mod's credits.
struct Got {
    bytes: Vec<u8>,
    name: String,
    source: SourceRef,
    mod_name: String,
    author: String,
}

async fn fetch(text: &str) -> Result<Vec<Got>, String> {
    if ppo_common::fs_stat::is_file(text) {
        let bytes = std::fs::read(text).map_err(|e| e.to_string())?;
        let name = Path::new(text).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let stem = Path::new(&name).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        return Ok(vec![Got { bytes, name: name.clone(), source: SourceRef::File { name }, mod_name: stem, author: String::new() }]);
    }
    let src = parse_source(text).ok_or("not a file, nor a link the tool knows")?;
    match &src {
        SourceRef::Gamebanana { mod_id, .. } if *mod_id > 0 => {
            let (name, author, files) = gamebanana_mod(*mod_id).await?;
            let mut out = Vec::new();
            // Every readable file of the mod (a P+ one and a vBrawl one, a pack per colour...).
            for f in files.iter().filter(|f| f.readable) {
                let got = get(&f.url, ppo_mod_pack::sources::MAX_DOWNLOAD).await?;
                let source = SourceRef::Gamebanana { mod_id: *mod_id, file_id: Some(f.id) };
                out.push(Got { bytes: got.bytes, name: f.name.clone(), source, mod_name: name.clone(), author: author.clone() });
            }
            if out.is_empty() {
                return Err(format!("none of its {} files is an archive the tool reads", files.len()));
            }
            Ok(out)
        }
        SourceRef::BrawlMart { id, share } => {
            let html = get(&format!("https://brawlm.art/mod/{id}/{share}"), 4 << 20).await?;
            let (link, title) = parse_mart_mod(&String::from_utf8_lossy(&html.bytes)).ok_or("no download on the page")?;
            let got = fetch_link(&link).await?;
            Ok(vec![Got { bytes: got.bytes, name: got.name, source: src.clone(), mod_name: title, author: String::new() }])
        }
        _ => {
            let url = match &src {
                SourceRef::Gamebanana { file_id: Some(f), .. } => format!("https://gamebanana.com/dl/{f}"),
                SourceRef::Url { url } => url.clone(),
                _ => return Err("nothing to fetch".into()),
            };
            let got = fetch_link(&url).await?;
            let stem = Path::new(&got.name).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            Ok(vec![Got { bytes: got.bytes, name: got.name, source: SourceRef::Url { url }, mod_name: stem, author: String::new() }])
        }
    }
}

/// Sources fetched at once.
const FETCHES: usize = 4;

fn kb(n: usize) -> String {
    format!("{:.1} KB", n as f64 / 1024.0)
}

#[tokio::main]
async fn main() {
    let a = match args() {
        Ok(a) => a,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("brawl-pack: {e}");
            }
            eprintln!("usage: brawl-pack <source>... --card <sd.raw> [--disc <image or folder> [--dolphin-tool <exe>]] [--out <dir>] [--name <name>] [--author <name>] [--json]");
            std::process::exit(2);
        }
    };
    let vol = a.card.as_ref().map(|c| Fat32Volume::open(c).unwrap_or_else(|e| panic!("can't read the card {}: {e}", c.display())));
    let disc = a.disc.as_deref().map(|d| disc_reader(d, a.dolphin_tool.as_deref()));
    let stock = a.card.as_ref().map(|c| CardAndDisc::new(c, disc.clone()));
    if a.card.is_none() {
        eprintln!("brawl-pack: no --card: skeletons can't be checked, nothing will be bundled");
    }
    let _ = ppo_common::fs_stat::create_dir_all(&a.out);
    let mut report = Vec::new();
    let mut failed = false;
    // Fetching takes most of the time (GameBanana's files come at a few hundred KB/s each), so
    // the next sources download while one is packed, FETCHES at a time, and are packed in order.
    let mut texts = a.sources.iter().cloned();
    let mut pending = std::collections::VecDeque::new();
    loop {
        while pending.len() < FETCHES {
            let Some(text) = texts.next() else { break };
            let job = tokio::spawn({
                let text = text.clone();
                async move {
                    let started = Instant::now();
                    let mut gots = fetch(&text).await;
                    // A large file now and then breaks off mid-way (the body shorter than its
                    // length): once more.
                    if gots.is_err() && !ppo_common::fs_stat::is_file(&text) {
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                        gots = fetch(&text).await;
                    }
                    (gots, started.elapsed().as_millis() as u64)
                }
            });
            pending.push_back((text, job));
        }
        let Some((text, job)) = pending.pop_front() else { break };
        let (gots, fetch_ms) = job.await.unwrap_or_else(|e| (Err(e.to_string()), 0));
        let gots = match gots {
            Ok(g) => g,
            Err(e) => {
                println!("{text}: {e}");
                report.push(json!({ "source": text, "error": e }));
                failed = true;
                continue;
            }
        };
        for got in gots {
            if !readable_name(&got.name) && ppo_mod_pack::archive::format_of(&got.bytes) == ppo_mod_pack::archive::Format::File {
                println!("{text}: {} is not an archive or a costume", got.name);
                continue;
            }
            let info = PackInfo {
                name: a.name.clone().or(Some(got.mod_name.clone())),
                author: a.author.clone().or_else(|| Some(got.author.clone()).filter(|s| !s.is_empty())),
                thumb: None,
            };
            let packed = match pack(&got.bytes, &got.name, &got.source, vol.as_ref(), stock.as_ref().map(|s| s as &dyn Stock), &info) {
                Ok(p) => p,
                Err(e) => {
                    println!("{text} {}: {e}", got.name);
                    report.push(json!({ "source": text, "file": got.name, "error": e }));
                    failed = true;
                    continue;
                }
            };
            println!(
                "{} ({}, {:?}): {} costumes; fetched in {fetch_ms} ms, read in {} ms, checked and packed in {} ms{}",
                got.name,
                kb(got.bytes.len()),
                packed.formats,
                packed.costumes.len(),
                packed.read_ms,
                packed.pack_ms,
                if packed.dolphin_textures > 0 { format!("; {} Dolphin texture replacements (not a costume)", packed.dolphin_textures) } else { String::new() }
            );
            for c in &packed.costumes {
                let findings: Vec<String> = c.report.findings.iter().map(|f| format!("{}: {}", f.code, f.detail)).collect();
                let mut entry = json!({
                    "source": got.source, "file": got.name, "path": c.found.path, "fighter": c.fighter.name, "name": c.name,
                    "baseSlot": c.base_slot, "verdict": c.report.verdict, "findings": c.report.findings,
                    "original": c.found.pac.len(), "costume": c.costume.len(),
                });
                let written = match &c.bundle {
                    Some(bytes) => {
                        let slug: String = c.name.chars().map(|ch| if ch.is_ascii_alphanumeric() { ch.to_ascii_lowercase() } else { '-' }).collect();
                        let sha = ppo_mod_pack::bundle::sha256_hex(&c.costume);
                        let file = a.out.join(format!("{}-{}-{}.bundle", c.fighter.folder, slug.trim_matches('-'), &sha[..8]));
                        std::fs::write(&file, bytes).unwrap_or_else(|e| panic!("can't write {}: {e}", file.display()));
                        entry["bundle"] = json!({ "path": file.to_string_lossy(), "size": bytes.len() });
                        format!(" -> {} ({})", file.display(), kb(bytes.len()))
                    }
                    None => String::new(),
                };
                println!(
                    "  {:?} {} {} [{}] costume {} -> {}{written}{}",
                    c.report.verdict,
                    c.fighter.name,
                    c.name,
                    c.found.path,
                    kb(c.found.pac.len()),
                    kb(c.costume.len()),
                    if findings.is_empty() { String::new() } else { format!("\n      {}", findings.join("\n      ")) }
                );
                report.push(entry);
            }
            for s in packed.skipped.iter().filter(|s| s.error.is_some()) {
                println!("  skipped {} ({} bytes): {}", s.path, s.size, s.error.as_deref().unwrap_or_default());
            }
        }
    }
    let out: Value = report.into();
    let _ = std::fs::write(a.out.join("report.json"), serde_json::to_vec_pretty(&out).unwrap_or_default());
    if a.json {
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    }
    std::process::exit(i32::from(failed));
}
