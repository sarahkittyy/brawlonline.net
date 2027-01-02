//! SSBM Nucleus (ssbmnucleus.net), where Melee's skins are: its public API, which is there for apps to list its mods and
//! to install them. They are made into Project+'s on the player's computer (melee/), so what one of them becomes has
//! Project+'s own skeleton and plays online. Nothing of theirs is kept anywhere else, each install counts as a download
//! there, and the page names who made it and links its page.
//!
//! Its ids are `nu<number>` here, so that an id alone says which site's it is.

use crate::checked::Standing;
use crate::fighters::{by_cosmetic, FIGHTERS};
use crate::library::{sha256_hex, SkinSource};
use crate::library_setup::shared::SharedFile;
use crate::listing::{html_of, AboutMod, CreditGroup, CreditedPerson, ListingFile, ListingItem, ListingPage, ListingQuery, ListingShot, ListingSort, SkinListing, MAX_DOWNLOAD};
use futures::future::BoxFuture;
use ppo_core::Scope;
use ppo_mod_pack::sources::{ask, get_file, get_json, url_part, Fetched, OnBytes};
use serde::Deserialize;

const LOG: Scope = Scope::new("skins");

/// What it is called in items, keys and events.
pub const NUCLEUS: &str = "nucleus";
const API: &str = "https://ssbmnucleus.net/api/public/v1/mods";
const MAX_LIST: u64 = 8 << 20;
/// (The most it gives is 100.)
const PER_PAGE: u32 = 50;
const MAX_SHOTS: usize = 12;

/// Its fighters whose costumes there are Project+ ones for, and who that is in Project+ (`Fighter::name`).
const FIGHTERS_THERE: [(&str, &str); 27] = [
    ("Mario", "Mario"),
    ("Dr. Mario", "Mario"),
    ("Luigi", "Luigi"),
    ("Peach", "Peach"),
    ("Bowser", "Koopa"),
    ("Yoshi", "Yoshi"),
    ("Donkey Kong", "Donkey"),
    ("Captain Falcon", "Captain"),
    ("C. Falcon", "Captain"),
    ("Ganondorf", "Ganon"),
    ("Falco", "Falco"),
    ("Fox", "Fox"),
    ("Ness", "Ness"),
    ("Ice Climbers", "Popo"),
    ("Ice Climbers (Nana)", "Popo"),
    ("Kirby", "Kirby"),
    ("Samus", "Samus"),
    ("Zelda", "Zelda"),
    ("Sheik", "Sheik"),
    ("Link", "Link"),
    ("Young Link", "ToonLink"),
    ("Pikachu", "Pikachu"),
    ("Jigglypuff", "Purin"),
    ("Mewtwo", "Mewtwo"),
    ("Mr. Game & Watch", "GameWatch"),
    ("Marth", "Marth"),
    ("Roy", "Roy"),
];
/// Names it has beside another of the same costumes: no list of their own is asked for.
const NO_LIST: [&str; 2] = ["C. Falcon", "Ice Climbers (Nana)"];

/// The number of one of its mods (`nu16250`); none for another site's id.
pub fn nucleus_id(id: &str) -> Option<u64> {
    id.strip_prefix("nu")?.parse().ok().filter(|n| *n > 0)
}

/// The mod a link to its page is of: "https://ssbmnucleus.net/post/16250/banana-gw".
pub fn post_of(url: &str) -> Option<u64> {
    let rest = url.trim().strip_prefix("https://").or_else(|| url.trim().strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/')?;
    let host = host.to_lowercase();
    if host.strip_prefix("www.").unwrap_or(&host) != "ssbmnucleus.net" {
        return None;
    }
    let number = path.strip_prefix("post/").or_else(|| path.strip_prefix("api/public/v1/mods/"))?;
    number.split(['/', '?', '#']).next()?.parse().ok().filter(|n| *n > 0)
}

/// Its names of the fighter with this Masquerade id, each a list of its own; none when Melee doesn't have them.
pub fn names_of(cosmetic: u32) -> Vec<&'static str> {
    let Some(fighter) = by_cosmetic(cosmetic) else { return Vec::new() };
    FIGHTERS_THERE.iter().filter(|n| n.1 == fighter.name && !NO_LIST.contains(&n.0)).map(|n| n.0).collect()
}

