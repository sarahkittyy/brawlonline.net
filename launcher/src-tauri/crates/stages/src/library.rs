//! The player's stage skins (docs/design/stages.md §4), in `<userData>/stages/`: `library.json`, each skin's file as it
//! was in its mod (`files/<sha256>.pac`), and in `made/` the files that go on the card ([`Library::card_files`]).

use crate::art::{is_picture, Chosen};
use crate::check::{self, check, named_layout, stage_name, Checks};
use crate::layouts::{self, Layout, Stock};
use crate::platforms::dressed;
use crate::scenery;
use ppo_core::Scope;
use ppo_skins::card_overlay::VirtualFile;
use ppo_skins::import::ArchiveFile;
use ppo_skins::library::{SkinSource, PPLUS};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub mod choices;

const LOG: Scope = Scope::new("stages/library");

/// Bumped when the files made for the card change and the checks don't ([`check::CHECK_RULES`]).
const MADE_RULES: u32 = 2;

/// What the names of the files made by these rules start with.
fn made_by() -> String {
    format!("{}.{MADE_RULES}", check::CHECK_RULES)
}

/// A stage skin of the player's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageSkin {
    pub sha256: String,
    pub name: String,
    /// Its file's path in what was imported.
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    pub source: SkinSource,
    pub size: u64,
    pub checks: Checks,
    pub added_at: u64,
    /// Its mod's first screenshot on the site it is from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

/// What an import found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Added {
    pub added: Vec<StageSkin>,
    /// The files in it that no stage of the game can show.
    pub refused: Vec<StageSkin>,
}

/// Where stages came from.
#[derive(Debug, Clone)]
pub struct From {
    pub name: String,
    pub author: Option<String>,
    pub source: SkinSource,
    pub picture: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Manifest {
    skins: Vec<StageSkin>,
    /// The layouts ([`layouts::Layout::id`]) of Project+ that show a skin, and which.
    on: BTreeMap<String, String>,
    /// The rules and the build's stages the skins were checked by.
    checked: String,
    /// The skins that weren't checked for Project+ yet: they came in for another build.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    unchecked: BTreeSet<String>,
    /// The other builds, by their ids.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    builds: BTreeMap<String, ForBuild>,
    /// Which pictures the stage select shows, by the skin or `<build>.<layout>`, where the player chose.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    art: BTreeMap<String, Chosen>,
}

/// What is known of the skins for one build.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct ForBuild {
    on: BTreeMap<String, String>,
    checked: String,
    /// By the skin; one that isn't here wasn't checked for this build yet.
    checks: BTreeMap<String, Checks>,
}

/// The skins as one build has them: they are the player's for every build, but each build's stages have a ground of their
/// own, so which skins fit and where they are on is told apart.
pub struct Library {
    dir: PathBuf,
    build: String,
    skins: Vec<StageSkin>,
    on: BTreeMap<String, String>,
    checked: String,
    unchecked: BTreeSet<String>,
    others: BTreeMap<String, ForBuild>,
    art: BTreeMap<String, Chosen>,
}

/// Which stages a game's start puts on the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum For {
    /// Play: only the skins that play as the stock stage does.
    Online,
    /// A game alone.
    Offline,
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The stages' folder of a `<userData>`.
pub fn stages_dir(user_data: &Path) -> PathBuf {
    user_data.join("stages")
}

/// What tells several stages of one mod apart: their folders below the one all are in, and their file's name where
/// that isn't enough.
fn apart(paths: &[&str]) -> Vec<String> {
    // (Of none, all are in one folder without an end: bug report #1139.)
    if paths.len() < 2 {
        return vec![String::new(); paths.len()];
    }
    let mut parts: Vec<Vec<&str>> = paths.iter().map(|p| p.split('/').collect()).collect();
    while parts.iter().all(|p| p.len() > 1 && p[0] == parts[0][0]) {
        for p in &mut parts {
            p.remove(0);
        }
    }
    let folders: Vec<String> = parts.iter().map(|p| p[..p.len() - 1].join(" / ")).collect();
    let alone = |f: &String| !f.is_empty() && folders.iter().filter(|o| *o == f).count() == 1;
    let with_file = |(f, p): (&String, &Vec<&str>)| {
        let file = p[p.len() - 1];
        let file = stage_name(file).unwrap_or_else(|| file.to_owned());
        if alone(f) {
            f.clone()
        } else if f.is_empty() {
            file
        } else {
            format!("{f} / {file}")
        }
    };
    folders.iter().zip(&parts).map(with_file).collect()
}

