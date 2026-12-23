//! Checks GameBanana's Brawl skins as the launcher would install them, and writes what it found of each
//! to the list the launcher's Install page reads (docs/design/skins-library.md §4.2):
//!
//!     cargo run --release -p ppo-skins --example check_mods -- <website/skins/checked.json> <Project+ card> <disc folder>
//!         [--fighters 0,7]   only these (Masquerade ids)
//!
//! Only mods that are new or changed since the list was written are downloaded, unless the checks' rules
//! are other ones. A download stays in memory, and what the check unpacks of it is deleted before the next.
//! The list is saved as it goes, so a stopped run goes on where it was.

use futures::StreamExt;
use ppo_skins::checked::{CheckedMod, CheckedMods, Standing, VERSION};
use ppo_skins::fighters::FIGHTERS;
use ppo_skins::library::{Library, SkinSource, CHECK_RULES};
use ppo_skins::library_setup::{best_file, files_of};
use ppo_skins::listing::{Gamebanana, ListingItem, ListingQuery, SkinListing, MAX_DOWNLOAD};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Downloads at once; a site's free service.
const DOWNLOADS: usize = 8;
/// Mods checked at once, each on up to four cores.
const CHECKS: usize = 3;

async fn tried<T, F: std::future::Future<Output = Result<T, String>>>(what: &str, mut run: impl FnMut() -> F) -> Result<T, String> {
    let mut last = String::new();
    for wait in [0, 5, 20, 60] {
        tokio::time::sleep(Duration::from_secs(wait)).await;
        match run().await {
            Ok(got) => return Ok(got),
            Err(e) if e == "The file is too large." => return Err(e),
            Err(e) => last = e,
        }
    }
    Err(format!("{what}: {last}"))
}

fn md5_of(bytes: &[u8]) -> String {
    use md5::Digest;
    md5::Md5::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

struct Bench {
    card: PathBuf,
    disc: String,
    scratch: PathBuf,
    turns: tokio::sync::Semaphore,
}

/// `item`'s entry, and how many bytes it took.
async fn check(bench: Arc<Bench>, item: &ListingItem, before: Option<&CheckedMod>) -> Result<(CheckedMod, usize), String> {
    let files = tried("files", || Gamebanana.files(&item.id)).await?;
    if let Some(same) = before.filter(|b| b.is_of(&files)) {
        return Ok((CheckedMod { updated: item.updated, ..same.clone() }, 0));
    }
    let mut entry = CheckedMod { updated: item.updated, ..Default::default() };
    let Some(file) = best_file(&files).cloned() else { return Ok((entry, 0)) };
    (entry.file, entry.md5) = (file.id, file.md5.clone());
    let bytes = match tried("download", || Gamebanana.download(&file, MAX_DOWNLOAD, None)).await {
        Ok(got) => got.bytes,
        Err(e) if e == "The file is too large." => return Ok((entry, 0)),
        Err(e) => return Err(e),
    };
    if md5_of(&bytes) != file.md5 {
        return Err(format!("file {} has another MD5 than GameBanana says", file.id));
    }
    let size = bytes.len();
    let _turn = bench.turns.acquire().await.map_err(|e| e.to_string())?;
    let (item_id, dir, name, b) = (item.id.clone(), bench.scratch.join(&item.id), item.name.clone(), bench.clone());
    let result = tokio::task::spawn_blocking(move || {
        // (An archive no reader takes is one the launcher can't install either.)
        let found = match files_of(&file.name, bytes) {
            Ok(files) => ppo_skins::import::find_skins(files),
            Err(e) => {
                println!("{}: {} can't be read, {e}", item_id, file.name);
                Vec::new()
            }
        };
        let _ = std::fs::remove_dir_all(&dir);
        let mut lib = Library::open(&dir).with_disc(Some(ppo_skins::pack::disc_reader(&b.disc, None)));
        let result = lib.add(found, Some(&b.card), SkinSource::File, &name);
        let _ = std::fs::remove_dir_all(&dir);
        result
    })
    .await
    .map_err(|e| e.to_string())??;
    if result.added.iter().any(|s| s.checks.findings.iter().any(|f| f == "noCard")) {
        return Err("no stock costume to compare with".into());
    }
    entry.count(&result);
    if entry.standing() == Standing::Unusable {
        println!("{}: {:?} {:?}", item.id, result.refused, result.added.iter().map(|s| &s.checks.findings).collect::<Vec<_>>());
    }
    Ok((entry, size))
}

fn save(path: &Path, list: &CheckedMods) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, list.write()).and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| format!("{}: {e}", path.display()))
}