#[derive(Debug, Clone, Deserialize)]
struct Post {
    id: u64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    /// Who posted it.
    #[serde(default)]
    author: Option<String>,
    /// Who made it, when that is somebody else.
    #[serde(default)]
    creator: Option<String>,
    #[serde(default)]
    tags: Option<Vec<String>>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    download_count: Option<u64>,
    #[serde(default)]
    like_count: Option<u64>,
    #[serde(default)]
    page_url: Option<String>,
    #[serde(default)]
    thumbnail_url: Option<String>,
    #[serde(default)]
    screenshots: Option<Vec<String>>,
    #[serde(default)]
    files: Option<Vec<PostFile>>,
}

#[derive(Debug, Clone, Deserialize)]
struct PostFile {
    #[serde(default)]
    filename: Option<String>,
    #[serde(default)]
    file_type: Option<String>,
    #[serde(default)]
    character: Option<String>,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    sha256: Option<String>,
}

/// Seconds since 1970 of "2022-12-19T12:04:19.000000Z".
fn seconds(at: Option<&String>) -> u64 {
    at.and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok()).map_or(0, |t| t.timestamp().max(0) as u64)
}

fn said(text: Option<&String>) -> Option<&str> {
    text.map(|t| t.trim()).filter(|t| !t.is_empty())
}

impl Post {
    /// The costumes in it: how many, and the first fighter of ours among them.
    fn costumes(&self) -> (usize, Vec<&'static str>) {
        let files: Vec<&PostFile> = self.files.iter().flatten().filter(|f| f.file_type.as_deref() == Some("character_dat")).collect();
        if files.is_empty() {
            // Only the fighter's own file, which is no costume to the site: Mr. Game & Watch in other colours, a blaster.
            let own = |f: &PostFile| f.filename.as_ref().and_then(|n| crate::melee::whose(n));
            let ours: Vec<&str> = self.files.iter().flatten().filter_map(own).collect();
            return (ours.len(), ours);
        }
        let ours = files.iter().filter_map(|f| FIGHTERS_THERE.iter().find(|n| Some(n.0) == f.character.as_deref())).map(|n| n.1).collect();
        (files.len(), ours)
    }

    /// Who made it.
    fn maker(&self) -> &str {
        said(self.creator.as_ref()).or(said(self.author.as_ref())).unwrap_or_default()
    }

    fn page(&self) -> String {
        let plain = || format!("https://ssbmnucleus.net/post/{}", self.id);
        self.page_url.clone().filter(|p| post_of(p) == Some(self.id) && p.starts_with("https://")).unwrap_or_else(plain)
    }

    /// As the page lists it; none when no costume in it can be one of Project+'s (Pichu's, a pack of pictures).
    /// `asked`: the fighter whose list it is in.
    fn item(&self, asked: Option<u32>) -> Option<ListingItem> {
        let (all, ours) = self.costumes();
        let asked = asked.and_then(by_cosmetic).filter(|f| ours.contains(&f.name));
        let kind = asked.or_else(|| FIGHTERS.iter().find(|f| Some(&f.name) == ours.first()))?.kind;
        let picture = |url: &String| Some(url.clone()).filter(|u| u.starts_with("https://media.ssbmnucleus.net/"));
        let whole: Vec<String> = self.screenshots.iter().flatten().filter_map(picture).take(MAX_SHOTS).collect();
        let thumb = self.thumbnail_url.as_ref().and_then(picture).or_else(|| whole.first().cloned());
        // (Only the first one is there in a small size too.)
        let small = |i: usize, full: &String| if i == 0 { thumb.clone().unwrap_or_else(|| full.clone()) } else { full.clone() };
        let added = seconds(self.created_at.as_ref());
        Some(ListingItem {
            source: NUCLEUS,
            id: format!("nu{}", self.id),
            name: said(self.title.as_ref()).unwrap_or_default().to_owned(),
            author: self.maker().to_owned(),
            kind: Some(kind),
            shots: whole.iter().enumerate().map(|(i, full)| ListingShot { small: small(i, full), full: full.clone() }).collect(),
            thumb,
            page: self.page(),
            downloads: self.download_count.unwrap_or(0),
            likes: self.like_count.unwrap_or(0),
            added,
            // (Its own "updated" is of most of them the day the site last went over them all.)
            refreshed: added,
            updated: seconds(self.updated_at.as_ref()),
            mature: self.tags.iter().flatten().any(|t| t.eq_ignore_ascii_case("nsfw")),
            // (They are made into costumes with Project+'s own skeleton.)
            checked: Some(if ours.len() == all { Standing::Verified } else { Standing::Partly }),
            ..Default::default()
        })
    }

