//! Where the Skins page's Install list comes from (docs/design/skins-library.md §3, §10.1):
//! GameBanana's public API (apiv11, no key), Super Smash Bros. Brawl's Skins > Costumes section, one
//! category a fighter; and Brawl Mart (brawlm.art), the Brawl Vault's archive, read from its pages
//! (ppo-mod-pack's `sources`). A source is a [`SkinListing`].

use crate::fighters::{by_cosmetic, FIGHTERS};
use futures::future::BoxFuture;
use ppo_mod_pack::sources::{fetch_link_or_copy, get_telling, parse_mart_mod, parse_source, resolve, Fetched, MartMod, OnBytes, Resolve, SourceRef};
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
    /// The fighter it is for (gmCharacterKind), when the source says.
    pub kind: Option<u8>,
    /// Its picture (one of the source's own smaller ones), if any.
    pub thumb: Option<String>,
    /// Its screenshots, the first one first.
    pub shots: Vec<ListingShot>,
    /// Its page on the source's site (credit, and what it says about itself).
    pub page: String,
    pub downloads: u64,
    pub likes: u64,
    /// Seconds since 1970.
    pub updated: u64,
    /// What our own check of it found (checked.rs), of the file it has now.
    pub checked: Option<crate::checked::Standing>,
}

/// A screenshot: a small one for a strip of them, and the whole picture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListingShot {
    pub small: String,
    pub full: String,
}

/// (Some mods have fifty.)
const MAX_SHOTS: usize = 12;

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
    /// Where a copy of it is, for when `url` gives nothing.
    pub copy: Option<String>,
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
    /// The skins of the fighter with Masquerade id `fighter` (None: of every fighter) with `search` in their
    /// name (empty: all of them), page `page` (from 1).
    fn list(&self, fighter: Option<u32>, search: &str, page: u32, sort: ListingSort) -> BoxFuture<'_, Result<ListingPage, String>>;
    /// An entry's files.
    fn files(&self, id: &str) -> BoxFuture<'_, Result<Vec<ListingFile>, String>>;
    /// A file's bytes (at most `max`), `on_bytes` told how it goes.
    fn download(&self, file: &ListingFile, max: u64, on_bytes: Option<OnBytes>) -> BoxFuture<'_, Result<Fetched, String>>;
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

/// GameBanana's category of every fighter's costumes; each fighter's is in it, beside some that are
/// no fighter's of Project+.
const GAMEBANANA_COSTUMES: u64 = 10131;

/// The fighter (gmCharacterKind) whose category an entry is in.
fn gamebanana_kind(record: &Value) -> Option<u8> {
    let url = record.pointer("/_aSubCategory/_sProfileUrl")?.as_str()?;
    let category: u64 = url.rsplit('/').next()?.parse().ok()?;
    FIGHTERS.iter().find(|f| gamebanana_category(u32::from(f.cosmetic)) == Some(category)).map(|f| f.kind)
}

const API: &str = "https://gamebanana.com/apiv11";
/// (The most GameBanana gives.)
pub const PER_PAGE: u32 = 50;
/// A file larger than this is not downloaded (a costume pack is a few MB).
pub const MAX_DOWNLOAD: u64 = 64 * 1024 * 1024;

/// GameBanana's apiv11.
pub struct Gamebanana;

pub(crate) async fn get(url: &str, max: u64) -> Result<Vec<u8>, String> {
    ppo_mod_pack::sources::get(url, max).await.map(|f| f.bytes)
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
            let images = r.pointer("/_aPreviewMedia/_aImages").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
            // (The first one comes in 530 and 220 px too, the others only whole and 100 px wide.)
            let url = |img: &Value, sizes: &[&str]| {
                let base = img.get("_sBaseUrl")?.as_str()?;
                let file = sizes.iter().find_map(|k| img.get(*k)?.as_str())?;
                Some(format!("{base}/{file}")).filter(|u| u.starts_with("https://images.gamebanana.com/"))
            };
            let thumb = images.first().and_then(|i| url(i, &["_sFile530", "_sFile220", "_sFile"]));
            let shots = images
                .iter()
                .filter_map(|i| Some(ListingShot { small: url(i, &["_sFile220", "_sFile100", "_sFile"])?, full: url(i, &["_sFile"])? }))
                .take(MAX_SHOTS)
                .collect();
            Some(ListingItem {
                source: "gamebanana",
                id: id.to_string(),
                name: str_of(r, "_sName"),
                author: r.pointer("/_aSubmitter/_sName").and_then(Value::as_str).unwrap_or_default().to_owned(),
                kind: gamebanana_kind(r),
                thumb,
                shots,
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
                copy: None,
            })
        })
        .collect()
}

