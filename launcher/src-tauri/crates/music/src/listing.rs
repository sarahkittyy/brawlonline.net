//! Songs to install: GameBanana's Sound section of Super Smash Bros. Brawl (public API, no key). It has voices
//! and effects too; their root category tells them from music. About 200 songs, so the page gets them all at once.

use ppo_mod_pack::sources::{fetch_link, get, parse_source, SourceRef};
use serde::Serialize;
use serde_json::Value;

const API: &str = "https://gamebanana.com/apiv11";
const GAME: u32 = 5678;
const PAGES: u32 = 20;
/// The largest file taken (an archive is read in memory, mod_pack's limit).
const MAX_FILE: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: u64,
    pub name: String,
    pub author: String,
    pub page: String,
    /// An MP3 of it, to hear before installing.
    pub preview: Option<String>,
    pub likes: u64,
    /// Seconds since 1970.
    pub added: u64,
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().trim().to_owned()
}

fn number(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(Value::as_u64).unwrap_or(0)
}

fn parse_index(json: &Value) -> (Vec<Item>, bool) {
    let items = json.get("_aRecords").and_then(Value::as_array).into_iter().flatten().filter_map(|r| {
        if r.pointer("/_aRootCategory/_sName").and_then(Value::as_str) != Some("Music") {
            return None;
        }
        let id = r.get("_idRow")?.as_u64()?;
        let preview = r.pointer("/_aPreviewMedia/_aMetadata/_sAudioUrl").and_then(Value::as_str).filter(|u| is_preview(u));
        Some(Item {
            id,
            name: text(r, "_sName"),
            author: r.pointer("/_aSubmitter/_sName").and_then(Value::as_str).unwrap_or_default().to_owned(),
            page: format!("https://gamebanana.com/sounds/{id}"),
            preview: preview.map(str::to_owned),
            likes: number(r, "_nLikeCount"),
            added: number(r, "_tsDateAdded"),
        })
    });
    (items.collect(), json.pointer("/_aMetadata/_bIsComplete").and_then(Value::as_bool).unwrap_or(true))
}

pub fn is_preview(url: &str) -> bool {
    url.starts_with("https://files.gamebanana.com/")
}

async fn json(url: &str) -> Result<Value, String> {
    serde_json::from_slice(&get(url, 4 * 1024 * 1024).await?.bytes).map_err(|e| e.to_string())
}

/// Every song, the newest first.
pub async fn all() -> Result<Vec<Item>, String> {
    let mut out: Vec<Item> = Vec::new();
    for page in 1..=PAGES {
        let (items, done) = parse_index(&json(&format!("{API}/Sound/Index?_nPerpage=50&_aFilters%5BGeneric_Game%5D={GAME}&_nPage={page}")).await?);
        for i in items {
            if !out.iter().any(|o| o.id == i.id) {
                out.push(i);
            }
        }
        if done {
            break;
        }
    }
    out.sort_by_key(|i| std::cmp::Reverse(i.added));
    Ok(out)
}

pub struct Got {
    pub bytes: Vec<u8>,
    pub file: String,
    pub from: crate::library::Source,
}

fn readable(name: &str) -> bool {
    let low = name.to_lowercase();
    crate::library::is_song(name) || [".zip", ".rar", ".7z"].iter().any(|e| low.ends_with(e))
}

/// A sound's file, with its name and author.
pub async fn sound(id: u64) -> Result<Got, String> {
    let j = json(&format!("{API}/Sound/{id}?_csvProperties=_sName,_aSubmitter,_aFiles")).await?;
    let files = j.get("_aFiles").and_then(Value::as_array).cloned().unwrap_or_default();
    let file = files.iter().find(|f| readable(&text(f, "_sFile"))).ok_or("This link only opens in a browser.")?;
    if number(file, "_nFilesize") > MAX_FILE {
        return Err("The file is too large.".into());
    }
    let got = get(&format!("https://gamebanana.com/dl/{}", number(file, "_idRow")), MAX_FILE).await?;
    let author = j.pointer("/_aSubmitter/_sName").and_then(Value::as_str).unwrap_or_default().to_owned();
    let from = crate::library::Source { name: text(&j, "_sName"), author, page: format!("https://gamebanana.com/sounds/{id}") };
    Ok(Got { bytes: got.bytes, file: text(file, "_sFile"), from })
}

/// GameBanana's id of the sound a link is of.
fn sound_id(url: &str) -> Option<u64> {
    url.split_once("gamebanana.com/sounds/")?.1.split(['/', '?', '#']).next()?.parse().ok()
}

/// Whether a link is a sound's page, or a song itself.
pub fn is_song_link(url: &str) -> bool {
    sound_id(url).is_some() || crate::library::is_song(url.split(['?', '#']).next().unwrap_or_default())
}

/// The song (or archive of songs) a pasted link stands for.
pub async fn link(url: &str) -> Result<Got, String> {
    let url = url.trim();
    if let Some(id) = sound_id(url) {
        return sound(id).await;
    }
    match parse_source(url) {
        Some(SourceRef::Url { url }) => {
            // (A link to a song itself: the resolver knows only mods' files.)
            let path = url.split(['?', '#']).next().unwrap_or_default();
            let got = if url.starts_with("https://") && crate::library::is_song(path) { get(&url, MAX_FILE).await? } else { fetch_link(&url).await? };
            Ok(Got { bytes: got.bytes, file: got.name, from: Default::default() })
        }
        _ => Err("This link only opens in a browser.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_songs_of_an_index() {
        let json = serde_json::json!({ "_aMetadata": { "_bIsComplete": false }, "_aRecords": [
            { "_idRow": 96261, "_sName": "Junior Street ", "_tsDateAdded": 5, "_nLikeCount": 3, "_aSubmitter": { "_sName": "Someone" },
              "_aRootCategory": { "_sName": "Music" }, "_aPreviewMedia": { "_aMetadata": { "_sAudioUrl": "https://files.gamebanana.com/preview/sounds/a.mp3" } } },
            { "_idRow": 2, "_sName": "Voice", "_aRootCategory": { "_sName": "Characters" } },
            { "_idRow": 3, "_sName": "No preview", "_aRootCategory": { "_sName": "Music" }, "_aPreviewMedia": { "_aMetadata": { "_sAudioUrl": "https://elsewhere.net/a.mp3" } } },
        ] });
        let (items, done) = parse_index(&json);
        assert!(!done && items.len() == 2);
        assert_eq!((items[0].id, items[0].name.as_str(), items[0].author.as_str(), items[0].likes), (96261, "Junior Street", "Someone", 3));
        assert!(items[0].preview.is_some() && items[1].preview.is_none());
        assert!(is_song_link("https://gamebanana.com/sounds/96261?x") && is_song_link("https://a.net/b.MP3?dl=1"));
        assert!(!is_song_link("https://gamebanana.com/mods/96261") && !is_song_link("https://a.net/b.zip"));
        assert!(readable("a.7z") && readable("b.BRSTM") && !readable("c.exe"));
    }
}
