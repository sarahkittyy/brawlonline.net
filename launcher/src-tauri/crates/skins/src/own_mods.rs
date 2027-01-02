//! The mods on our own server (docs/design/own-mods.md), which the Skins page's Install list has before GameBanana's: an
//! admin put each of them there. The server gives all of them at once (`GET /v1/mods`); sorting and filtering is done
//! here. Their ids are `bo<number>`, so that an id alone says which site's it is.

use crate::checked::{CheckedMod, Standing};
use crate::fighters::{by_cosmetic, by_kind};
use crate::library::{sha256_hex, SkinSource};
use crate::listing::{html_of, readable_name, AboutMod, CreditGroup, CreditedPerson, ListingFile, ListingItem, ListingPage, ListingQuery, ListingShot, SkinListing, GAMEBANANA};
use crate::nucleus::{nucleus_id, NUCLEUS};
use futures::future::BoxFuture;
use ppo_core::Scope;
use ppo_mod_pack::sources::{get_file, url_part, Fetched, OnBytes};
use serde::Deserialize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LOG: Scope = Scope::new("skins/own-mods");

/// What our server is called in items, keys and events.
pub const BRAWL_ONLINE: &str = "brawlonline";
/// How long the list is good for.
const REFRESH: Duration = Duration::from_secs(60);
const MAX_LIST: u64 = 8 << 20;

/// The number of one of our mods (`bo12`); none for another site's id.
pub fn own_id(id: &str) -> Option<i64> {
    id.strip_prefix("bo")?.parse().ok().filter(|n| *n > 0)
}

/// Which source the entry `id` is from.
pub fn source_of_id(id: &str) -> &'static str {
    if own_id(id).is_some() {
        BRAWL_ONLINE
    } else if nucleus_id(id).is_some() {
        NUCLEUS
    } else {
        GAMEBANANA
    }
}

/// A mod as the server has it (accounts' own_mods.rs).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnMod {
    id: i64,
    fighter: u32,
    name: String,
    author: String,
    author_page: String,
    description: String,
    credits: String,
    nsfw: bool,
    unverified: bool,
    costumes: u32,
    online: u32,
    offline: u32,
    file: String,
    file_name: String,
    file_bytes: u64,
    pictures: Vec<String>,
    downloads: u64,
    added_at: u64,
    refreshed_at: u64,
    updated_at: u64,
}

#[derive(Deserialize)]
struct Mods {
    mods: Vec<OwnMod>,
}

#[derive(Default)]
struct Held {
    mods: Arc<Vec<OwnMod>>,
    asked: Option<Instant>,
}

pub struct OwnMods {
    /// The accounts API's address.
    api: String,
    held: Mutex<Held>,
    asking: tokio::sync::Mutex<()>,
}