impl SkinListing for Gamebanana {
    fn list(&self, fighter: Option<u32>, search: &str, page: u32, sort: ListingSort) -> BoxFuture<'_, Result<ListingPage, String>> {
        let search = search.trim().to_owned();
        Box::pin(async move {
            let category = match fighter {
                Some(f) => gamebanana_category(f).ok_or("No skins of this fighter")?,
                None => GAMEBANANA_COSTUMES,
            };
            let named = if search.is_empty() {
                String::new()
            } else {
                // (A comma would end the word: GameBanana takes "contains,<word>".)
                format!("&_aFilters%5BGeneric_Name%5D=contains%2C{}", ppo_mod_pack::sources::url_part(&search.replace(',', " ")))
            };
            let sort = match sort {
                ListingSort::Popular => "Generic_MostDownloaded",
                ListingSort::New => "Generic_Newest",
            };
            let url = format!(
                "{API}/Mod/Index?_nPage={}&_nPerpage={PER_PAGE}&_aFilters%5BGeneric_Category%5D={category}{named}&_sSort={sort}",
                page.max(1)
            );
            let body = get(&url, 4 * 1024 * 1024).await?;
            let json: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
            let mut page = parse_gamebanana_index(&json);
            if fighter.is_none() {
                page.items.retain(|i| i.kind.is_some());
            }
            Ok(page)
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

    fn download(&self, file: &ListingFile, max: u64, on_bytes: Option<OnBytes>) -> BoxFuture<'_, Result<Fetched, String>> {
        let url = file.url.clone();
        Box::pin(async move {
            if !url.starts_with("https://gamebanana.com/dl/") {
                return Err("Not a GameBanana file".into());
            }
            get_telling(&url, max, on_bytes.as_ref()).await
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

/// The fighter (gmCharacterKind) an entry's kinds name ("Character › Texture › Mario").
fn mart_kind(types: &[String]) -> Option<u8> {
    let named = types.iter().filter_map(|t| t.rsplit(" › ").next());
    named.flat_map(|n| FIGHTERS.iter().filter(move |f| brawl_mart_names(u32::from(f.cosmetic)).contains(&n))).next().map(|f| f.kind)
}

fn mart_item(m: ppo_mod_pack::sources::MartItem) -> ListingItem {
    // Pictures only from an image host that serves them over https itself (imgur); the Vault's old
    // hosts are mostly gone or plain http.
    let shots: Vec<ListingShot> = m
        .previews
        .iter()
        .map(|p| p.replace("http://i.imgur.com/", "https://i.imgur.com/"))
        .filter(|p| p.starts_with("https://i.imgur.com/"))
        .take(MAX_SHOTS)
        .map(|p| ListingShot { small: p.clone(), full: p })
        .collect();
    ListingItem {
        source: "brawlMart",
        page: format!("https://brawlm.art/mod/{}/{}", m.id, m.share),
        id: format!("{}/{}", m.id, m.share),
        name: m.title,
        author: m.author,
        kind: mart_kind(&m.types),
        thumb: shots.first().map(|s| s.full.clone()),
        shots,
        downloads: m.downloads,
        likes: 0,
        updated: 0,
        checked: None,
    }
}

/// The title of the entry at `page` and its file; those of its mod, when its link is to one of GameBanana's.
pub async fn mart_files(page: &str) -> Result<(String, Vec<ListingFile>), String> {
    let html = ppo_mod_pack::sources::get(page, 4 * 1024 * 1024).await?;
    let MartMod { title, link, copy } = parse_mart_mod(&String::from_utf8_lossy(&html.bytes)).ok_or("No download on this page")?;
    if let Some(SourceRef::Gamebanana { mod_id: mod_id @ 1.., file_id }) = parse_source(&link) {
        // (A mod taken down there may still have its copy.)
        if let Ok((_, _, mut files)) = gamebanana_mod(mod_id).await {
            files.retain(|f| f.readable && file_id.is_none_or(|id| f.id == id));
            if !files.is_empty() {
                return Ok((title, files));
            }
        }
    }
    Ok((title, vec![mart_file(link, copy)]))
}

fn mart_file(link: String, copy: Option<String>) -> ListingFile {
    let name = link.split(['?', '#']).next().unwrap_or(&link).rsplit('/').next().unwrap_or_default().replace('+', " ");
    // A MediaFire or Dropbox page names its file only once it is fetched.
    let named = readable_name(&name) || !name.contains('.');
    let readable = copy.is_some() || (named && resolve(&link) != Resolve::Browser);
    ListingFile { id: 0, name, size: 0, url: link, readable, md5: String::new(), copy }
}

impl SkinListing for BrawlMart {
    fn list(&self, fighter: Option<u32>, search: &str, page: u32, sort: ListingSort) -> BoxFuture<'_, Result<ListingPage, String>> {
        let search = search.trim().to_owned();
        Box::pin(async move {
            let names = fighter.map_or(&[][..], brawl_mart_names);
            if fighter.is_some() && names.is_empty() {
                return Ok(ListingPage { items: Vec::new(), more: false, checked: false });
            }
            let url = ppo_mod_pack::sources::mart_search_url(names, &search, page.max(1), sort == ListingSort::New);
            let html = ppo_mod_pack::sources::get(&url, 4 * 1024 * 1024).await?;
            let (items, total) = ppo_mod_pack::sources::parse_mart_search(&String::from_utf8_lossy(&html.bytes));
            let more = u64::from(page.max(1)) * MART_PER_PAGE < total;
            let mut items: Vec<ListingItem> = items.into_iter().map(mart_item).collect();
            match fighter.and_then(by_cosmetic) {
                // (An entry for several fighters is listed under each.)
                Some(f) => items.iter_mut().for_each(|i| i.kind = Some(f.kind)),
                None => items.retain(|i| i.kind.is_some()),
            }
            Ok(ListingPage { items, more, checked: false })
        })
    }

    fn files(&self, id: &str) -> BoxFuture<'_, Result<Vec<ListingFile>, String>> {
        let page = self.page(id);
        Box::pin(async move { mart_files(&page).await.map(|(_, files)| files) })
    }

    fn download(&self, file: &ListingFile, max: u64, on_bytes: Option<OnBytes>) -> BoxFuture<'_, Result<Fetched, String>> {
        let (url, copy) = (file.url.clone(), file.copy.clone());
        Box::pin(async move {
            let got = fetch_link_or_copy(&url, copy.as_deref(), on_bytes.as_ref()).await?;
            if got.bytes.len() as u64 > max {
                return Err("The file is too large.".into());
            }
            Ok(got)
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
    fn a_brawl_mart_entry_with_a_copy_can_be_read() {
        let copy = Some("https://archive.org/download/kc-mm_16663/download.zip".to_owned());
        let readable = |link: &str, copy: &Option<String>| mart_file(link.into(), copy.clone()).readable;
        assert!(readable("http://www.mediafire.com/?y3mm3hmjjtj", &None));
        assert!(!readable("https://mega.nz/file/15kETLZR#L4e2r4", &None));
        assert!(readable("https://mega.nz/file/15kETLZR#L4e2r4", &copy));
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
            types: vec!["Character › Texture › Mario".into()],
        });
        assert_eq!(item.kind, Some(0));
        assert_eq!(item.shots.len(), 1);
        assert_eq!((item.source, item.id.as_str()), ("brawlMart", "821/tG13g"));
        assert_eq!(item.page, "https://brawlm.art/mod/821/tG13g");
        assert_eq!(item.thumb.as_deref(), Some("https://i.imgur.com/X3P.jpg"));
        let file = ListingFile { id: 0, name: "x.zip".into(), size: 0, url: String::new(), readable: true, md5: String::new(), copy: None };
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
                  "_aSubCategory": { "_sProfileUrl": "https://gamebanana.com/mods/cats/10156" },
                  "_aPreviewMedia": { "_aImages": [
                    { "_sBaseUrl": "https://images.gamebanana.com/img/ss/mods",
                      "_sFile": "a.jpg", "_sFile220": "220-90_a.jpg", "_sFile530": "530-90_a.jpg" },
                    { "_sBaseUrl": "https://images.gamebanana.com/img/ss/mods", "_sFile": "b.jpg", "_sFile100": "100-90_b.jpg" },
                    { "_sBaseUrl": "https://elsewhere.example", "_sFile": "c.jpg" }] } },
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
        assert_eq!(m.kind, Some(0x13), "Marth's category");
        assert_eq!(m.thumb.as_deref(), Some("https://images.gamebanana.com/img/ss/mods/530-90_a.jpg"));
        let shots: Vec<_> = m.shots.iter().map(|s| (s.small.rsplit('/').next().unwrap(), s.full.rsplit('/').next().unwrap())).collect();
        assert_eq!(shots, [("220-90_a.jpg", "a.jpg"), ("100-90_b.jpg", "b.jpg")]);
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
