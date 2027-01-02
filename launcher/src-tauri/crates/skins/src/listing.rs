//! Where the Skins page's Install list comes from (docs/design/skins-library.md §3, §10.1):
//! GameBanana's public API (apiv11, no key), Super Smash Bros. Brawl's Skins > Costumes section, one
//! category a fighter. A source is a [`SkinListing`].

use crate::fighters::FIGHTERS;
use futures::future::BoxFuture;
use ppo_mod_pack::sources::{get_file, get_json, Fetched, OnBytes};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;

/// One entry of the list.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListingItem {
    /// Which source: [`GAMEBANANA`], SSBM Nucleus (nucleus.rs) or our own server (own_mods.rs).
    pub source: &'static str,
    /// The source's id of it (GameBanana's mod id).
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
    /// 0 when the list doesn't say: GameBanana's leaves it out ([`gamebanana_downloads`]).
    pub downloads: u64,
    pub likes: u64,
    pub views: u64,
    /// Seconds since 1970, as the next two.
    pub added: u64,
    /// When its author last posted an update of it, or added it.
    pub refreshed: u64,
    /// When anything about it last changed, its page's text too.
    pub updated: u64,
    /// The site shows it only behind a warning.
    pub mature: bool,
    /// What our own check of it found (checked.rs), of the file it has now.
    pub checked: Option<crate::checked::Standing>,
    /// It is a stage, not a skin ([`STAGES`]).
    pub stage: bool,
    /// The source's category it is in.
    #[serde(skip)]
    pub category: u64,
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
}

/// How the list is sorted: the most first, the newest first, or by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ListingSort {
    /// By downloads.
    #[default]
    Popular,
    Liked,
    Viewed,
    New,
    Updated,
    Name,
}

impl ListingSort {
    fn gamebanana(self) -> &'static str {
        match self {
            ListingSort::Popular => "Generic_MostDownloaded",
            ListingSort::Liked => "Generic_MostLiked",
            ListingSort::Viewed => "Generic_MostViewed",
            ListingSort::New => "Generic_Newest",
            ListingSort::Updated => "Generic_NewAndUpdated",
            ListingSort::Name => "Generic_Alphabetically",
        }
    }

    /// Sorts whole lists as the site would.
    pub(crate) fn sort(self, items: &mut [ListingItem]) {
        use std::cmp::Reverse;
        match self {
            ListingSort::Popular => items.sort_by_key(|i| Reverse(i.downloads)),
            ListingSort::Liked => items.sort_by_key(|i| Reverse(i.likes)),
            ListingSort::Viewed => items.sort_by_key(|i| Reverse(i.views)),
            ListingSort::New => items.sort_by_key(|i| Reverse(i.added)),
            ListingSort::Updated => items.sort_by_key(|i| Reverse(i.refreshed)),
            ListingSort::Name => items.sort_by_key(|i| i.name.to_lowercase()),
        }
    }
}

/// Which entries, and in which order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListingQuery {
    /// Another section than the costumes' ([`STAGES`]).
    pub section: Option<u64>,
    /// The fighter with this Masquerade id; none: every fighter.
    pub fighter: Option<u32>,
    /// Only names with this in them (empty: all).
    pub search: String,
    pub sort: ListingSort,
    /// Only what the site has featured.
    pub featured: bool,
    /// Only those added since (seconds since 1970).
    pub since: Option<u64>,
}

