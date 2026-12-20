//! Where the Skins page's Install list comes from (docs/design/skins-library.md §3): GameBanana's
//! public API (apiv11, no key), Super Smash Bros. Brawl's Skins > Costumes section, one category a
//! fighter. A source is a [`SkinListing`]; another can be added beside it.

use futures::future::BoxFuture;
use ppo_common::node_fetch::NodeFetch;
use serde::Serialize;
use serde_json::Value;

/// One entry of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListingItem {
    /// The source's id of it (GameBanana's mod id).
    pub id: u64,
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListingPage {
    pub items: Vec<ListingItem>,
    /// There are more pages.
    pub more: bool,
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
    /// A .zip the launcher reads (others, .rar and .7z, it can't yet).
    pub readable: bool,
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
    fn files(&self, id: u64) -> BoxFuture<'_, Result<Vec<ListingFile>, String>>;
    /// A file's bytes (at most `max`).
    fn download(&self, file: &ListingFile, max: u64) -> BoxFuture<'_, Result<Vec<u8>, String>>;
    /// The page an entry's skins credit (`SkinSource::Gamebanana`'s `page`).
    fn page(&self, id: u64) -> String;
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
pub const PER_PAGE: u32 = 30;
/// A file larger than this is not downloaded (a costume pack is a few MB).
pub const MAX_DOWNLOAD: u64 = 64 * 1024 * 1024;

/// GameBanana's apiv11.
pub struct Gamebanana;

async fn get(url: &str, max: u64) -> Result<Vec<u8>, String> {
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
                id,
                name: str_of(r, "_sName"),
                author: r.pointer("/_aSubmitter/_sName").and_then(Value::as_str).unwrap_or_default().to_owned(),
                thumb,
                page: format!("https://gamebanana.com/mods/{id}"),
                downloads: num_of(r, "_nDownloadCount"),
                likes: num_of(r, "_nLikeCount"),
                updated: num_of(r, "_tsDateModified").max(num_of(r, "_tsDateAdded")),
            })
        })
        .collect();
    let more = !json.pointer("/_aMetadata/_bIsComplete").and_then(Value::as_bool).unwrap_or(true);
    ListingPage { items, more }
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
                readable: name.to_lowercase().ends_with(".zip"),
                name,
                size: num_of(f, "_nFilesize"),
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

    fn files(&self, id: u64) -> BoxFuture<'_, Result<Vec<ListingFile>, String>> {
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

    fn page(&self, id: u64) -> String {
        format!("https://gamebanana.com/mods/{id}")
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
        }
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
        assert_eq!((m.id, m.name.as_str(), m.author.as_str()), (247084, "Metal Mario", "someone"));
        assert_eq!(m.thumb.as_deref(), Some("https://images.gamebanana.com/img/ss/mods/220-90_a.jpg"));
        assert_eq!((m.downloads, m.likes, m.updated), (900, 7, 200));
        assert_eq!(page.items[1].thumb, None, "pictures only from GameBanana's own image host");
    }

    #[test]
    fn reads_files() {
        let json = json!({ "_aFiles": [
            { "_idRow": 489230, "_sFile": "metal_mario.zip", "_nFilesize": 1234 },
            { "_idRow": 2, "_sFile": "pack.7z", "_nFilesize": 5 }
        ]});
        let files = parse_gamebanana_files(&json);
        assert_eq!(files[0].url, "https://gamebanana.com/dl/489230");
        assert!(files[0].readable && !files[1].readable);
    }
}
