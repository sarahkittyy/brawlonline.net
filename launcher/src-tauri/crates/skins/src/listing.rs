//! Where the Skins page's Install list comes from (docs/design/skins-library.md §3, §10.1):
//! GameBanana's public API (apiv11, no key), Super Smash Bros. Brawl's Skins > Costumes section, one
//! category a fighter; and Brawl Mart (brawlm.art), the Brawl Vault's archive, read from its pages
//! (ppo-mod-pack's `sources`). A source is a [`SkinListing`].

use futures::future::BoxFuture;
use ppo_common::node_fetch::NodeFetch;
use serde::Serialize;
use serde_json::Value;

/// One entry of the list.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListingItem {
    /// Which source: "gamebanana" or "brawlMart".
    pub source: &'static str,
    /// The source's id of it (GameBanana's mod id; Brawl Mart's entry id and share key, "821/tG13g").
    pub id: String,
    pub name: String,
    pub author: String,
    /// Its picture (the source's own small one), if any.
    pub thumb: Option<String>,
    /// Its page on the source's site (credit, and what it says about itself).
    pub page: String,
    pub downloads: u64,
    pub likes: u64,
    /// Seconds since 1970.
    pub updated: u64,
    /// What our own check of it found (checked.rs), of the file it has now.
    pub checked: Option<crate::checked::Standing>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListingPage {
    pub items: Vec<ListingItem>,
    /// There are more pages.
    pub more: bool,
    /// There is a list of checked mods, and the items say what it knows of them.
    pub checked: bool,
}

/// A file of an entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListingFile {
    pub id: u64,
    pub name: String,
    pub size: u64,
    /// Where it downloads from.
    pub url: String,
    /// An archive or costume the launcher reads (.zip, .rar, .7z, .pac, .pcs) from a host it can
    /// fetch from.
    pub readable: bool,
    /// The source's MD5 of it, or empty.
    pub md5: String,
}

/// How the list is sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ListingSort {
    #[default]
    Popular,
    New,
}

pub trait SkinListing: Send + Sync {
    /// The skins of the fighter with Masquerade id `fighter`, page `page` (from 1).
    fn list(&self, fighter: u32, page: u32, sort: ListingSort) -> BoxFuture<'_, Result<ListingPage, String>>;
    /// An entry's files.
    fn files(&self, id: &str) -> BoxFuture<'_, Result<Vec<ListingFile>, String>>;
    /// A file's bytes (at most `max`).
    fn download(&self, file: &ListingFile, max: u64) -> BoxFuture<'_, Result<Vec<u8>, String>>;
    /// The page an entry's skins credit (`SkinSource`'s `page`).
    fn page(&self, id: &str) -> String;
    /// Where an installed skin of entry `id`, file `file`, came from.
    fn source_of(&self, id: &str, file: &ListingFile) -> crate::library::SkinSource;
}

/// GameBanana's Brawl costume category of each fighter (Masquerade id); the Pokémon Trainer's
/// three share one.
pub fn gamebanana_category(fighter: u32) -> Option<u64> {
    Some(match fighter {
        0 => 10133,  // Mario
        1 => 10134,  // Donkey Kong
        2 => 10135,  // Link
        3 => 10136,  // Samus
        4 => 10137,  // Zero Suit Samus
        5 => 10138,  // Yoshi
        6 => 10139,  // Kirby
        7 => 10140,  // Fox
        8 => 10132,  // Pikachu
        9 => 10157,  // Luigi
        10 => 10159, // Captain Falcon
        11 => 10155, // Ness
        12 => 10141, // Bowser
        13 => 10142, // Peach
        14 => 10144, // Zelda
        15 => 10145, // Sheik
        16 => 10143, // Ice Climbers
        17 => 10156, // Marth
        18 => 10163, // Mr. Game & Watch
        19 => 10158, // Falco
        20 => 10162, // Ganondorf
        21 => 10147, // Wario
        22 => 10151, // Meta Knight
        23 => 10146, // Pit
        24 => 10154, // Olimar
        25 => 10152, // Lucas
        26 => 10150, // Diddy Kong
        28 => 10172, // Charizard
        29 => 10180, // Squirtle
        30 => 10171, // Ivysaur
        31 => 10153, // King Dedede
        32 => 10160, // Lucario
        33 => 10148, // Ike
        34 => 10161, // R.O.B.
        35 => 10164, // Jigglypuff
        36 => 10165, // Toon Link
        37 => 10166, // Wolf
        38 => 10167, // Snake
        39 => 10168, // Sonic
        40 => 11866, // Mewtwo
        41 => 11867, // Roy
        42 => 12259, // Knuckles
        _ => return None,
    })
}

