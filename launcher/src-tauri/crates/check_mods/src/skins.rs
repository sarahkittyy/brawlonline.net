//! Fighter skins (ppo-skins): every mod in GameBanana's Brawl costume categories.

use crate::{Bench, Counts, Kind};
use futures::future::BoxFuture;
use ppo_skins::fighters::FIGHTERS;
use ppo_skins::library::{Library, SkinSource, CHECK_RULES};
use ppo_skins::listing::{gamebanana_category, Gamebanana, ListingItem, ListingQuery, SkinListing, MAX_DOWNLOAD};
use std::collections::BTreeSet;

pub const KIND: Kind = Kind { name: "skins", list: "checked.json", rules: CHECK_RULES, basis: env!("SKINS_BASIS"), largest: MAX_DOWNLOAD, hidden: &HIDDEN, all, check };

/// Kept off the Skins page.
const HIDDEN: [u64; 1] = [
    442363, // Midnight Zelda
];

fn all() -> BoxFuture<'static, Result<Vec<ListingItem>, String>> {
    Box::pin(async {
        let mut mods = Vec::new();
        for f in FIGHTERS.iter().map(|f| u32::from(f.cosmetic)).collect::<BTreeSet<_>>() {
            if gamebanana_category(f).is_none() {
                continue;
            }
            let query = ListingQuery { fighter: Some(f), ..Default::default() };
            for page in 1.. {
                let got = crate::tried(|| Gamebanana.list(&query, page)).await?;
                mods.extend(got.items);
                if !got.more {
                    break;
                }
            }
        }
        Ok(mods)
    })
}

/// As the launcher would install it.
fn check(bench: &Bench, file: &str, bytes: Vec<u8>) -> Result<Counts, String> {
    // (An archive no reader takes is one the launcher can't install either.)
    let (found, mut notes) = match ppo_skins::library_setup::files_of(file, bytes) {
        Ok(files) => (ppo_skins::import::find_skins(files), Vec::new()),
        Err(e) => (Vec::new(), vec![format!("can't be read: {e}")]),
    };
    let disc = ppo_skins::pack::disc_reader(&bench.disc.to_string_lossy(), None);
    let mut library = Library::open(&bench.scratch).with_disc(Some(disc));
    let result = library.add(found, Some(&bench.card), SkinSource::File, file)?;
    if result.added.iter().any(|s| s.checks.findings.iter().any(|f| f == "noCard")) {
        return Err("no stock costume to compare with".into());
    }
    let mut entry = ppo_skins::checked::CheckedMod::default();
    entry.count(&result);
    if entry.online == 0 {
        notes.extend(result.refused.iter().map(|r| format!("{r:?}")));
        notes.extend(result.added.iter().map(|s| s.checks.findings.join(", ")));
        notes.truncate(3);
    }
    Ok(Counts { costumes: entry.costumes, online: entry.online, offline: entry.offline, notes })
}