pub trait SkinListing: Send + Sync {
    /// The skins `query` asks for, page `page` (from 1).
    fn list(&self, query: &ListingQuery, page: u32) -> BoxFuture<'_, Result<ListingPage, String>>;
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

/// GameBanana's category of Brawl's stages (ppo-stages), each game's in one below it.
pub const STAGES: u64 = 6540;
/// Those below it with stages to play on.
const BELOW_STAGES: [u64; 6] = [6582, 6583, 12251, 12497, 12498, 12499];
/// The others: the results screen, the Subspace Emissary's, the Wi-Fi waiting room.
const NO_STAGES: [u64; 3] = [6584, 6585, 6586];

/// The category an entry is in.
fn gamebanana_in(record: &Value) -> Option<u64> {
    record.pointer("/_aSubCategory/_sProfileUrl")?.as_str()?.rsplit('/').next()?.parse().ok()
}

/// The fighter (gmCharacterKind) whose category it is.
fn gamebanana_kind(category: u64) -> Option<u8> {
    FIGHTERS.iter().find(|f| gamebanana_category(u32::from(f.cosmetic)) == Some(category)).map(|f| f.kind)
}

const API: &str = "https://gamebanana.com/apiv11";
/// (The most GameBanana gives.)
pub const PER_PAGE: u32 = 50;
/// A file larger than this is not downloaded (a costume pack is a few MB).
pub const MAX_DOWNLOAD: u64 = 64 * 1024 * 1024;

/// What GameBanana is called in items, keys and events.
pub const GAMEBANANA: &str = "gamebanana";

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
            let category = gamebanana_in(r).unwrap_or(0);
            let thumb = images.first().and_then(|i| url(i, &["_sFile530", "_sFile220", "_sFile"]));
            let shots = images
                .iter()
                .filter_map(|i| Some(ListingShot { small: url(i, &["_sFile220", "_sFile100", "_sFile"])?, full: url(i, &["_sFile"])? }))
                .take(MAX_SHOTS)
                .collect();
            Some(ListingItem {
                source: GAMEBANANA,
                id: id.to_string(),
                name: str_of(r, "_sName"),
                author: r.pointer("/_aSubmitter/_sName").and_then(Value::as_str).unwrap_or_default().to_owned(),
                kind: gamebanana_kind(category),
                category,
                stage: category == STAGES || BELOW_STAGES.contains(&category),
                thumb,
                shots,
                page: format!("https://gamebanana.com/mods/{id}"),
                downloads: num_of(r, "_nDownloadCount"),
                likes: num_of(r, "_nLikeCount"),
                views: num_of(r, "_nViewCount"),
                added: num_of(r, "_tsDateAdded"),
                refreshed: num_of(r, "_tsDateUpdated").max(num_of(r, "_tsDateAdded")),
                mature: r.get("_sInitialVisibility").and_then(Value::as_str).is_some_and(|v| v != "show"),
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

/// The address of a page of `Mod/Index`.
fn index_url(query: &ListingQuery, sort: ListingSort, page: u32) -> Result<String, String> {
    let category = match (query.section, query.fighter) {
        (Some(section), _) => section,
        (None, Some(f)) => gamebanana_category(f).ok_or("No skins of this fighter")?,
        (None, None) => GAMEBANANA_COSTUMES,
    };
    let search = query.search.trim();
    let named = if search.is_empty() {
        String::new()
    } else {
        // (A comma would end the word: GameBanana takes "contains,<word>".)
        format!("&_aFilters%5BGeneric_Name%5D=contains%2C{}", ppo_mod_pack::sources::url_part(&search.replace(',', " ")))
    };
    let featured = if query.featured { "&_aFilters%5BGeneric_WasFeatured%5D=true" } else { "" };
    Ok(format!(
        "{API}/Mod/Index?_nPage={}&_nPerpage={PER_PAGE}&_aFilters%5BGeneric_Category%5D={category}{named}{featured}&_sSort={}",
        page.max(1),
        sort.gamebanana()
    ))
}

async fn index_page(query: &ListingQuery, sort: ListingSort, page: u32) -> Result<ListingPage, String> {
    let json = get_json(&index_url(query, sort, page)?, 4 * 1024 * 1024).await?;
    let mut page = parse_gamebanana_index(&json);
    match query.section {
        Some(_) => page.items.retain(|i| !NO_STAGES.contains(&i.category)),
        None if query.fighter.is_none() => page.items.retain(|i| i.kind.is_some()),
        None => {}
    }
    Ok(page)
}

/// The address of `properties` of a mod, as they are this minute: GameBanana keeps an answer for ten, and would go on
/// naming a file its author has replaced, which can't be downloaded any more (bug report #1125).
fn mod_url(id: &str, properties: &str) -> String {
    let minute = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs() / 60);
    format!("{API}/Mod/{id}?_csvProperties={properties}&_={minute}")
}

/// How many pages are asked for at once.
const PAGES_AT_ONCE: u32 = 4;

/// Every entry added since `since`, sorted here: GameBanana has no such filter, so the newest pages are read
/// until one is older (a year of every fighter's is five).
async fn list_since(query: &ListingQuery, since: u64) -> Result<ListingPage, String> {
    let mut items: Vec<ListingItem> = Vec::new();
    let mut next = 1;
    loop {
        // (The first page is most often enough.)
        let count = if next == 1 { 1 } else { PAGES_AT_ONCE };
        let pages = futures::future::try_join_all((next..next + count).map(|p| index_page(query, ListingSort::New, p))).await?;
        next += count;
        let more = pages.iter().all(|p| p.more && p.items.last().is_none_or(|i| i.added >= since));
        items.extend(pages.into_iter().flat_map(|p| p.items).filter(|i| i.added >= since));
        if !more {
            break;
        }
    }
    let mut had = std::collections::HashSet::new();
    items.retain(|i| had.insert(i.id.clone()));
    if query.sort == ListingSort::Popular {
        let ids: Vec<u64> = items.iter().filter_map(|i| i.id.parse().ok()).collect();
        let downloads = gamebanana_downloads(&ids).await?;
        for i in &mut items {
            i.downloads = i.id.parse().ok().and_then(|id: u64| downloads.get(&id).copied()).unwrap_or(0);
        }
    }
    query.sort.sort(&mut items);
    Ok(ListingPage { items, more: false, checked: false })
}

fn parse_downloads(json: &Value) -> HashMap<u64, u64> {
    json.as_array().into_iter().flatten().filter_map(|r| Some((r.get("_idRow")?.as_u64()?, r.get("_nDownloadCount")?.as_u64()?))).collect()
}

/// How often each of these mods was downloaded, which the list itself no longer says.
pub async fn gamebanana_downloads(ids: &[u64]) -> Result<HashMap<u64, u64>, String> {
    let asked = ids.chunks(PER_PAGE as usize).map(|ids| async move {
        let ids: Vec<String> = ids.iter().map(u64::to_string).collect();
        let json = get_json(&format!("{API}/Mod/Multi?_csvRowIds={}&_csvProperties=_idRow,_nDownloadCount", ids.join(",")), 1024 * 1024).await?;
        Ok::<_, String>(parse_downloads(&json))
    });
    Ok(futures::future::try_join_all(asked).await?.into_iter().flatten().collect())
}

impl SkinListing for Gamebanana {
    fn list(&self, query: &ListingQuery, page: u32) -> BoxFuture<'_, Result<ListingPage, String>> {
        let query = query.clone();
        Box::pin(async move {
            match query.since {
                Some(since) => list_since(&query, since).await,
                None => index_page(&query, query.sort, page).await,
            }
        })
    }

    fn files(&self, id: &str) -> BoxFuture<'_, Result<Vec<ListingFile>, String>> {
        let id = id.to_owned();
        Box::pin(async move {
            let json = get_json(&mod_url(&id, "_aFiles"), 1024 * 1024).await?;
            Ok(parse_gamebanana_files(&json))
        })
    }