const API: &str = "https://gamebanana.com/apiv11";
/// (The most GameBanana gives.)
pub const PER_PAGE: u32 = 50;
/// A file larger than this is not downloaded (a costume pack is a few MB).
pub const MAX_DOWNLOAD: u64 = 64 * 1024 * 1024;

/// GameBanana's apiv11.
pub struct Gamebanana;

pub(crate) async fn get(url: &str, max: u64) -> Result<Vec<u8>, String> {
    let answer = NodeFetch.get_with(url, Vec::new()).await.map_err(|e| format!("{e:?}"))?;
    if !answer.ok() {
        return Err(format!("{} answered {}", url.split('/').nth(2).unwrap_or(""), answer.status));
    }
    let mut out = Vec::new();
    if let Some(mut body) = answer.body {
        while let Some(chunk) = body.chunk().await.map_err(|e| format!("{e:?}"))? {
            out.extend_from_slice(&chunk);
            if out.len() as u64 > max {
                return Err("The file is too large.".into());
            }
        }
    }
    Ok(out)
}

fn str_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn num_of(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(Value::as_u64).unwrap_or(0)
}

/// GameBanana's answer to `Mod/Index`.
pub fn parse_gamebanana_index(json: &Value) -> ListingPage {
    let items: Vec<ListingItem> = json
        .get("_aRecords")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|r| r.get("_sModelName").and_then(Value::as_str) == Some("Mod"))
        .filter_map(|r| {
            let id = r.get("_idRow")?.as_u64()?;
            let thumb = r
                .pointer("/_aPreviewMedia/_aImages/0")
                .and_then(|img| {
                    let base = img.get("_sBaseUrl")?.as_str()?;
                    let file = img.get("_sFile220").or(img.get("_sFile"))?.as_str()?;
                    Some(format!("{base}/{file}"))
                })
                .filter(|u| u.starts_with("https://images.gamebanana.com/"));
            Some(ListingItem {
                source: "gamebanana",
                id: id.to_string(),
                name: str_of(r, "_sName"),
                author: r.pointer("/_aSubmitter/_sName").and_then(Value::as_str).unwrap_or_default().to_owned(),
                thumb,
                page: format!("https://gamebanana.com/mods/{id}"),
                downloads: num_of(r, "_nDownloadCount"),
                likes: num_of(r, "_nLikeCount"),
                updated: num_of(r, "_tsDateModified").max(num_of(r, "_tsDateAdded")),
                checked: None,
            })
        })
        .collect();
    let more = !json.pointer("/_aMetadata/_bIsComplete").and_then(Value::as_bool).unwrap_or(true);
    ListingPage { items, more, checked: false }
}

/// GameBanana's answer to `Mod/<id>?_csvProperties=_aFiles`.
pub fn parse_gamebanana_files(json: &Value) -> Vec<ListingFile> {
    json.get("_aFiles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let id = f.get("_idRow")?.as_u64()?;
            let name = str_of(f, "_sFile");
            Some(ListingFile {
                id,
                readable: readable_name(&name),
                name,
                size: num_of(f, "_nFilesize"),
                md5: str_of(f, "_sMd5Checksum").to_lowercase(),
                url: format!("https://gamebanana.com/dl/{id}"),
            })
        })
        .collect()
}

