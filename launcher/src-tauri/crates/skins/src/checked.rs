//! GameBanana's skins checked ahead (docs/design/skins-library.md §4.2), so that the Install list can say
//! which mods work before anybody opens one. We run the launcher's own checks over them
//! (crates/check_mods, daily on the server) and publish only the results, `website/skins/checked.json`: one entry a mod.
//!
//! An entry is about one file: its number on GameBanana (a new upload gets a new one) and its MD5. A mod
//! whose date is another than when it was checked is asked for its files again, and is only known when
//! the file an install would take is still that one. Whatever the list says, installing checks the mod
//! itself.

use crate::library::{ImportRefusal, ImportResult, CHECK_RULES};
use crate::library_setup::best_file;
use crate::listing::{ListingFile, ListingItem, SkinListing};
use futures::StreamExt;
use ppo_core::Scope;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const LOG: Scope = Scope::new("skins/checked");

pub const VERSION: u32 = 1;
/// How often the published list is asked for again.
const REFRESH: Duration = Duration::from_secs(60 * 60);
const MAX_LIST: usize = 8 << 20;
/// The list as it was when this launcher was built, for when the website has none this launcher can read.
const BUILT_IN: &str = include_str!("../../../../../website/skins/checked.json");
const STAGES_BUILT_IN: &str = include_str!("../../../../../website/skins/checked-stages.json");

/// What a mod turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Standing {
    /// Every costume in it plays online.
    Verified,
    /// Some of them do; the others play offline only or can't be used.
    Partly,
    /// What can be used plays offline only.
    Offline,
    /// Nothing in it can be used.
    Unusable,
}

/// One mod's check.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CheckedMod {
    /// The file that was checked, as GameBanana numbers it (0: none that can be read).
    pub file: u64,
    /// GameBanana's MD5 of it, which the downloaded bytes had.
    pub md5: String,
    /// The mod's date when it was checked ([`ListingItem::updated`]).
    pub updated: u64,
    /// The costumes in it, and how many of them play online, and offline only. The rest are refused.
    pub costumes: u32,
    pub online: u32,
    pub offline: u32,
}

impl CheckedMod {
    /// The entry of a mod we keep off the page (check_mods' `Kind::hidden`): one of no date, which no check makes.
    /// Launchers from before there were such entries know nothing of the mod by it, so it isn't verified there.
    pub fn hidden() -> CheckedMod {
        CheckedMod::default()
    }

    pub fn is_hidden(&self) -> bool {
        self.updated == 0
    }

    pub fn standing(&self) -> Standing {
        if self.online > 0 && self.online == self.costumes {
            Standing::Verified
        } else if self.online > 0 {
            Standing::Partly
        } else if self.offline > 0 {
            Standing::Offline
        } else {
            Standing::Unusable
        }
    }

    /// The file an install of the mod would take is the one that was checked.
    pub fn is_of(&self, files: &[ListingFile]) -> bool {
        match best_file(files) {
            Some(f) => f.id == self.file && f.md5 == self.md5,
            None => self.file == 0,
        }
    }

    pub fn count(&mut self, result: &ImportResult) {
        self.online = result.added.iter().filter(|s| s.checks.usable() && s.checks.online()).count() as u32;
        self.offline = result.added.iter().filter(|s| s.checks.usable() && !s.checks.online()).count() as u32;
        self.costumes = result.added.len() as u32 + result.refused.iter().filter(|r| matches!(r, ImportRefusal::NotACostume { .. })).count() as u32;
    }
}

/// `checked.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CheckedMods {
    pub v: u32,
    /// The rules they were checked under ([`CHECK_RULES`]).
    pub rules: u32,
    /// By GameBanana's mod id.
    pub mods: BTreeMap<u64, CheckedMod>,
}

impl CheckedMods {
    /// None for a list of another version or made under other rules than this launcher's.
    pub fn read(json: &[u8]) -> Option<CheckedMods> {
        CheckedMods::read_of(json, CHECK_RULES)
    }

    /// [`Self::read`], of the list of a kind of mods whose rules are `rules`.
    pub fn read_of(json: &[u8], rules: u32) -> Option<CheckedMods> {
        serde_json::from_slice::<CheckedMods>(json).ok().filter(|l| l.v == VERSION && l.rules == rules && !l.mods.is_empty())
    }

    /// One mod a line, so that git shows what changed.
    pub fn write(&self) -> String {
        let lines: Vec<String> = self.mods.iter().map(|(id, m)| format!("\"{id}\":{}", serde_json::to_string(m).unwrap_or_default())).collect();
        format!("{{\"v\":{},\"rules\":{},\"mods\":{{\n{}\n}}}}\n", self.v, self.rules, lines.join(",\n"))
    }
}

#[derive(Default)]
struct Held {
    list: Option<Arc<CheckedMods>>,
    asked: Option<std::time::Instant>,
    /// Mods of another date than checked: whether the file is still the one checked, by (mod, date).
    same_file: HashMap<(u64, u64), bool>,
}