impl Library {
    /// The library of the folder `dir`, for `build`.
    pub fn open(dir: &Path, build: &str) -> Library {
        let read = std::fs::read(dir.join("library.json")).ok();
        let is: Option<Manifest> = read.and_then(|b| match serde_json::from_slice(&b) {
            Ok(is) => Some(is),
            Err(e) => {
                LOG.error(format!("{}: {e}", dir.join("library.json").display()));
                // (Kept beside: the next change writes a new one.)
                let _ = std::fs::rename(dir.join("library.json"), dir.join("library.json.bad"));
                None
            }
        });
        let Manifest { mut skins, on, checked, unchecked, builds: mut others, art } = is.unwrap_or_default();
        // (Project+'s are where launchers from before the other builds look for them.)
        let known = skins.iter().filter(|s| !unchecked.contains(&s.sha256));
        let checks = known.map(|s| (s.sha256.clone(), s.checks.clone())).collect();
        others.insert(PPLUS.into(), ForBuild { on, checked, checks });
        let ForBuild { on, checked, mut checks } = others.remove(build).unwrap_or_default();
        let mut unchecked = BTreeSet::new();
        for s in &mut skins {
            s.checks = checks.remove(&s.sha256).unwrap_or_else(|| {
                unchecked.insert(s.sha256.clone());
                Checks::default()
            });
        }
        Library { dir: dir.to_owned(), build: build.to_owned(), skins, on, checked, unchecked, others, art }
    }

    /// The library as its file has it.
    fn manifest(&self) -> Manifest {
        let mut builds = self.others.clone();
        let known = self.skins.iter().filter(|s| !self.unchecked.contains(&s.sha256));
        let checks = known.map(|s| (s.sha256.clone(), s.checks.clone())).collect();
        builds.insert(self.build.clone(), ForBuild { on: self.on.clone(), checked: self.checked.clone(), checks });
        let ForBuild { on, checked, mut checks } = builds.remove(PPLUS).unwrap_or_default();
        let mut unchecked = BTreeSet::new();
        let mut skins = self.skins.clone();
        for s in &mut skins {
            s.checks = checks.remove(&s.sha256).unwrap_or_else(|| {
                unchecked.insert(s.sha256.clone());
                Checks::default()
            });
        }
        Manifest { skins, on, checked, unchecked, builds, art: self.art.clone() }
    }

    pub fn build(&self) -> &str {
        &self.build
    }

    /// The builds of which anything is known here.
    pub fn builds(&self) -> impl Iterator<Item = &String> {
        self.others.keys().chain([&self.build])
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub(crate) fn chosen(&self, key: &str) -> Option<&Chosen> {
        self.art.get(key)
    }

    pub(crate) fn set_chosen(&mut self, key: String, chosen: Chosen) {
        self.art.insert(key, chosen);
    }

    /// The build's layouts whose pictures the player chose.
    pub(crate) fn chosen_layouts(&self) -> impl Iterator<Item = &str> {
        self.art.keys().filter_map(|k| k.strip_prefix(&self.build)?.strip_prefix('.'))
    }

    pub fn all(&self) -> &[StageSkin] {
        &self.skins
    }

    pub fn on(&self) -> &BTreeMap<String, String> {
        &self.on
    }

    /// Which layout shows which skin, in every build where one does.
    pub fn everywhere(&self) -> BTreeMap<&str, &BTreeMap<String, String>> {
        let all = self.others.iter().map(|(b, of)| (b.as_str(), &of.on)).chain([(self.build.as_str(), &self.on)]);
        all.filter(|(_, on)| !on.is_empty()).collect()
    }

    pub fn get(&self, sha: &str) -> Option<&StageSkin> {
        self.skins.iter().find(|s| s.sha256 == sha)
    }

    pub fn path(&self, sha: &str) -> PathBuf {
        self.dir.join("files").join(format!("{sha}.pac"))
    }

    fn made(&self) -> PathBuf {
        self.dir.join("made")
    }

    pub fn save(&self) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(&self.manifest()).map_err(|e| e.to_string())?;
        write(&self.dir.join("library.json"), &json)
    }