    /// All its files in one archive.
    fn file(&self) -> ListingFile {
        let files = || self.files.iter().flatten();
        // (What was made of it before holds while its files are the same and are made the same way: looked.rs keeps it.)
        let parts: Vec<String> = files().map(|f| format!("{:?}{:?}", f.filename, f.sha256)).collect();
        let same = sha256_hex(format!("{}\n{}", crate::melee::VERSION, parts.join("\n")).as_bytes());
        ListingFile {
            id: u64::from_str_radix(&same[..12], 16).unwrap_or(0),
            name: format!("{}.zip", self.id),
            size: files().filter_map(|f| f.size).sum(),
            // (Without `view` it is a download for its maker, which a look at it isn't: `count_install`.)
            url: format!("{API}/{}/download?view=1", self.id),
            readable: !self.costumes().1.is_empty(),
            md5: String::new(),
        }
    }

    fn about(&self) -> AboutMod {
        let (maker, poster) = (self.maker(), said(self.author.as_ref()).unwrap_or_default());
        let person = |name: &str| CreditedPerson { name: name.to_owned(), role: String::new(), page: None };
        // (The names of those who made it are told apart by commas.)
        let people = if poster != maker { vec![person(maker), person(poster)] } else { vec![] };
        AboutMod {
            author_page: None,
            description: html_of(self.description.as_deref().unwrap_or_default()),
            credits: if people.is_empty() { vec![] } else { vec![CreditGroup { name: String::new(), people }] },
        }
    }
}

#[derive(Deserialize)]
struct Posts {
    data: Vec<serde_json::Value>,
    #[serde(default)]
    next_cursor: Option<String>,
}

/// The address of a part of the list: of the fighter it calls `name`, after `cursor`.
fn list_url(query: &ListingQuery, name: Option<&str>, cursor: Option<&str>) -> String {
    let sort = match query.sort {
        _ if query.since.is_some() => "newest",
        // (It doesn't count views.)
        ListingSort::Popular | ListingSort::Viewed => "downloads",
        ListingSort::Liked => "likes",
        ListingSort::New | ListingSort::Updated => "newest",
        ListingSort::Name => "title",
    };
    let mut url = format!("{API}?type=costume&limit={PER_PAGE}&sort={sort}");
    for (key, value) in [("character", name), ("q", Some(query.search.trim()).filter(|s| !s.is_empty())), ("cursor", cursor)] {
        if let Some(value) = value {
            url.push_str(&format!("&{key}={}", url_part(value)));
        }
    }
    url
}

/// A part of the list, and where the next one starts, if there is one.
pub async fn part(query: &ListingQuery, name: Option<&str>, cursor: Option<&str>) -> Result<(Vec<ListingItem>, Option<String>), String> {
    let json = get_json(&list_url(query, name, cursor), MAX_LIST).await?;
    Ok(read_part(json, query))
}

fn read_part(json: serde_json::Value, query: &ListingQuery) -> (Vec<ListingItem>, Option<String>) {
    let Ok(Posts { data, next_cursor }) = serde_json::from_value(json) else { return (Vec::new(), None) };
    let mut items: Vec<ListingItem> = data.into_iter().filter_map(|p| serde_json::from_value::<Post>(p).ok()?.item(query.fighter)).collect();
    let all = items.len();
    items.retain(|i| query.since.is_none_or(|s| i.added >= s));
    // (The newest come first: with one too old, so are all after it.)
    let more = items.len() == all;
    (items, next_cursor.filter(|_| more))
}

async fn post(id: &str) -> Result<Post, String> {
    let n = nucleus_id(id).ok_or("Not a mod of SSBM Nucleus")?;
    let mut json = get_json(&format!("{API}/{n}"), MAX_LIST).await?;
    serde_json::from_value(json["data"].take()).map_err(|_| "The file is gone from its host.".into())
}