impl OwnMods {
    pub fn new(api: &str) -> OwnMods {
        OwnMods { api: api.trim_end_matches('/').to_owned(), held: Mutex::default(), asking: tokio::sync::Mutex::default() }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// All of them: as they were a minute ago at most, or now. While the server doesn't answer, as they were.
    async fn all(&self, now: bool) -> Arc<Vec<OwnMod>> {
        let _turn = self.asking.lock().await;
        if !now && self.held().asked.is_some_and(|at| at.elapsed() < REFRESH) {
            return self.held().mods.clone();
        }
        let url = format!("{}/v1/mods", self.api);
        let got = tokio::time::timeout(Duration::from_secs(8), crate::listing::get(&url, MAX_LIST)).await;
        let got = match got {
            Ok(Ok(json)) => serde_json::from_slice::<Mods>(&json).map_err(|e| e.to_string()),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("no answer".into()),
        };
        let mut held = self.held();
        held.asked = Some(Instant::now());
        match got {
            Ok(m) => held.mods = Arc::new(m.mods),
            Err(e) => LOG.warn(format!("{url}: {e}")),
        }
        held.mods.clone()
    }

    /// The mod with this id, as the server has it now.
    async fn one(&self, id: &str) -> Result<OwnMod, String> {
        let n = own_id(id).ok_or("Not one of our mods")?;
        self.all(true).await.iter().find(|m| m.id == n).cloned().ok_or_else(|| "The file is gone from its host.".into())
    }

    fn item(&self, m: &OwnMod) -> ListingItem {
        let shots: Vec<ListingShot> = m
            .pictures
            .iter()
            .map(|p| format!("{}/v1/mods/pictures/{}", self.api, url_part(p)))
            .map(|url| ListingShot { small: url.clone(), full: url })
            .collect();
        ListingItem {
            source: BRAWL_ONLINE,
            id: format!("bo{}", m.id),
            name: m.name.clone(),
            author: m.author.clone(),
            kind: by_kind(m.fighter).map(|f| f.kind),
            thumb: shots.first().map(|s| s.full.clone()),
            shots,
            downloads: m.downloads,
            added: m.added_at,
            refreshed: m.refreshed_at,
            updated: m.updated_at,
            mature: m.nsfw,
            checked: m.standing(),
            ..Default::default()
        }
    }

    /// Those `query` asks for, in its order. (Nobody likes them or counts their views: by downloads then. All of them are
    /// featured.)
    pub async fn matching(&self, query: &ListingQuery) -> Vec<ListingItem> {
        let wanted = query.search.trim().to_lowercase();
        let has = |s: &str| s.to_lowercase().contains(&wanted);
        let kind = query.fighter.map(|f| by_cosmetic(f).map(|f| u32::from(f.kind)));
        let all = self.all(false).await;
        let mut items: Vec<ListingItem> = all
            .iter()
            .filter(|m| kind.is_none_or(|k| k == Some(m.fighter)))
            .filter(|m| wanted.is_empty() || has(&m.name) || has(&m.author))
            .filter(|m| query.since.is_none_or(|s| m.added_at >= s))
            .map(|m| self.item(m))
            .collect();
        crate::listing::ListingSort::Popular.sort(&mut items);
        query.sort.sort(&mut items);
        items
    }

    pub async fn listing_item(&self, id: &str) -> Result<ListingItem, String> {
        Ok(self.item(&self.one(id).await?))
    }

    pub async fn about(&self, id: &str) -> Result<AboutMod, String> {
        let n = own_id(id).ok_or("Not one of our mods")?;
        let all = self.all(false).await;
        Ok(all.iter().find(|m| m.id == n).ok_or("The file is gone from its host.")?.about())
    }
}

impl OwnMod {
    fn standing(&self) -> Option<Standing> {
        let found = CheckedMod { costumes: self.costumes, online: self.online, offline: self.offline, ..Default::default() };
        (!self.unverified).then(|| found.standing())
    }

    /// The description as a page has GameBanana's: HTML. The credits: one a line, "name" or "name: what they did".
    fn about(&self) -> AboutMod {
        let person = |line: &str| {
            let (name, role) = line.split_once(": ").unwrap_or((line, ""));
            CreditedPerson { name: name.trim().into(), role: role.trim().into(), page: None }
        };
        let people: Vec<CreditedPerson> = self.credits.lines().map(str::trim).filter(|l| !l.is_empty()).map(person).collect();
        AboutMod {
            author_page: Some(self.author_page.clone()).filter(|p| p.starts_with("https://")),
            description: html_of(&self.description),
            credits: if people.is_empty() { vec![] } else { vec![CreditGroup { name: String::new(), people }] },
        }
    }
}

impl SkinListing for OwnMods {
    fn list(&self, query: &ListingQuery, _page: u32) -> BoxFuture<'_, Result<ListingPage, String>> {
        let query = query.clone();
        Box::pin(async move { Ok(ListingPage { items: self.matching(&query).await, more: false, checked: true }) })
    }