    /// Checks the skins again when the rules or the build's stages are others than the last time, and those that weren't
    /// checked for this build yet. Answers whether what is known of some may have changed.
    pub fn recheck(&mut self, stock: &Stock) -> Result<bool, String> {
        let by = format!("{} {}", check::CHECK_RULES, stock.version);
        let all = self.checked != by;
        if !all && self.unchecked.is_empty() {
            return Ok(false);
        }
        for i in 0..self.skins.len() {
            if !all && !self.unchecked.contains(&self.skins[i].sha256) {
                continue;
            }
            let read = std::fs::read(self.path(&self.skins[i].sha256));
            let checks = read.ok().and_then(|b| check(stock, &self.skins[i].file, &b)).unwrap_or_default();
            let before = std::mem::replace(&mut self.skins[i].checks, checks);
            self.bring_home(i, &before, stock);
        }
        self.unchecked.clear();
        let skins = &self.skins;
        self.on.retain(|layout, sha| skins.iter().any(|s| s.sha256 == *sha && s.checks.on(layout)));
        self.checked = by;
        self.save()?;
        Ok(!self.skins.is_empty())
    }

    /// The `i`th skin goes to the layout that is its first one now, when it didn't fit there before and is still on the one
    /// the launcher had put it on. (Smashvilles were on Big Blue, and Pokémon Stadiums on Poké Floats' R: bug reports
    /// #1072 and #1110.)
    fn bring_home(&mut self, i: usize, before: &Checks, stock: &Stock) {
        let (skin, Some(was)) = (&self.skins[i], before.fits.first()) else { return };
        let is_on: Vec<&String> = self.on.iter().filter(|(_, sha)| **sha == skin.sha256).map(|(layout, _)| layout).collect();
        let to = self.layout_for(skin, stock).filter(|l| skin.checks.fits.first() == Some(l) && !before.fits.contains(l) && !self.on.contains_key(l));
        if let Some(to) = to.filter(|_| is_on == [was]) {
            LOG.info(format!("{} is on {to} now, not on {was}", skin.name));
            let sha = skin.sha256.clone();
            self.on.remove(was);
            self.on.insert(to, sha);
        }
    }

    /// Adds the stages of `files`. One that is there already stays as it is. `told`: how many are done, of how many.
    pub fn add(&mut self, stock: &Stock, files: Vec<ArchiveFile>, from: &From, told: &dyn Fn(usize, usize)) -> Result<Added, String> {
        self.recheck(stock)?;
        let (pictures, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| is_picture(&f.path));
        let of = files.len();
        let mut found: Vec<(ArchiveFile, Checks)> = Vec::new();
        for (i, f) in files.into_iter().enumerate() {
            if let Some(checks) = check(stock, &f.path, &f.data) {
                found.push((f, checks));
            }
            told(i + 1, of);
        }
        let stages = found.len();
        let names = apart(&found.iter().map(|(f, _)| f.path.as_str()).collect::<Vec<_>>());
        let mut out = Added::default();
        for ((f, checks), more) in found.into_iter().zip(names) {
            let sha256 = hex(&f.data);
            if let Some(have) = self.get(&sha256) {
                self.keep_included(have, &f.path, &pictures, stages);
                if !out.added.contains(have) {
                    out.added.push(have.clone());
                }
                continue;
            }
            let skin = StageSkin {
                name: if more.is_empty() { from.name.clone() } else { format!("{} ({more})", from.name) },
                file: f.path,
                author: from.author.clone(),
                source: from.source.clone(),
                size: f.data.len() as u64,
                checks,
                added_at: ppo_skins::library::now_ms(),
                picture: from.picture.clone(),
                sha256,
            };
            if !skin.checks.usable() {
                LOG.warn(format!("{} can't be used: {:?}", skin.file, skin.checks.findings));
                out.refused.push(skin);
                continue;
            }
            write(&self.path(&skin.sha256), &f.data)?;
            self.skins.push(skin.clone());
            self.keep_included(&skin, &skin.file, &pictures, stages);
            out.added.push(skin);
        }
        self.save()?;
        Ok(out)
    }