/// Its mod `id` (`nu16250`) as the page lists it.
pub async fn nucleus_item(id: &str) -> Result<ListingItem, String> {
    post(id).await?.item(None).ok_or_else(|| "No costume of a fighter found.".into())
}

pub async fn nucleus_about(id: &str) -> Result<AboutMod, String> {
    Ok(post(id).await?.about())
}

/// Tells the site that its mod `id` was installed, which is a download for its maker. Nobody waits for it.
pub fn count_install(id: &str) {
    let Some(n) = nucleus_id(id) else { return };
    tokio::spawn(async move {
        if let Err(e) = ask(&format!("{API}/{n}/download")).await {
            LOG.warn(format!("The install of {n} wasn't counted: {e}"));
        }
    });
}

/// The mod `n`, downloaded to be installed.
pub async fn fetch_nucleus(n: u64, on_bytes: Option<OnBytes>) -> Result<SharedFile, String> {
    let id = format!("nu{n}");
    let post = post(&id).await?;
    let (item, file) = (post.item(None).ok_or("No costume of a fighter found.")?, post.file());
    let bytes = Nucleus.download(&file, MAX_DOWNLOAD, on_bytes).await?.bytes;
    count_install(&id);
    Ok(SharedFile { bytes, source: Nucleus.source_of(&id, &file), file: file.name, name: item.name, author: Some(item.author) })
}

pub struct Nucleus;