    fn download(&self, file: &ListingFile, max: u64, on_bytes: Option<OnBytes>) -> BoxFuture<'_, Result<Fetched, String>> {
        let url = file.url.clone();
        Box::pin(async move {
            if !url.starts_with("https://gamebanana.com/dl/") {
                return Err("Not a GameBanana file".into());
            }
            get_file(&url, max, on_bytes.as_ref()).await
        })
    }

    fn page(&self, id: &str) -> String {
        format!("https://gamebanana.com/mods/{id}")
    }

    fn source_of(&self, id: &str, file: &ListingFile) -> crate::library::SkinSource {
        crate::library::SkinSource::Gamebanana { mod_id: id.parse().unwrap_or(0), file_id: file.id, page: self.page(id) }
    }
}

/// A plain text as [`AboutMod`]'s descriptions are, HTML.
pub(crate) fn html_of(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>")
}

/// A file name the launcher can read.
pub fn readable_name(name: &str) -> bool {
    let low = name.to_lowercase();
    [".zip", ".rar", ".7z", ".pac", ".pcs", ".dat"].iter().any(|e| low.ends_with(e))
}

/// The largest file that only says where the mod's own are (142 to 2,733 bytes were seen; a costume is far larger).
const MAX_NOTE: u64 = 4096;