    /// Takes the skins `shas` (none: all) of another library.
    pub fn take(&mut self, other: &Library, shas: Option<&[String]>) -> Result<Vec<StageSkin>, String> {
        let mut out = Vec::new();
        for s in other.all().iter().filter(|s| shas.is_none_or(|w| w.contains(&s.sha256))) {
            self.take_art(other, &s.sha256);
            if let Some(have) = self.get(&s.sha256) {
                out.push(have.clone());
                continue;
            }
            write(&self.path(&s.sha256), &std::fs::read(other.path(&s.sha256)).map_err(|e| e.to_string())?)?;
            let s = StageSkin { added_at: ppo_skins::library::now_ms(), ..s.clone() };
            self.skins.push(s.clone());
            out.push(s);
        }
        self.save()?;
        Ok(out)
    }

    /// Names a skin, not saved.
    pub(crate) fn rename(&mut self, sha: &str, name: &str) {
        let name: String = name.trim().chars().take(120).collect();
        if let Some(s) = self.skins.iter_mut().find(|s| s.sha256 == sha && !name.is_empty()) {
            s.name = name;
        }
    }

    /// Puts the skin on `layout`, or takes it off.
    pub fn turn(&mut self, sha: &str, layout: &str, on: bool) -> Result<(), String> {
        let skin = self.get(sha).ok_or("No such stage")?;
        if on {
            if !skin.checks.on(layout) {
                return Err("This stage doesn't fit there.".into());
            }
            self.on.insert(layout.to_owned(), sha.to_owned());
        } else if self.on.get(layout).is_some_and(|s| s == sha) {
            self.on.remove(layout);
        }
        self.save()
    }

    pub fn remove(&mut self, sha: &str) -> Result<(), String> {
        self.skins.retain(|s| s.sha256 != sha);
        self.unchecked.remove(sha);
        self.art.remove(sha);
        self.on.retain(|_, s| s != sha);
        for b in self.others.values_mut() {
            b.on.retain(|_, s| s != sha);
            b.checks.remove(sha);
        }
        self.save()?;
        let _ = std::fs::remove_file(self.path(sha));
        self.remove_art(sha);
        Ok(())
    }

    /// The files that put the skins that are on on `card`, read from this machine as the game reads them.
    pub fn card_files(&self, card: &Path, root: &str, for_: For) -> Result<Vec<VirtualFile>, String> {
        let wanted: Vec<(&String, &StageSkin)> = self.on.iter().filter_map(|(l, s)| Some((l, self.get(s)?))).filter(|(_, s)| for_ == For::Offline || s.checks.online()).collect();
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let vol = layouts::open(card)?;
        let all = layouts::read(&vol, root)?;
        let version = layouts::version(&all);
        // (A layout this version of the build no longer has: the next check takes it off.)
        let mut wanted: Vec<(&Layout, &StageSkin)> = wanted.into_iter().filter_map(|(id, s)| Some((all.iter().find(|l| l.id == *id)?, s))).collect();
        // (Smashville's five times of day are layouts of their own too: what is on one of them counts there.)
        wanted.sort_by_key(|(l, _)| std::cmp::Reverse(l.files.len()));
        let mut out: BTreeMap<String, VirtualFile> = BTreeMap::new();
        for (layout, skin) in wanted {
            let made = |file: &str| self.made().join(format!("{}-{}-{version}-{file}", made_by(), &skin.sha256[..16]));
            if !layout.files.iter().all(|f| ppo_common::fs_stat::is_file(made(f))) {
                let bytes = std::fs::read(self.path(&skin.sha256)).map_err(|e| e.to_string());
                match bytes.and_then(|b| if skin.checks.online() { dressed(root, &vol, layout, &b) } else { Ok(check::instead(layout, &b)) }) {
                    Ok(files) => files.into_iter().try_for_each(|(f, b)| write(&made(&f), &scenery::marked(b)))?,
                    // One that can't be made leaves the stage as it is.
                    Err(e) => {
                        LOG.error(format!("{} on {}: {e}", skin.name, layout.id));
                        continue;
                    }
                }
            }
            for f in &layout.files {
                let host = made(f);
                let size = ppo_common::fs_stat::metadata(&host).map_err(|e| e.to_string())?.len() as u32;
                let path = check::card_path(root, f);
                out.insert(path.to_lowercase(), VirtualFile { path, host, size });
            }
        }
        LOG.info(format!("{} stage files of the player's", out.len()));
        Ok(out.into_values().collect())
    }