impl SkinListing for Nucleus {
    /// (The page has the whole list beside GameBanana's: sites.rs.)
    fn list(&self, query: &ListingQuery, _page: u32) -> BoxFuture<'_, Result<ListingPage, String>> {
        let query = query.clone();
        Box::pin(async move {
            let name = query.fighter.map(|f| names_of(f).first().copied().ok_or("No skins of this fighter")).transpose()?;
            Ok(ListingPage { items: part(&query, name, None).await?.0, more: false, checked: true })
        })
    }

    fn files(&self, id: &str) -> BoxFuture<'_, Result<Vec<ListingFile>, String>> {
        let id = id.to_owned();
        Box::pin(async move { Ok(vec![post(&id).await?.file()]) })
    }

    fn download(&self, file: &ListingFile, max: u64, on_bytes: Option<OnBytes>) -> BoxFuture<'_, Result<Fetched, String>> {
        let url = file.url.clone();
        Box::pin(async move { get_file(&url, max, on_bytes.as_ref()).await })
    }

    fn page(&self, id: &str) -> String {
        format!("https://ssbmnucleus.net/post/{}", nucleus_id(id).unwrap_or(0))
    }

    /// Its page: a link every launcher can read, and this one installs from.
    fn source_of(&self, id: &str, _file: &ListingFile) -> SkinSource {
        SkinSource::Url { url: self.page(id) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn posts(files: serde_json::Value) -> serde_json::Value {
        json!({ "data": [{
            "id": 16250, "title": "Banana G&W", "description": "a <b>\nc", "author": "SSBM Textures", "creator": "chiefneif",
            "tags": ["Neutral"], "created_at": "2022-12-19T12:04:19.000000Z", "updated_at": "2026-12-01T00:57:07.961159Z",
            "download_count": 99, "like_count": 3, "page_url": "https://ssbmnucleus.net/post/16250/banana-gw",
            "thumbnail_url": "https://media.ssbmnucleus.net/a__thumb.webp",
            "screenshots": ["https://media.ssbmnucleus.net/a.png", "https://elsewhere.example/b.png"], "files": files
        }], "next_cursor": "MQ", "total": 1 })
    }

    fn costume(character: &str) -> serde_json::Value {
        json!({ "id": 1, "filename": "a/PlGwNr.dat", "file_type": "character_dat", "character": character, "size": 5, "sha256": "ab" })
    }

    #[test]
    fn a_post_is_an_entry_of_its_makers() {
        let (items, next) = read_part(posts(json!([costume("Mr. Game & Watch")])), &ListingQuery::default());
        let i = &items[0];
        assert_eq!((i.id.as_str(), i.name.as_str(), i.author.as_str(), i.added), ("nu16250", "Banana G&W", "chiefneif", 1_671_451_459));
        assert_eq!((i.downloads, i.likes, i.mature, i.checked), (99, 3, false, Some(Standing::Verified)));
        assert_eq!(i.kind, FIGHTERS.iter().find(|f| f.name == "GameWatch").map(|f| f.kind));
        // (Only pictures of its own host.)
        assert_eq!((i.shots.len(), i.shots[0].small.as_str()), (1, "https://media.ssbmnucleus.net/a__thumb.webp"));
        assert_eq!(next.as_deref(), Some("MQ"));
    }

    #[test]
    fn what_cant_be_made_is_left_out() {
        let of = |files| read_part(posts(files), &ListingQuery::default()).0;
        assert!(of(json!([costume("Pichu")])).is_empty());
        assert!(of(json!([])).is_empty());
        assert!(of(json!(null)).is_empty());
        assert_eq!(of(json!([costume("Pichu"), costume("Fox")]))[0].checked, Some(Standing::Partly));
    }

    /// Mr. Game & Watch in other colours and a blaster are the fighter's own file, which the site has no word for.
    #[test]
    fn a_fighters_own_file_is_listed_when_it_can_be_a_skin() {
        let of = |names: &[&str]| {
            let files: Vec<_> = names.iter().map(|n| json!({ "filename": n, "file_type": "other", "character": null })).collect();
            read_part(posts(json!(files)), &ListingQuery::default()).0.first().and_then(|i| i.kind)
        };
        let kind = |name: &str| FIGHTERS.iter().find(|f| f.name == name).map(|f| f.kind);
        assert_eq!(of(&["a/notes.txt", "a/PlGw[brawl].dat"]), kind("GameWatch"));
        assert_eq!(of(&["UziPlFc.dat"]), kind("Falco"));
        for none in ["PlMr.dat", "PlNs.dat", "PlFxGr (IfAll).dat", "PlGw.png", "Pl.dat", "PlGw"] {
            assert_eq!(of(&[none]), None, "{none}");
        }
    }

    #[test]
    fn a_time_ends_the_list() {
        let since = |since| read_part(posts(json!([costume("Fox")])), &ListingQuery { since: Some(since), ..Default::default() });
        assert_eq!(since(1_671_451_459).1.as_deref(), Some("MQ"));
        let (items, next) = since(1_671_451_460);
        assert!(items.is_empty() && next.is_none());
    }

    #[test]
    fn links_and_ids() {
        for url in ["https://ssbmnucleus.net/post/16250/banana-gw", "http://www.ssbmnucleus.net/post/16250", "https://SSBMNucleus.net/post/16250?x=1#a"] {
            assert_eq!(post_of(url), Some(16250), "{url}");
        }
        for url in ["https://ssbmnucleus.net/", "https://ssbmnucleus.net/post/x", "https://ssbmnucleus.net.example/post/1", "https://gamebanana.com/mods/1"] {
            assert_eq!(post_of(url), None, "{url}");
        }
        assert_eq!((nucleus_id("nu12"), nucleus_id("12"), nucleus_id("bo12"), nucleus_id("nu0")), (Some(12), None, None, None));
    }

    #[test]
    fn every_fighter_named_is_one_here() {
        for (_, name) in FIGHTERS_THERE {
            assert!(FIGHTERS.iter().any(|f| f.name == name), "{name}");
        }
        assert_eq!(names_of(0), ["Mario", "Dr. Mario"]);
        assert_eq!(names_of(16), ["Ice Climbers"]);
        assert!(names_of(39).is_empty(), "Sonic");
    }

    #[test]
    fn the_list_asked_for() {
        let q = ListingQuery { search: " a&b ".into(), sort: ListingSort::Name, ..Default::default() };
        assert_eq!(list_url(&q, Some("Mr. Game & Watch"), Some("x=")), format!("{API}?type=costume&limit=50&sort=title&character=Mr.%20Game%20%26%20Watch&q=a%26b&cursor=x%3D"));
    }

    #[test]
    fn who_made_it_and_who_posted_it_are_credited() {
        let post: Post = serde_json::from_value(posts(json!([]))["data"][0].take()).unwrap();
        let about = post.about();
        assert_eq!(about.description, "a &lt;b&gt;<br>c");
        assert_eq!(about.credits[0].people.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["chiefneif", "SSBM Textures"]);
    }
}