impl SkinListing for Gamebanana {
    fn list(&self, fighter: u32, page: u32, sort: ListingSort) -> BoxFuture<'_, Result<ListingPage, String>> {
        Box::pin(async move {
            let category = gamebanana_category(fighter).ok_or("No skins of this fighter")?;
            let sort = match sort {
                ListingSort::Popular => "Generic_MostDownloaded",
                ListingSort::New => "Generic_Newest",
            };
            let url = format!(
                "{API}/Mod/Index?_nPage={}&_nPerpage={PER_PAGE}&_aFilters%5BGeneric_Category%5D={category}&_sSort={sort}",
                page.max(1)
            );
            let body = get(&url, 4 * 1024 * 1024).await?;
            let json: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
            Ok(parse_gamebanana_index(&json))
        })
    }

    fn files(&self, id: &str) -> BoxFuture<'_, Result<Vec<ListingFile>, String>> {
        let id = id.to_owned();
        Box::pin(async move {
            let body = get(&format!("{API}/Mod/{id}?_csvProperties=_aFiles"), 1024 * 1024).await?;
            let json: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
            Ok(parse_gamebanana_files(&json))
        })
    }

    fn download(&self, file: &ListingFile, max: u64) -> BoxFuture<'_, Result<Vec<u8>, String>> {
        let url = file.url.clone();
        Box::pin(async move {
            if !url.starts_with("https://gamebanana.com/dl/") {
                return Err("Not a GameBanana file".into());
            }
            get(&url, max).await
        })
    }

    fn page(&self, id: &str) -> String {
        format!("https://gamebanana.com/mods/{id}")
    }

    fn source_of(&self, id: &str, file: &ListingFile) -> crate::library::SkinSource {
        crate::library::SkinSource::Gamebanana { mod_id: id.parse().unwrap_or(0), file_id: file.id, page: self.page(id) }
    }
}

/// A file name the launcher can read.
pub fn readable_name(name: &str) -> bool {
    let low = name.to_lowercase();
    [".zip", ".rar", ".7z", ".pac", ".pcs"].iter().any(|e| low.ends_with(e))
}

/// GameBanana's mod: its name, submitter and files (`Mod/<id>`).
pub async fn gamebanana_mod(id: u64) -> Result<(String, String, Vec<ListingFile>), String> {
    let body = get(&format!("{API}/Mod/{id}?_csvProperties=_sName,_aSubmitter,_aFiles"), 1024 * 1024).await?;
    let json: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    let author = json.pointer("/_aSubmitter/_sName").and_then(Value::as_str).unwrap_or_default().to_owned();
    Ok((str_of(&json, "_sName"), author, parse_gamebanana_files(&json)))
}

/// Brawl Mart's names of a fighter (Masquerade id): its search's `tier3`. P+'s newcomers (Mewtwo
/// aside) have none: Brawl Mart is Brawl's.
pub fn brawl_mart_names(fighter: u32) -> &'static [&'static str] {
    match fighter {
        0 => &["Mario"],
        1 => &["Donkey Kong"],
        2 => &["Link"],
        3 => &["Samus"],
        4 => &["Zero Suit Samus"],
        5 => &["Yoshi"],
        6 => &["Kirby"],
        7 => &["Fox"],
        8 => &["Pikachu"],
        9 => &["Luigi"],
        10 => &["Captain Falcon"],
        11 => &["Ness"],
        12 => &["Bowser"],
        13 => &["Peach"],
        14 => &["Zelda"],
        15 => &["Sheik"],
        16 => &["Ice Climbers"],
        17 => &["Marth"],
        18 => &["Mr. Game and Watch"],
        19 => &["Falco"],
        20 => &["Ganondorf"],
        21 => &["Wario (Classic)", "Wario (Ware)"],
        22 => &["Meta Knight"],
        23 => &["Pit"],
        24 => &["Olimar"],
        25 => &["Lucas"],
        26 => &["Diddy Kong"],
        28 => &["Charizard"],
        29 => &["Squirtle"],
        30 => &["Ivysaur"],
        31 => &["King Dedede"],
        32 => &["Lucario"],
        33 => &["Ike"],
        34 => &["R.O.B."],
        35 => &["Jigglypuff"],
        36 => &["Toon Link"],
        37 => &["Wolf"],
        38 => &["Solid Snake"],
        39 => &["Sonic"],
        40 => &["Mewtwo"],
        _ => &[],
    }
}