/// Whether the mod is on another site, and its files here are only there because GameBanana wants one
/// ("use_the_alt_download.7z", a text). Whole builds of several GB do it.
fn is_elsewhere(json: &Value, files: &[ListingFile]) -> bool {
    let others = json.get("_aAlternateFileSources").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
    others && files.iter().all(|f| f.size < MAX_NOTE)
}

/// GameBanana's mod: its name, submitter and files (`Mod/<id>`).
pub async fn gamebanana_mod(id: u64) -> Result<(String, String, Vec<ListingFile>), String> {
    let json = get_json(&mod_url(&id.to_string(), "_sName,_aSubmitter,_aFiles,_aAlternateFileSources"), 1024 * 1024).await?;
    if is_elsewhere(&json, &parse_gamebanana_files(&json)) {
        return Err("This link only opens in a browser.".into());
    }
    let author = json.pointer("/_aSubmitter/_sName").and_then(Value::as_str).unwrap_or_default().to_owned();
    Ok((str_of(&json, "_sName"), author, parse_gamebanana_files(&json)))
}

/// What a mod's own page says of it, that the list doesn't.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AboutMod {
    /// The page of who made it.
    pub author_page: Option<String>,
    /// What they wrote about it, as GameBanana has it: HTML (the page shows its text only).
    pub description: String,
    /// Everyone it credits, in its author's own groups ("Key Authors", "Original Authors").
    pub credits: Vec<CreditGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CreditGroup {
    pub name: String,
    pub people: Vec<CreditedPerson>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CreditedPerson {
    pub name: String,
    /// What they did, in the author's words ("" when it doesn't say).
    pub role: String,
    /// Their page on GameBanana. (Many have none; a link to another site stays on the mod's own page, as those of its
    /// description do.)
    pub page: Option<String>,
}

/// `_aCredits`: `{ "Key Authors": [[name, role, member id, link], ...], ... }`. The id is a number or its text, 0 for
/// someone who is no member; the link may be missing.
fn parse_credits(json: &Value) -> Vec<CreditGroup> {
    let text = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or_default().trim().replace("&amp;", "&");
    let person = |p: &Value| {
        let name = text(p.get(0));
        let member = p.get(2).and_then(|id| id.as_u64().or_else(|| id.as_str()?.parse().ok())).filter(|id| *id > 0);
        let link = p.get(3).and_then(Value::as_str).filter(|l| l.starts_with("https://gamebanana.com/"));
        let page = member.map(member_page).or_else(|| link.map(str::to_owned));
        (!name.is_empty()).then(|| CreditedPerson { name, role: text(p.get(1)), page })
    };
    let groups = json.get("_aCredits").and_then(Value::as_object).into_iter().flatten();
    groups
        .map(|(name, people)| CreditGroup {
            name: text(Some(&Value::from(name.as_str()))),
            people: people.as_array().into_iter().flatten().filter_map(person).collect(),
        })
        .filter(|g| !g.people.is_empty())
        .collect()
}

fn member_page(id: u64) -> String {
    format!("https://gamebanana.com/members/{id}")
}

fn parse_about(json: &Value) -> AboutMod {
    let member = json.pointer("/_aSubmitter/_idRow").and_then(Value::as_u64);
    AboutMod { author_page: member.map(member_page), description: str_of(json, "_sText"), credits: parse_credits(json) }
}

/// What GameBanana says of its mod `id`.
pub async fn gamebanana_about(id: u64) -> Result<AboutMod, String> {
    let json = get_json(&format!("{API}/Mod/{id}?_csvProperties=_aSubmitter,_sText,_aCredits"), 1024 * 1024).await?;
    Ok(parse_about(&json))
}

/// GameBanana's Super Smash Bros. Brawl.
const BRAWL: u64 = 5678;

/// GameBanana's answer to `Mod/<id>/ProfilePage` as an entry of the list; none unless it is a mod of Brawl's that
/// everyone can see.
fn parse_profile(mut json: Value) -> Option<ListingItem> {
    let hidden = ["_bIsTrashed", "_bIsWithheld", "_bIsPrivate"].iter().any(|k| json.get(*k).and_then(Value::as_bool) == Some(true));
    if hidden || json.pointer("/_aGame/_idRow").and_then(Value::as_u64) != Some(BRAWL) {
        return None;
    }
    // (The list's records say these two their own way.)
    json["_aSubCategory"] = json["_aCategory"].take();
    json["_sModelName"] = "Mod".into();
    parse_gamebanana_index(&serde_json::json!({ "_aRecords": [json] })).items.pop()
}

/// GameBanana's mod `id` as the list has it.
pub async fn gamebanana_item(id: u64) -> Result<ListingItem, String> {
    let json = get_json(&format!("{API}/Mod/{id}/ProfilePage"), 4 * 1024 * 1024).await?;
    parse_profile(json).ok_or_else(|| "The file is gone from its host.".into())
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
        }
    }

    #[test]
    fn reads_an_index() {
        let json = json!({
            "_aMetadata": { "_nRecordCount": 120, "_bIsComplete": false, "_nPerpage": 30 },
            "_aRecords": [
                { "_idRow": 247084, "_sModelName": "Mod", "_sName": "Metal Mario", "_tsDateAdded": 100,
                  "_tsDateModified": 200, "_tsDateUpdated": 150, "_nLikeCount": 7, "_nViewCount": 80, "_nDownloadCount": 900,
                  "_sInitialVisibility": "warn",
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
        assert_eq!((m.downloads, m.likes, m.views, m.added, m.refreshed, m.updated, m.mature), (900, 7, 80, 100, 150, 200, true));
        assert!(!page.items[1].mature);
        assert_eq!(page.items[1].thumb, None, "pictures only from GameBanana's own image host");
    }

    #[test]
    fn asks_gamebanana_for_the_sort_and_filters() {
        let query = ListingQuery { fighter: Some(17), search: " gold, red ".into(), featured: true, ..Default::default() };
        let url = index_url(&query, ListingSort::Liked, 2).unwrap();
        for part in ["_nPage=2&", "Generic_Category%5D=10156&", "Generic_Name%5D=contains%2Cgold", "Generic_WasFeatured%5D=true&", "_sSort=Generic_MostLiked"] {
            assert!(url.contains(part), "{part} in {url}");
        }
        let all = index_url(&ListingQuery::default(), ListingSort::default(), 1).unwrap();
        assert!(all.ends_with("Generic_Category%5D=10131&_sSort=Generic_MostDownloaded"), "{all}");
    }

    #[test]
    fn sorts_a_whole_list_as_the_site_does() {
        let item = |id: &str, name: &str, n: [u64; 5]| {
            let [downloads, likes, views, added, refreshed] = n;
            ListingItem { id: id.into(), name: name.into(), downloads, likes, views, added, refreshed, ..Default::default() }
        };
        let mut items = [item("a", "beta", [3, 1, 2, 1, 9]), item("b", "Alpha", [1, 3, 1, 3, 3]), item("c", "gamma", [2, 2, 3, 2, 2])];
        let by = [
            (ListingSort::Popular, "acb"),
            (ListingSort::Liked, "bca"),
            (ListingSort::Viewed, "cab"),
            (ListingSort::New, "bca"),
            (ListingSort::Updated, "abc"),
            (ListingSort::Name, "bac"),
        ];
        for (sort, order) in by {
            sort.sort(&mut items);
            assert_eq!(items.iter().map(|i| i.id.as_str()).collect::<String>(), order, "{sort:?}");
        }
    }

    #[test]
    fn reads_downloads() {
        let json = json!([{ "_idRow": 5, "_nDownloadCount": 70 }, { "_idRow": 6 }]);
        assert_eq!(parse_downloads(&json), HashMap::from([(5, 70)]));
        assert!(parse_downloads(&json!({ "_sErrorCode": "x" })).is_empty());
    }

    /// Against GameBanana itself: `cargo test -p ppo-skins the_site_answers -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "asks gamebanana.com"]
    async fn the_site_answers_every_sort_and_filter() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let year = now - 365 * 86400;
        let of = |sort, featured, since| ListingQuery { sort, featured, since, ..Default::default() };
        for sort in [ListingSort::Popular, ListingSort::Liked, ListingSort::Viewed, ListingSort::New, ListingSort::Updated, ListingSort::Name] {
            let (whole, recent) = futures::join!(Gamebanana.list(&of(sort, false, None), 1), async {
                let at = std::time::Instant::now();
                (Gamebanana.list(&of(sort, false, Some(year)), 1).await, at.elapsed())
            });
            let (whole, (recent, took)) = (whole.unwrap(), recent);
            let recent = recent.unwrap();
            println!("{sort:?}: {} of the whole list, {} of the year in {took:?}, first {:?}", whole.items.len(), recent.items.len(), recent.items[0].name);
            assert!(whole.more && !recent.more && recent.items.len() > 50);
            assert!(recent.items.iter().all(|i| i.added >= year));
            let key = |i: &ListingItem| match sort {
                ListingSort::Liked => i.likes,
                ListingSort::Viewed => i.views,
                ListingSort::New => i.added,
                ListingSort::Updated => i.refreshed,
                _ => 0,
            };
            assert!(whole.items.windows(2).all(|w| key(&w[0]) >= key(&w[1])), "{sort:?} is the site's order too");
        }
        let featured = Gamebanana.list(&of(ListingSort::Popular, true, None), 1).await.unwrap();
        assert!(!featured.items.is_empty() && !featured.more);
        let ids: Vec<u64> = featured.items.iter().map(|i| i.id.parse().unwrap()).collect();
        assert_eq!(gamebanana_downloads(&ids).await.unwrap().len(), ids.len());
    }

    #[test]
    fn reads_one_mods_page_as_the_list_has_it() {
        let page = json!({
            "_idRow": 247084, "_sName": "Metal Mario", "_nLikeCount": 7, "_nDownloadCount": 566,
            "_bIsPrivate": false, "_bIsTrashed": false, "_bIsWithheld": false,
            "_tsDateAdded": 100, "_tsDateModified": 200,
            "_aSubmitter": { "_sName": "SJS" }, "_aGame": { "_idRow": 5678 },
            "_aCategory": { "_sProfileUrl": "https://gamebanana.com/mods/cats/10133" },
            "_aPreviewMedia": { "_aImages": [
                { "_sBaseUrl": "https://images.gamebanana.com/img/ss/mods", "_sFile": "a.jpg", "_sFile530": "530-90_a.jpg" }] }
        });
        let with = |k: &str, v: Value| {
            let mut page = page.clone();
            page[k] = v;
            parse_profile(page)
        };
        let m = parse_profile(page.clone()).unwrap();
        assert_eq!((m.id.as_str(), m.name.as_str(), m.author.as_str(), m.kind), ("247084", "Metal Mario", "SJS", Some(0)));
        assert_eq!((m.downloads, m.likes, m.updated, m.shots.len()), (566, 7, 200, 1));
        assert_eq!(m.page, "https://gamebanana.com/mods/247084");
        // No fighter's category: still its page.
        assert_eq!(with("_aCategory", json!({})).unwrap().kind, None);
        // Another game's, taken down, or none at all.
        assert_eq!(with("_aGame", json!({ "_idRow": 5892 })), None);
        assert_eq!(with("_bIsTrashed", true.into()), None);
        assert_eq!(parse_profile(json!({ "_sErrorCode": "NO_SUCH_RECORD" })), None);
    }

    /// Against GameBanana itself: `cargo test -p ppo-skins the_site_has_one_mod -- --ignored`.
    #[tokio::test]
    #[ignore = "asks gamebanana.com"]
    async fn the_site_has_one_mod() {
        let (mario, none) = futures::join!(gamebanana_item(247084), gamebanana_item(999999999));
        let mario = mario.unwrap();
        assert_eq!((mario.name.as_str(), mario.kind), ("Metal Mario", Some(0)));
        assert!(mario.downloads > 0 && !mario.shots.is_empty());
        assert!(none.is_err());
    }

    /// Against GameBanana itself: `cargo test -p ppo-skins the_site_has_files -- --ignored`.
    #[tokio::test]
    #[ignore = "asks gamebanana.com"]
    async fn the_site_has_files_and_a_page_for_a_replaced_one() {
        let (files, of_mod) = futures::join!(Gamebanana.files("764932"), gamebanana_mod(764932));
        let files = files.unwrap();
        assert!(files[0].readable && of_mod.unwrap().2 == files);
        // Its first version, which its author replaced.
        let old = ListingFile { id: 1958533, url: "https://gamebanana.com/dl/1958533".into(), ..files[0].clone() };
        assert_eq!(Gamebanana.download(&old, MAX_DOWNLOAD, None).await.err().as_deref(), Some("The file is gone from its host."));
    }

    #[test]
    fn reads_what_a_mod_says_of_itself() {
        let about = parse_about(&json!({ "_aSubmitter": { "_idRow": 1740524, "_sName": "SJS" }, "_sText": "Gold.<br>Shiny." }));
        assert_eq!(about.author_page.as_deref(), Some("https://gamebanana.com/members/1740524"));
        assert_eq!(about.description, "Gold.<br>Shiny.");
        assert_eq!(parse_about(&json!({})), AboutMod { author_page: None, description: String::new(), credits: vec![] });
    }

    #[test]
    fn reads_who_a_mod_credits() {
        let about = parse_about(&json!({ "_aCredits": {
            "Key Authors": [["MarioDox", "Recolors", 1397397, ""], ["Puzzled", "Texture template", "1585661"]],
            "Original Authors": [
                ["DrDean", "", 0, ""],
                ["Smash 3C Team", "", 0, "https://gamebanana.com/studios/35147"],
                ["Puyo&amp;SonicFAN", "", "", "https://elsewhere.example/puyo"],
                ["", "", 0, ""]
            ],
            "Nobody": []
        } }));
        let all: Vec<_> = about
            .credits
            .iter()
            .flat_map(|g| g.people.iter().map(|p| (g.name.as_str(), p.name.as_str(), p.role.as_str(), p.page.as_deref())))
            .collect();
        assert_eq!(
            all,
            [
                ("Key Authors", "MarioDox", "Recolors", Some("https://gamebanana.com/members/1397397")),
                ("Key Authors", "Puzzled", "Texture template", Some("https://gamebanana.com/members/1585661")),
                ("Original Authors", "DrDean", "", None),
                ("Original Authors", "Smash 3C Team", "", Some("https://gamebanana.com/studios/35147")),
                ("Original Authors", "Puyo&SonicFAN", "", None),
            ]
        );
        assert_eq!(about.credits.len(), 2, "a group with nobody in it is left out");
    }

    /// Against GameBanana itself: `cargo test -p ppo-skins the_site_has_credits -- --ignored`.
    #[tokio::test]
    #[ignore = "asks gamebanana.com"]
    async fn the_site_has_credits() {
        let credits = gamebanana_about(555254).await.unwrap().credits;
        assert_eq!(credits[0].name, "Key Authors");
        assert!(credits[0].people[0].page.is_some() && credits.len() > 1);
    }

    #[test]
    fn a_mod_whose_file_only_names_another_site_is_elsewhere() {
        let elsewhere = |size: u64, others: Value| {
            let json = json!({ "_aFiles": [{ "_idRow": 581041, "_sFile": "use_the_alt_download.7z", "_nFilesize": size }], "_aAlternateFileSources": others });
            is_elsewhere(&json, &parse_gamebanana_files(&json))
        };
        let mega = json!([{ "url": "https://mega.nz/folder/a#b", "description": "Mega Download" }]);
        assert!(elsewhere(290, mega.clone()));
        assert!(!elsewhere(5_691_684, mega));
        assert!(!elsewhere(290, json!([])));
        assert!(!elsewhere(290, Value::Null));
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