/// The published list, kept in `<userData>/skins/checked.json` (the stages': `<userData>/stages/checked.json`).
pub struct Checked {
    url: String,
    kept: PathBuf,
    rules: u32,
    built_in: &'static str,
    held: Mutex<Held>,
    asking: tokio::sync::Mutex<()>,
}

impl Checked {
    /// `website`: where the list is published.
    pub fn new(website: &str, user_data: &Path) -> Checked {
        Checked::of(format!("{website}/skins/checked.json"), user_data.join("skins"), CHECK_RULES, BUILT_IN)
    }

    /// The stages' list; `rules`: ppo-stages' CHECK_RULES.
    pub fn stages(website: &str, user_data: &Path, rules: u32) -> Checked {
        Checked::of(format!("{website}/skins/checked-stages.json"), user_data.join("stages"), rules, STAGES_BUILT_IN)
    }

    fn of(url: String, dir: PathBuf, rules: u32, built_in: &'static str) -> Checked {
        Checked {
            url,
            kept: dir.join("checked.json"),
            rules,
            built_in,
            held: Mutex::default(),
            asking: tokio::sync::Mutex::default(),
        }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The newest list there is: asked for once an hour, else the one kept, else the launcher's own.
    async fn list(&self) -> Option<Arc<CheckedMods>> {
        let _turn = self.asking.lock().await;
        if self.held().asked.is_some_and(|at| at.elapsed() < REFRESH) {
            return self.held().list.clone();
        }
        let got = tokio::time::timeout(Duration::from_secs(8), crate::listing::get(&self.url, MAX_LIST as u64)).await;
        let new = match got {
            Ok(Ok(json)) => CheckedMods::read_of(&json, self.rules).map(|l| (l, json)),
            Ok(Err(e)) => {
                LOG.warn(format!("{}: {e}", self.url));
                None
            }
            Err(_) => {
                LOG.warn(format!("{}: no answer", self.url));
                None
            }
        };
        let list = match new {
            Some((list, json)) => {
                let _ = self.kept.parent().map(std::fs::create_dir_all);
                if let Err(e) = std::fs::write(&self.kept, json) {
                    LOG.warn(format!("{}: {e}", self.kept.display()));
                }
                Some(Arc::new(list))
            }
            None => {
                let before = self.held().list.clone();
                before.or_else(|| std::fs::read(&self.kept).ok().and_then(|j| CheckedMods::read_of(&j, self.rules)).or_else(|| CheckedMods::read_of(self.built_in.as_bytes(), self.rules)).map(Arc::new))
            }
        };
        let mut held = self.held();
        held.asked = Some(std::time::Instant::now());
        held.list = list.clone();
        list
    }

    /// Takes the mods we keep off the page out of `items`.
    pub async fn drop_hidden(&self, items: &mut Vec<ListingItem>) {
        if let Some(list) = self.list().await {
            items.retain(|i| !i.id.parse().ok().and_then(|id: u64| list.mods.get(&id)).is_some_and(CheckedMod::is_hidden));
        }
    }

    /// Says of each of GameBanana's `items` what is known of it. False when there is no list.
    pub async fn mark(&self, items: &mut [ListingItem], source: &dyn SkinListing) -> bool {
        let Some(list) = self.list().await else { return false };
        let known = |i: &ListingItem| i.id.parse::<u64>().ok().and_then(|id| Some((id, list.mods.get(&id)?)));
        let changed: Vec<(u64, u64)> = {
            let held = self.held();
            items.iter().filter_map(|i| known(i).filter(|(_, m)| m.updated != i.updated).map(|(id, _)| (id, i.updated))).filter(|k| !held.same_file.contains_key(k)).collect()
        };
        let asked: Vec<_> = futures::stream::iter(changed)
            .map(|k| {
                let entry = &list.mods[&k.0];
                async move { (k, source.files(&k.0.to_string()).await.map(|f| entry.is_of(&f))) }
            })
            .buffer_unordered(6)
            .collect()
            .await;
        let mut held = self.held();
        held.same_file.extend(asked.into_iter().filter_map(|(k, same)| Some((k, same.ok()?))));
        for i in items.iter_mut() {
            i.checked = known(i)
                .filter(|(id, m)| m.updated == i.updated || held.same_file.get(&(*id, i.updated)) == Some(&true))
                .map(|(_, m)| m.standing());
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listing::{ListingPage, ListingQuery};
    use futures::future::BoxFuture;

    fn file(id: u64, md5: &str) -> ListingFile {
        ListingFile { id, name: "Skin.zip".into(), size: 1, url: String::new(), readable: true, md5: md5.into() }
    }

    fn item(id: &str, updated: u64) -> ListingItem {
        ListingItem { source: "gamebanana", id: id.into(), updated, ..Default::default() }
    }

    fn entry(file: u64, updated: u64, (costumes, online, offline): (u32, u32, u32)) -> CheckedMod {
        CheckedMod { file, md5: format!("m{file}"), updated, costumes, online, offline }
    }

    /// Mod 2's file is still the one checked, mod 3 has a new one under its old name, mod 4's bytes differ.
    struct Files;
    impl SkinListing for Files {
        fn list(&self, _: &ListingQuery, _: u32) -> BoxFuture<'_, Result<ListingPage, String>> {
            unreachable!()
        }
        fn files(&self, id: &str) -> BoxFuture<'_, Result<Vec<ListingFile>, String>> {
            let files = match id {
                "2" => Ok(vec![file(20, "m20")]),
                "3" => Ok(vec![file(31, "m31")]),
                "4" => Ok(vec![file(40, "other")]),
                _ => Err("asked for a mod that did not change".into()),
            };
            Box::pin(async move { files })
        }
        fn download(&self, _: &ListingFile, _: u64, _: Option<ppo_mod_pack::sources::OnBytes>) -> BoxFuture<'_, Result<ppo_mod_pack::sources::Fetched, String>> {
            unreachable!()
        }
        fn page(&self, _: &str) -> String {
            String::new()
        }
        fn source_of(&self, _: &str, _: &ListingFile) -> crate::library::SkinSource {
            crate::library::SkinSource::File
        }
    }