    /// Drops the files made for the card that no skin that is on needs. (No game is open.)
    pub fn tidy(&self) {
        let on = |name: &str| {
            let mut parts = name.splitn(3, '-');
            let (rules, sha) = (parts.next(), parts.next());
            let shown = || self.others.values().flat_map(|b| b.on.values()).chain(self.on.values());
            rules == Some(made_by().as_str()) && sha.is_some_and(|x| shown().any(|s| s.starts_with(x)))
        };
        for f in std::fs::read_dir(self.made()).into_iter().flatten().flatten() {
            if !on(&f.file_name().to_string_lossy()) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }

    /// The layout a skin is turned on for when the player doesn't say: the first it fits that shows none yet.
    pub fn layout_for(&self, skin: &StageSkin, stock: &Stock) -> Option<String> {
        let fits = &skin.checks.fits;
        let free = |l: &&String| !self.on.contains_key(*l);
        // (Only the stage it was made for: the same ground elsewhere is for the player to pick.)
        let own = stage_name(&skin.file).and_then(|n| named_layout(stock, &n).map(|l| l.stage));
        let same = |l: &&String| stock.layout(l).is_some_and(|l| Some(l.stage) == own);
        fits.iter().filter(same).find(free).or(fits.first()).cloned().or_else(|| skin.checks.offline.clone())
    }
}

/// Writes a file whole, or not at all.
pub fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or("No folder")?;
    ppo_common::fs_stat::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fit::{Finding, Read};
    use crate::made_up::{card, simple, stage, temp_dir};

    const ROOT: &str = "/Project+/pf";

    fn file(path: &str, half: f32, looks: &str) -> ArchiveFile {
        ArchiveFile { path: path.into(), data: stage(simple(half, 20.0, 2, looks)) }
    }

    fn mod_of(name: &str) -> From {
        From { name: name.into(), author: None, source: SkinSource::File, picture: None }
    }