    fn files(&self, id: &str) -> BoxFuture<'_, Result<Vec<ListingFile>, String>> {
        let id = id.to_owned();
        Box::pin(async move {
            let m = self.one(&id).await?;
            // (What was found in it before holds while it is the same file of the same name: looked.rs keeps both.)
            let same = sha256_hex(format!("{}\n{}\n{}", m.file, m.name, m.author).as_bytes());
            Ok(vec![ListingFile {
                id: u64::from_str_radix(&same[..12], 16).unwrap_or(0),
                readable: readable_name(&m.file_name),
                size: m.file_bytes,
                url: format!("{}/v1/mods/{}/{}", self.api, m.id, url_part(&m.file_name)),
                name: m.file_name,
                md5: String::new(),
            }])
        })
    }

    fn download(&self, file: &ListingFile, max: u64, on_bytes: Option<OnBytes>) -> BoxFuture<'_, Result<Fetched, String>> {
        let url = file.url.clone();
        Box::pin(async move { get_file(&url, max, on_bytes.as_ref()).await })
    }

    fn page(&self, _id: &str) -> String {
        String::new()
    }

    /// Its link, which any launcher installs from (a profile someone shares has it).
    fn source_of(&self, _id: &str, file: &ListingFile) -> SkinSource {
        SkinSource::Url { url: file.url.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listing::ListingSort;

    fn own(id: i64, name: &str, fighter: u32, downloads: u64) -> OwnMod {
        serde_json::from_value(serde_json::json!({
            "id": id, "fighter": fighter, "name": name, "author": "sarah", "authorPage": "", "description": "", "credits": "",
            "nsfw": false, "hidden": false, "unverified": false, "costumes": 2, "online": 2, "offline": 0, "file": "f.zip",
            "fileName": "Gold Mario #1.zip", "fileBytes": 5, "pictures": ["p.png"], "downloads": downloads,
            "addedAt": 100 * id, "refreshedAt": 100 * id, "updatedAt": 100 * id
        }))
        .unwrap()
    }

    fn with(mods: Vec<OwnMod>) -> OwnMods {
        let own = OwnMods::new("http://127.0.0.1:9/");
        *own.held() = Held { mods: Arc::new(mods), asked: Some(Instant::now()) };
        own
    }

    #[test]
    fn an_id_says_whose_it_is() {
        assert_eq!(own_id("bo12"), Some(12));
        for id in ["12", "bo", "bo0", "bo-1", "box"] {
            assert_eq!((own_id(id), source_of_id(id)), (None, GAMEBANANA), "{id}");
        }
        assert_eq!(source_of_id("bo12"), BRAWL_ONLINE);
    }

    #[tokio::test]
    async fn the_list_is_filtered_and_sorted_here() {
        let own = with(vec![own(1, "Gold Mario", 0, 5), own(2, "Alucard", 0x13, 9), own(3, "Metal Mario", 0, 7)]);
        let ids = |q: ListingQuery| {
            let own = &own;
            async move { own.matching(&q).await.iter().map(|i| i.id.clone()).collect::<Vec<_>>().join(" ") }
        };
        assert_eq!(ids(ListingQuery::default()).await, "bo2 bo3 bo1");
        assert_eq!(ids(ListingQuery { sort: ListingSort::Liked, ..Default::default() }).await, "bo2 bo3 bo1", "by downloads");
        assert_eq!(ids(ListingQuery { sort: ListingSort::New, ..Default::default() }).await, "bo3 bo2 bo1");
        assert_eq!(ids(ListingQuery { fighter: Some(0), sort: ListingSort::Name, ..Default::default() }).await, "bo1 bo3");
        assert_eq!(ids(ListingQuery { search: " mario".into(), featured: true, ..Default::default() }).await, "bo3 bo1");
        assert_eq!(ids(ListingQuery { since: Some(200), ..Default::default() }).await, "bo2 bo3");
        // A fighter of no Masquerade id here has none.
        assert_eq!(ids(ListingQuery { fighter: Some(999), ..Default::default() }).await, "");
    }

    #[test]
    fn an_entry_says_what_the_check_found_unless_an_admin_took_it_off() {
        let own_mods = with(vec![]);
        let mut m = own(4, "Gold", 0, 1);
        let item = own_mods.item(&m);
        assert_eq!((item.source, item.checked, item.kind), (BRAWL_ONLINE, Some(Standing::Verified), Some(0)));
        assert_eq!(item.thumb.as_deref(), Some("http://127.0.0.1:9/v1/mods/pictures/p.png"));
        m.unverified = true;
        m.nsfw = true;
        let item = own_mods.item(&m);
        assert_eq!((item.checked, item.mature), (None, true));
    }

    #[test]
    fn the_description_is_text_and_the_credits_are_lines() {
        let mut m = own(4, "Gold", 0, 1);
        m.description = "A <b>\nB & C".into();
        m.credits = "MarioDox: Recolors\n\n DrDean ".into();
        m.author_page = "javascript:x".into();
        let about = m.about();
        assert_eq!(about.description, "A &lt;b&gt;<br>B &amp; C");
        let people: Vec<_> = about.credits[0].people.iter().map(|p| (p.name.as_str(), p.role.as_str())).collect();
        assert_eq!(people, [("MarioDox", "Recolors"), ("DrDean", "")]);
        assert_eq!(about.author_page, None);
    }
}