/// Brawl Mart (brawlm.art): its search pages, its entries' submitted links.
pub struct BrawlMart;

/// Brawl Mart's entries per search page.
const MART_PER_PAGE: u64 = 21;

fn mart_item(m: ppo_mod_pack::sources::MartItem) -> ListingItem {
    // Pictures only from an image host that serves them over https itself (imgur); the Vault's old
    // hosts are mostly gone or plain http.
    let thumb = m
        .previews
        .iter()
        .map(|p| p.replace("http://i.imgur.com/", "https://i.imgur.com/"))
        .find(|p| p.starts_with("https://i.imgur.com/"));
    ListingItem {
        source: "brawlMart",
        page: format!("https://brawlm.art/mod/{}/{}", m.id, m.share),
        id: format!("{}/{}", m.id, m.share),
        name: m.title,
        author: m.author,
        thumb,
        downloads: m.downloads,
        likes: 0,
        updated: 0,
        checked: None,
    }
}

impl SkinListing for BrawlMart {
    fn list(&self, fighter: u32, page: u32, sort: ListingSort) -> BoxFuture<'_, Result<ListingPage, String>> {
        Box::pin(async move {
            let names = brawl_mart_names(fighter);
            if names.is_empty() {
                return Ok(ListingPage { items: Vec::new(), more: false, checked: false });
            }
            let url = ppo_mod_pack::sources::mart_search_url(names, page.max(1), sort == ListingSort::New);
            let html = ppo_mod_pack::sources::get(&url, 4 * 1024 * 1024).await?;
            let (items, total) = ppo_mod_pack::sources::parse_mart_search(&String::from_utf8_lossy(&html.bytes));
            let more = u64::from(page.max(1)) * MART_PER_PAGE < total;
            Ok(ListingPage { items: items.into_iter().map(mart_item).collect(), more, checked: false })
        })
    }

    fn files(&self, id: &str) -> BoxFuture<'_, Result<Vec<ListingFile>, String>> {
        let page = self.page(id);
        Box::pin(async move {
            let html = ppo_mod_pack::sources::get(&page, 4 * 1024 * 1024).await?;
            let (link, _) = ppo_mod_pack::sources::parse_mart_mod(&String::from_utf8_lossy(&html.bytes)).ok_or("No download on this page")?;
            let fetchable = ppo_mod_pack::sources::resolve(&link) != ppo_mod_pack::sources::Resolve::Browser;
            let name = link.split(['?', '#']).next().unwrap_or(&link).rsplit('/').next().unwrap_or_default().replace('+', " ");
            // A MediaFire or Dropbox page names its file only once it is fetched.
            let readable = fetchable && (readable_name(&name) || !name.contains('.'));
            Ok(vec![ListingFile { id: 0, name, size: 0, url: link, readable, md5: String::new() }])
        })
    }

    fn download(&self, file: &ListingFile, max: u64) -> BoxFuture<'_, Result<Vec<u8>, String>> {
        let url = file.url.clone();
        Box::pin(async move {
            let got = ppo_mod_pack::sources::fetch_link(&url).await?;
            if got.bytes.len() as u64 > max {
                return Err("The file is too large.".into());
            }
            Ok(got.bytes)
        })
    }

    fn page(&self, id: &str) -> String {
        format!("https://brawlm.art/mod/{id}")
    }

    fn source_of(&self, id: &str, _file: &ListingFile) -> crate::library::SkinSource {
        let (entry, share) = id.split_once('/').unwrap_or((id, ""));
        crate::library::SkinSource::BrawlMart { id: entry.to_owned(), share: share.to_owned(), page: self.page(id) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fighters::FIGHTERS;
    use serde_json::json;

    #[test]
    fn every_fighter_has_a_category() {
        for f in FIGHTERS.iter() {
            assert!(gamebanana_category(u32::from(f.cosmetic)).is_some(), "{}", f.name);
            // Brawl Mart has Brawl's fighters and Mewtwo.
            assert_eq!(brawl_mart_names(u32::from(f.cosmetic)).is_empty(), [41, 42].contains(&f.cosmetic), "{}", f.name);
        }
    }

    #[test]
    fn brawl_mart_entries_keep_their_share_key() {
        let item = mart_item(ppo_mod_pack::sources::MartItem {
            id: "821".into(),
            share: "tG13g".into(),
            title: "Striker Mario".into(),
            author: "marvin".into(),
            downloads: 3056,
            download_link: "http://www.mediafire.com/download/g06/x.zip".into(),
            previews: vec!["http://s571.photobucket.com/a.jpg".into(), "http://i.imgur.com/X3P.jpg".into()],
            types: vec![],
        });
        assert_eq!((item.source, item.id.as_str()), ("brawlMart", "821/tG13g"));
        assert_eq!(item.page, "https://brawlm.art/mod/821/tG13g");
        assert_eq!(item.thumb.as_deref(), Some("https://i.imgur.com/X3P.jpg"));
        let file = ListingFile { id: 0, name: "x.zip".into(), size: 0, url: String::new(), readable: true, md5: String::new() };
        let page = "https://brawlm.art/mod/821/tG13g".to_owned();
        assert_eq!(BrawlMart.source_of("821/tG13g", &file), crate::library::SkinSource::BrawlMart { id: "821".into(), share: "tG13g".into(), page });
    }

    #[test]
    fn reads_an_index() {
        let json = json!({
            "_aMetadata": { "_nRecordCount": 120, "_bIsComplete": false, "_nPerpage": 30 },
            "_aRecords": [
                { "_idRow": 247084, "_sModelName": "Mod", "_sName": "Metal Mario", "_tsDateAdded": 100,
                  "_tsDateModified": 200, "_nLikeCount": 7, "_nDownloadCount": 900,
                  "_aSubmitter": { "_sName": "someone" },
                  "_aPreviewMedia": { "_aImages": [{ "_sBaseUrl": "https://images.gamebanana.com/img/ss/mods",
                    "_sFile": "a.jpg", "_sFile220": "220-90_a.jpg" }] } },
                { "_idRow": 5, "_sModelName": "Wip", "_sName": "not a mod" },
                { "_idRow": 6, "_sModelName": "Mod", "_sName": "No picture",
                  "_aPreviewMedia": { "_aImages": [{ "_sBaseUrl": "https://elsewhere.example", "_sFile": "x.jpg" }] } }
            ]
        });
        let page = parse_gamebanana_index(&json);
        assert!(page.more);
        assert_eq!(page.items.len(), 2);
        let m = &page.items[0];
        assert_eq!((m.id.as_str(), m.name.as_str(), m.author.as_str()), ("247084", "Metal Mario", "someone"));
        assert_eq!(m.thumb.as_deref(), Some("https://images.gamebanana.com/img/ss/mods/220-90_a.jpg"));
        assert_eq!((m.downloads, m.likes, m.updated), (900, 7, 200));
        assert_eq!(page.items[1].thumb, None, "pictures only from GameBanana's own image host");
    }

    #[test]
    fn reads_files() {
        let json = json!({ "_aFiles": [
            { "_idRow": 489230, "_sFile": "metal_mario.zip", "_nFilesize": 1234 },
            { "_idRow": 2, "_sFile": "pack.7z", "_nFilesize": 5 },
            { "_idRow": 3, "_sFile": "notes.txt", "_nFilesize": 5 }
        ]});
        let files = parse_gamebanana_files(&json);
        assert_eq!(files[0].url, "https://gamebanana.com/dl/489230");
        assert!(files[0].readable && files[1].readable && !files[2].readable);
    }
}