    #[test]
    fn checks_say_where_a_stage_can_be() {
        let dir = temp_dir("checks");
        let stock = Stock::read(&card(&dir), ROOT).unwrap();
        let checks = |path: &str, half: f32| check(&stock, path, &stage(simple(half, 20.0, 2, "Mine"))).unwrap();
        assert_eq!(stock.layouts.iter().map(|l| (l.id.as_str(), l.keys.join("|"), l.files.len())).collect::<Vec<_>>(), [("Field", "|R".into(), 1), ("Field_L", "L".into(), 1), ("Day", String::new(), 2), ("Day_01_Night", String::new(), 1)]);
        assert_eq!(stock.layout("Day_01_Night").unwrap().name, "Night");
        // By its ground, whatever it is called; every file of a layout has to fit.
        assert_eq!(checks("a/STGField.pac", 60.0).fits, ["Field"]);
        assert_eq!(checks("a/STGOther.pac", 90.0).fits, ["Field_L"]);
        assert_eq!(checks("a/STGDay.pac", 120.0).fits, ["Day", "Day_01_Night"]);
        // One that plays another way takes the stage it is named for, alone.
        let other = checks("a/STGField.pac", 75.0);
        assert_eq!((other.online(), other.offline.as_deref(), &other.findings[..]), (false, Some("Field"), &[Finding::OtherLayout][..]));
        assert!(!checks("a/STGNew.pac", 75.0).usable());
        // A stage's plain layout before one behind a button, though that has the very same ground.
        let mut stock = stock;
        let field = stock.layouts.iter().position(|l| l.id == "Field").unwrap();
        stock.layouts[field].keys = vec!["L".into()];
        stock.layouts.push(Layout { id: "Meadow".into(), stage: 9, keys: vec![String::new()], ..stock.layouts[field].clone() });
        let first = |path: &str| check(&stock, path, &stage(simple(61.0, 20.0, 2, "Mine"))).unwrap().fits.remove(0);
        assert_eq!((first("a/STGOther.pac").as_str(), first("a/STGField.pac").as_str()), ("Meadow", "Field"));
        // Brawl's files for the times of day.
        stock.layouts[field].stage = 0x21;
        let day = Layout { id: "Village_01_Noon".into(), keys: Vec::new(), ..stock.layouts[field].clone() };
        stock.layouts.push(day);
        let time = |path: &str| check::time_of_day(&stock, path).map(|l| l.id.as_str());
        assert_eq!((time("a/STGVILLAGE_01.pac"), time("a/STGVILLAGE_02.pac"), time("a/STGVILLAGE.pac"), time("é.pac")), (Some("Village_01_Noon"), None, None, None));
        assert_eq!(check(&stock, "a/STGField.pac", b"no stage"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stages_are_added_turned_on_and_put_on_the_card() {
        let dir = temp_dir("library");
        let card = card(&dir);
        let stock = Stock::read(&card, ROOT).unwrap();
        let mut lib = Library::open(&dir.join("lib"), PPLUS);
        let files = vec![file("Pack/Red/STGFIELD.pac", 60.0, "Red"), file("Pack/Blue/STGFIELD.pac", 60.0, "Blue"), file("Pack/Odd/STGDAY.pac", 75.0, "Odd"), file("Pack/New/STGNEW.pac", 75.0, "New")];
        let got = lib.add(&stock, files, &mod_of("Pack"), &|_, _| {}).unwrap();
        assert_eq!(got.added.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Pack (Red)", "Pack (Blue)", "Pack (Odd)"]);
        assert_eq!(got.refused.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Pack (New)"]);
        let sha = |i: usize| got.added[i].sha256.clone();

        lib.turn(&sha(0), "Field", true).unwrap();
        lib.turn(&sha(1), "Field", true).unwrap();
        lib.turn(&sha(2), "Day", true).unwrap();
        assert_eq!(lib.turn(&sha(0), "Field_L", true), Err("This stage doesn't fit there.".into()));
        // Another skin's switch doesn't take this one off.
        lib.turn(&sha(0), "Field", false).unwrap();

        let paths = |lib: &Library, for_| lib.card_files(&card, ROOT, for_).unwrap();
        // Online, only what plays as the stock stage does.
        let online = paths(&lib, For::Online);
        assert_eq!(online.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["/Project+/pf/stage/melee/STGFIELD.pac"]);
        let made = std::fs::read(&online[0].host).unwrap();
        assert!(online[0].size as usize == made.len() && Read::new(&made).is_some());
        assert_eq!(check(&stock, "STGFIELD.pac", &made).unwrap().fits, ["Field"]);
        // Alone, the others too, in place of every file of theirs, as they are.
        let alone = paths(&lib, For::Offline);
        assert_eq!(alone.len(), 3);
        assert_eq!(std::fs::read(&alone[0].host).unwrap(), std::fs::read(lib.path(&sha(2))).unwrap());

        // One time of day has its own, the others what the whole stage has.
        lib.turn(&sha(2), "Day", false).unwrap();
        let night = lib.add(&stock, vec![file("STGDAY_01_NIGHT.pac", 120.0, "Night"), file("STGDAY.pac", 120.0, "Both")], &mod_of("Times"), &|_, _| {}).unwrap().added;
        assert_eq!(night.iter().map(|s| lib.layout_for(s, &stock).unwrap()).collect::<Vec<_>>(), ["Day_01_Night", "Day"]);
        lib.turn(&night[0].sha256, "Day_01_Night", true).unwrap();
        lib.turn(&night[1].sha256, "Day", true).unwrap();
        let hosts: Vec<_> = paths(&lib, For::Online).iter().map(|f| f.host.file_name().unwrap().to_string_lossy()[4..20].to_owned()).collect();
        assert_eq!(hosts, [&night[1].sha256[..16], &night[0].sha256[..16], &sha(1)[..16]]);
        lib.remove(&night[0].sha256).unwrap();
        lib.remove(&night[1].sha256).unwrap();
        lib.turn(&sha(2), "Day", true).unwrap();

        // It is all there after a restart, and what no stage needs goes.
        lib.remove(&sha(2)).unwrap();
        let mut lib = Library::open(&dir.join("lib"), PPLUS);
        assert_eq!((lib.all().len(), lib.on().len()), (2, 1));
        assert!(!lib.recheck(&stock).unwrap());
        lib.tidy();
        assert_eq!(std::fs::read_dir(dir.join("lib/made")).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn files_that_are_no_stages_add_nothing() {
        let dir = temp_dir("nothing");
        let stock = Stock::read(&card(&dir), ROOT).unwrap();
        let mut lib = Library::open(&dir.join("lib"), PPLUS);
        let costume = ArchiveFile { path: "Cursed Lucario.pac".into(), data: b"not a stage".to_vec() };
        for files in [vec![], vec![costume]] {
            let got = lib.add(&stock, files, &mod_of("Lucario"), &|_, _| {}).unwrap();
            assert!(got.added.is_empty() && got.refused.is_empty());
        }
    }

    #[test]
    fn a_skin_the_launcher_had_put_elsewhere_goes_home_when_it_fits_there() {
        let dir = temp_dir("home");
        let stock = Stock::read(&card(&dir), ROOT).unwrap();
        let mut lib = Library::open(&dir.join("lib"), PPLUS);
        let sha = lib.add(&stock, vec![file("STGFIELD.pac", 60.0, "Red")], &mod_of("Red"), &|_, _| {}).unwrap().added[0].sha256.clone();
        // As older rules had it on `on`, one of the layouts `fits`.
        let mut then = |fits: &[&str], on: &str, taken: bool| {
            lib.on = [(on.to_owned(), sha.clone())].into();
            if taken {
                lib.on.insert("Field".into(), "another".into());
            }
            let before = Checks { fits: fits.iter().map(|f| (*f).to_owned()).collect(), ..Default::default() };
            lib.bring_home(0, &before, &stock);
            lib.on.iter().filter(|(_, s)| **s == sha).map(|(l, _)| l.clone()).collect::<Vec<_>>()
        };
        assert_eq!(then(&["Day"], "Day", false), ["Field"]);
        assert_eq!(then(&["Day", "Day_01_Night"], "Day", false), ["Field"]);
        // Not from one the player picked, nor when they could have picked this one, nor where another skin is.
        assert_eq!(then(&["Day", "Day_01_Night"], "Day_01_Night", false), ["Day_01_Night"]);
        assert_eq!(then(&["Day", "Field"], "Day", false), ["Day"]);
        assert_eq!(then(&["Day"], "Day", true), ["Day"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_build_has_its_own_checks_and_places() {
        let dir = temp_dir("builds");
        let card = card(&dir);
        let stock = Stock::read(&card, ROOT).unwrap();
        let open = |build: &str| Library::open(&dir.join("lib"), build);
        let mut lib = open("vbrawl");
        let sha = lib.add(&stock, vec![file("STGFIELD.pac", 60.0, "Red")], &mod_of("Red"), &|_, _| {}).unwrap().added[0].sha256.clone();
        lib.turn(&sha, "Field", true).unwrap();

        // Project+ has it too, checked when its stages are looked at, and on nowhere.
        let mut pplus = open(PPLUS);
        assert_eq!((pplus.all().len(), pplus.all()[0].checks.usable(), pplus.on().len()), (1, false, 0));
        assert!(pplus.recheck(&stock).unwrap() && !pplus.recheck(&stock).unwrap());
        pplus.turn(&sha, "Field", true).unwrap();
        pplus.turn(&sha, "Field", false).unwrap();
        assert_eq!(open("vbrawl").on().get("Field"), Some(&sha));
        assert!(!open("vbrawl").recheck(&stock).unwrap() && !open(PPLUS).recheck(&stock).unwrap());

        // What another build shows stays made; a skin that is removed goes everywhere.
        assert_eq!(open("vbrawl").card_files(&card, ROOT, For::Online).unwrap().len(), 1);
        open(PPLUS).tidy();
        assert_eq!(std::fs::read_dir(dir.join("lib/made")).unwrap().count(), 1);
        open(PPLUS).remove(&sha).unwrap();
        assert!(open("vbrawl").all().is_empty() && open("vbrawl").everywhere().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_library_of_an_older_launcher_is_project_plus() {
        let dir = temp_dir("older");
        let stock = Stock::read(&card(&dir), ROOT).unwrap();
        let mut lib = Library::open(&dir.join("lib"), PPLUS);
        let sha = lib.add(&stock, vec![file("STGFIELD.pac", 60.0, "Red")], &mod_of("Red"), &|_, _| {}).unwrap().added[0].sha256.clone();
        lib.turn(&sha, "Field", true).unwrap();
        // (As it was written before the other builds, and is while they have nothing.)
        let is: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("lib/library.json")).unwrap()).unwrap();
        assert_eq!(is.as_object().unwrap().keys().collect::<Vec<_>>(), ["skins", "on", "checked"]);
        assert_eq!(is["skins"][0]["checks"]["fits"][0], "Field");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