    #[test]
    fn standings() {
        assert_eq!(entry(1, 0, (3, 3, 0)).standing(), Standing::Verified);
        assert_eq!(entry(1, 0, (3, 2, 1)).standing(), Standing::Partly);
        assert_eq!(entry(1, 0, (3, 2, 0)).standing(), Standing::Partly);
        assert_eq!(entry(1, 0, (3, 0, 1)).standing(), Standing::Offline);
        assert_eq!(entry(1, 0, (3, 0, 0)).standing(), Standing::Unusable);
        assert_eq!(entry(0, 0, (0, 0, 0)).standing(), Standing::Unusable);
    }

    #[test]
    fn a_list_of_other_rules_is_not_read() {
        let mut l = CheckedMods { v: VERSION, rules: CHECK_RULES, mods: [(7, entry(70, 5, (1, 1, 0))), (8, entry(80, 6, (1, 0, 1)))].into() };
        assert_eq!(CheckedMods::read(l.write().as_bytes()), Some(l.clone()));
        assert_eq!(l.write().lines().count(), 4);
        l.rules += 1;
        assert_eq!(CheckedMods::read(l.write().as_bytes()), None);
        assert_eq!(CheckedMods::read(b"<html>"), None);
    }

    #[tokio::test]
    async fn without_the_website_the_launchers_own_list_marks_the_mods() {
        let own = CheckedMods::read(BUILT_IN.as_bytes()).expect("website/skins/checked.json is of other rules: run crates/check_mods again");
        let (id, offline) = own.mods.iter().find(|(_, m)| m.standing() == Standing::Offline).unwrap();
        let dir = std::env::temp_dir().join(format!("ppo-checked-own-{}", std::process::id()));
        let mut items = vec![item(&id.to_string(), offline.updated)];
        assert!(Checked::new("http://127.0.0.1:9", &dir).mark(&mut items, &Files).await);
        assert_eq!(items[0].checked, Some(Standing::Offline));
    }

    #[tokio::test]
    async fn an_updated_mod_is_known_only_by_the_same_file() {
        let dir = std::env::temp_dir().join(format!("ppo-checked-{}", std::process::id()));
        let checked = Checked::new("http://127.0.0.1:9", &dir);
        let mods = [1, 2, 3, 4].map(|id| (id, entry(id * 10, 100, (1, 1, 0)))).into();
        *checked.held() = Held {
            list: Some(Arc::new(CheckedMods { v: VERSION, rules: CHECK_RULES, mods })),
            asked: Some(std::time::Instant::now()),
            ..Default::default()
        };
        let mut items = vec![item("1", 100), item("2", 200), item("3", 200), item("4", 200), item("5", 1)];
        assert!(checked.mark(&mut items, &Files).await);
        let known: Vec<_> = items.iter().map(|i| i.checked).collect();
        assert_eq!(known, [Some(Standing::Verified), Some(Standing::Verified), None, None, None]);
    }

    #[tokio::test]
    async fn a_hidden_mod_is_not_listed() {
        let dir = std::env::temp_dir().join(format!("ppo-checked-hidden-{}", std::process::id()));
        let checked = Checked::new("http://127.0.0.1:9", &dir);
        let list = CheckedMods { v: VERSION, rules: CHECK_RULES, mods: [(1, entry(10, 100, (1, 1, 0))), (2, CheckedMod::hidden())].into() };
        // (As it is published.)
        let list = CheckedMods::read(list.write().as_bytes()).unwrap();
        *checked.held() = Held { list: Some(Arc::new(list)), asked: Some(std::time::Instant::now()), ..Default::default() };
        let mut items = vec![item("1", 100), item("2", 200), item("3", 300)];
        checked.drop_hidden(&mut items).await;
        assert_eq!(items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["1", "3"]);
    }
}