#[tokio::main]
async fn main() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let only: Option<BTreeSet<u32>> = args.iter().position(|a| a == "--fighters").map(|i| {
        args.remove(i);
        args.remove(i).split(',').filter_map(|n| n.parse().ok()).collect()
    });
    let [out, card, disc] = args.as_slice() else { return Err("see the top of check_mods.rs".into()) };
    let out = Path::new(out);
    if !Path::new(card).is_file() || !Path::new(disc).is_dir() {
        return Err("the card or the disc folder isn't there".into());
    }
    let mut list = std::fs::read(out).ok().and_then(|j| CheckedMods::read(&j)).unwrap_or(CheckedMods { v: VERSION, rules: CHECK_RULES, mods: BTreeMap::new() });
    let at = Instant::now();

    let mut mods: BTreeMap<u64, ListingItem> = BTreeMap::new();
    for f in FIGHTERS.iter().map(|f| u32::from(f.cosmetic)).collect::<BTreeSet<_>>() {
        if ppo_skins::listing::gamebanana_category(f).is_none() || only.as_ref().is_some_and(|o| !o.contains(&f)) {
            continue;
        }
        let query = ListingQuery { fighter: Some(f), ..Default::default() };
        for page in 1.. {
            let got = tried("list", || Gamebanana.list(&query, page)).await?;
            mods.extend(got.items.into_iter().filter_map(|i| Some((i.id.parse().ok()?, i))));
            if !got.more {
                break;
            }
        }
    }
    if only.is_none() {
        list.mods.retain(|id, _| mods.contains_key(id));
    }
    let todo: Vec<(u64, ListingItem)> = mods.iter().filter(|(id, i)| list.mods.get(id).is_none_or(|m| m.updated != i.updated)).map(|(id, i)| (*id, i.clone())).collect();
    println!("{} mods, {} to check", mods.len(), todo.len());

    let scratch = std::env::temp_dir().join(format!("ppo-check-mods-{}", std::process::id()));
    let bench = Arc::new(Bench { card: card.into(), disc: disc.clone(), scratch: scratch.clone(), turns: tokio::sync::Semaphore::new(CHECKS) });
    let total = todo.len();
    let before = list.mods.clone();
    let mut runs = futures::stream::iter(todo)
        .map(|(id, item)| {
            let (bench, before) = (bench.clone(), before.get(&id).cloned());
            async move { (id, check(bench, &item, before.as_ref()).await, item.name) }
        })
        .buffer_unordered(DOWNLOADS);
    let (mut done, mut bytes, mut failed) = (0, 0, 0);
    while let Some((id, got, name)) = runs.next().await {
        done += 1;
        match got {
            Ok((entry, size)) => {
                bytes += size;
                println!("[{done}/{total} {} s] {id} {name}: {:?} ({} of {} online, {} offline)", at.elapsed().as_secs(), entry.standing(), entry.online, entry.costumes, entry.offline);
                list.mods.insert(id, entry);
            }
            Err(e) => {
                failed += 1;
                println!("[{done}/{total}] {id} {name}: not checked, {e}");
            }
        }
        if done % 20 == 0 {
            save(out, &list)?;
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    save(out, &list)?;
    let of = |s: Standing| list.mods.values().filter(|m| m.standing() == s).count();
    println!(
        "{} mods: {} verified, {} partly, {} offline only, {} unusable; {failed} not checked; {} MB downloaded in {} s",
        list.mods.len(), of(Standing::Verified), of(Standing::Partly), of(Standing::Offline), of(Standing::Unusable), bytes >> 20, at.elapsed().as_secs()
    );
    Ok(())
}
