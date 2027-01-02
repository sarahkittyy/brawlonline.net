//! What the Install list shows of SSBM Nucleus and GameBanana together, and an import of a link, as the launcher does them:
//!
//!   cargo run -p ppo-skins --example nucleus_list -- <folder for its data> [<card> <link>..]

use ppo_skins::checked::Checked;
use ppo_skins::import::find_skins;
use ppo_skins::library::Library;
use ppo_skins::library_setup::{files_of, shared::fetch_url};
use ppo_skins::listing::{ListingQuery, ListingSort};
use ppo_skins::sites::Sites;
use std::path::Path;
use std::time::Instant;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data = Path::new(&args[0]);
    let (sites, checked) = (Sites::default(), Checked::new("https://brawlonline.net", data));
    let all = ListingQuery::default();
    let of = |fighter, sort| ListingQuery { fighter: Some(fighter), sort, ..Default::default() };
    for (query, only) in [(all, None), (of(0, ListingSort::New), None), (of(18, ListingSort::Popular), Some("nucleus".to_owned())), (ListingQuery { search: "banana".into(), ..Default::default() }, None)] {
        for page in 1..=2 {
            let at = Instant::now();
            let got = sites.list(&query, only.as_slice(), page, &checked).await.unwrap();
            let theirs = got.items.iter().filter(|i| i.source == "nucleus").count();
            println!("{only:?} page {page}: {} entries, {theirs} of Nucleus, more {}, {} ms", got.items.len(), got.more, at.elapsed().as_millis());
            for i in got.items.iter().take(5) {
                println!("  {} {} by {} [{:?}] {} downloads, {:?}", i.id, i.name, i.author, i.kind, i.downloads, i.checked);
            }
        }
    }
    for url in args.iter().skip(2) {
        let at = Instant::now();
        let got = match fetch_url(url, std::sync::Arc::new(|_, _| {})).await {
            Ok(got) => got,
            Err(e) => {
                println!("{url}: {e}");
                continue;
            }
        };
        let fetched = at.elapsed().as_millis();
        let found = find_skins(files_of(&got.file, got.bytes).unwrap());
        let result = Library::open(data).add(found, Some(Path::new(&args[1])), got.source, &got.name).unwrap();
        println!("{url}: {} by {:?}, fetched in {fetched} ms, added in {} ms", got.name, got.author, at.elapsed().as_millis() - fetched);
        for s in &result.added {
            println!("  {} [{}] {:?} {:?} from {:?}", s.name, s.fighter, s.checks.verdict, s.checks.findings, s.origin);
        }
        result.refused.iter().for_each(|r| println!("  refused: {r:?}"));
    }
}
