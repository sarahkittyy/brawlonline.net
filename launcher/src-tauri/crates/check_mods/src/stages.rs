//! Stage skins (ppo-stages): every mod in GameBanana's Brawl stage categories.

use crate::{Bench, Counts, Kind};
use futures::future::BoxFuture;
use ppo_skins::listing::{Gamebanana, ListingItem, ListingQuery, SkinListing, STAGES};
use ppo_stages::check::{check as check_stage, stages_in, CHECK_RULES, MAX_DOWNLOAD};
use ppo_stages::layouts::Stock;

pub const KIND: Kind =
    Kind { name: "stages", list: "checked-stages.json", rules: CHECK_RULES, basis: env!("STAGES_BASIS"), largest: MAX_DOWNLOAD, hidden: &[], all, check };

fn all() -> BoxFuture<'static, Result<Vec<ListingItem>, String>> {
    Box::pin(async {
        let query = ListingQuery { section: Some(STAGES), ..Default::default() };
        let mut mods = Vec::new();
        for page in 1.. {
            let got = crate::tried(|| Gamebanana.list(&query, page)).await?;
            mods.extend(got.items);
            if !got.more {
                break;
            }
        }
        Ok(mods)
    })
}

/// As the launcher would install it.
fn check(bench: &Bench, file: &str, bytes: Vec<u8>) -> Result<Counts, String> {
    let stock = Stock::read(&bench.card, ppo_stages::setup::ROOT)?;
    let mut out = Counts::default();
    let files = match stages_in(file, &bytes) {
        Ok(files) => files,
        Err(e) => {
            out.notes.push(format!("can't be read: {e}"));
            return Ok(out);
        }
    };
    for (f, c) in files.iter().filter_map(|f| Some((f, check_stage(&stock, &f.path, &f.data)?))) {
        out.costumes += 1;
        out.online += u32::from(c.online());
        out.offline += u32::from(!c.online() && c.usable());
        if !c.online() && out.notes.len() < 3 {
            out.notes.push(format!("{}: {:?} {}", f.path, c.findings, c.offline.unwrap_or_default()));
        }
    }
    Ok(out)
}
