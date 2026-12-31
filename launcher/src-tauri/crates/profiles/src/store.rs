//! The profiles on disk, in `<userData>/skin-profiles/`: `profiles.json`, which there are and which is on, and what each
//! holds in `<id>.json`. The one that is on is what the libraries say; its file is written when another goes on.

use crate::choices::Choices;
use ppo_core::Scope;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const LOG: Scope = Scope::new("skin-profiles");
/// The longest name.
pub const MAX_NAME: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Index {
    v: u32,
    current: String,
    /// The one that is being turned on: the libraries may be half its and half the last one's until it is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    switching: Option<String>,
    profiles: Vec<Profile>,
}

pub struct Store {
    dir: PathBuf,
    index: Index,
}

fn taken(profiles: &[Profile], name: &str) -> bool {
    profiles.iter().any(|p| p.name.to_lowercase() == name.to_lowercase())
}

/// `Profile 1`, `Profile 2`: the first that none is called.
fn numbered(profiles: &[Profile]) -> String {
    (profiles.len() + 1..).map(|n| format!("Profile {n}")).find(|n| !taken(profiles, n)).unwrap_or_default()
}

/// `name`, or with a number after it when another is called that: `Retro`, `Retro (2)`, `Retro (3)`. (The page's import
/// shows it before: `freeName` of profiles_store.ts.)
fn free(profiles: &[Profile], name: &str) -> String {
    if !taken(profiles, name) {
        return name.to_owned();
    }
    let number = |s: &str| s.strip_suffix(')').and_then(|s| s.rsplit_once(" (")).filter(|(b, n)| !b.is_empty() && n.parse::<u32>().is_ok()).map(|(b, _)| b.to_owned());
    let base = number(name).unwrap_or_else(|| name.to_owned());
    let with = |n: usize| {
        let after = format!(" ({n})");
        let base: String = base.chars().take(MAX_NAME - after.len()).collect();
        format!("{}{after}", base.trim_end())
    };
    (2..).map(with).find(|n| !taken(profiles, n)).unwrap_or_default()
}

/// A name as it is kept; none of an empty one.
pub fn clean_name(name: &str) -> Option<String> {
    let name: String = name.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(MAX_NAME).collect();
    Some(name.trim_end().to_owned()).filter(|n| !n.is_empty())
}

fn write(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let dir = path.parent().ok_or("No folder")?;
    let tmp = path.with_extension("tmp");
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    let written = ppo_common::fs_stat::create_dir_all(dir).and_then(|()| std::fs::write(&tmp, bytes)).and_then(|()| std::fs::rename(&tmp, path));
    written.map_err(|e| format!("{}: {e}", path.display()))
}

impl Store {
    /// The profiles of a `<userData>`; at first there is one, and what is on is its.
    pub fn open(user_data: &Path) -> Store {
        let dir = user_data.join("skin-profiles");
        let file = dir.join("profiles.json");
        let read = std::fs::read(&file).ok().and_then(|b| match serde_json::from_slice::<Index>(&b) {
            Ok(index) => Some(index),
            Err(e) => {
                LOG.error(format!("{}: {e}", file.display()));
                // (Kept beside: the next change writes a new one.)
                let _ = std::fs::rename(&file, dir.join("profiles.json.bad"));
                None
            }
        });
        let index = read.filter(|i| i.profiles.iter().any(|p| p.id == i.current)).unwrap_or_else(|| {
            let first = Profile { id: "first".into(), name: numbered(&[]) };
            Index { v: 1, current: first.id.clone(), switching: None, profiles: vec![first] }
        });
        Store { dir, index }
    }

    fn save(&self) -> Result<(), String> {
        write(&self.dir.join("profiles.json"), &self.index)
    }

    fn file(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    pub fn all(&self) -> &[Profile] {
        &self.index.profiles
    }

    pub fn current(&self) -> &str {
        &self.index.current
    }

    pub fn get(&self, id: &str) -> Result<&Profile, String> {
        self.index.profiles.iter().find(|p| p.id == id).ok_or_else(|| "This profile is gone.".into())
    }

    /// What a profile that isn't on holds.
    pub fn read(&self, id: &str) -> Result<Choices, String> {
        let file = self.file(&self.get(id)?.id);
        let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", file.display()))
    }

    /// Adds a profile that holds `choices`, not on yet. `name`: with a number after it when another is called that; none:
    /// the next `Profile <n>`.
    pub fn add(&mut self, name: Option<&str>, choices: &Choices) -> Result<Profile, String> {
        let name = match name.and_then(clean_name) {
            Some(name) => free(&self.index.profiles, &name),
            None => numbered(&self.index.profiles),
        };
        let now = ppo_skins::library::now_ms();
        let id = (now..).map(|n| format!("{n:x}")).find(|id| self.get(id).is_err()).unwrap_or_default();
        write(&self.file(&id), choices)?;
        let profile = Profile { id, name };
        self.index.profiles.push(profile.clone());
        self.save()?;
        Ok(profile)
    }

    /// Also with a number after it when another one is called that.
    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), String> {
        self.get(id)?;
        let others: Vec<Profile> = self.index.profiles.iter().filter(|p| p.id != id).cloned().collect();
        if let (Some(name), Some(p)) = (clean_name(name), self.index.profiles.iter_mut().find(|p| p.id == id)) {
            p.name = free(&others, &name);
        }
        self.save()
    }

    /// Removes a profile that isn't on.
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        if self.get(id)?.id == self.index.current {
            return Err("This profile is on.".into());
        }
        self.index.profiles.retain(|p| p.id != id);
        self.save()?;
        let _ = std::fs::remove_file(self.file(id));
        Ok(())
    }

    /// Before `id` goes on: `was`, what is on now, is kept as the current one's. From here on `id` is to be finished, also
    /// when the launcher is closed halfway ([`Store::unfinished`]).
    pub fn begin(&mut self, id: &str, was: &Choices) -> Result<(), String> {
        self.get(id)?;
        write(&self.file(&self.index.current), was)?;
        self.index.switching = Some(id.to_owned());
        self.save()
    }

    pub fn finish(&mut self) -> Result<(), String> {
        if let Some(id) = self.index.switching.take() {
            self.index.current = id;
        }
        self.save()
    }

    /// The profile that was being turned on when the launcher was closed.
    pub fn unfinished(&self) -> Option<&str> {
        self.index.switching.as_deref().filter(|id| self.get(id).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ppo-profiles-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn with_pack(name: &str) -> Choices {
        Choices { textures: vec![ppo_skins::texture_packs::PackId { folder: "RSBE01-pplus".into(), name: name.into() }], ..Choices::default() }
    }

    #[test]
    fn profiles_are_added_named_and_removed() {
        let dir = temp_dir("store");
        let mut s = Store::open(&dir);
        assert_eq!((s.all().len(), s.all()[0].name.as_str(), s.current()), (1, "Profile 1", "first"));
        // Only reading it writes nothing.
        assert!(!dir.join("skin-profiles").exists());
        let second = s.add(None, &with_pack("a")).unwrap();
        let named = s.add(Some("  Retro\n "), &Choices::default()).unwrap();
        let again = s.add(Some("retro"), &Choices::default()).unwrap();
        assert_eq!([&second, &named, &again].map(|p| p.name.as_str()), ["Profile 2", "Retro", "retro (2)"]);
        let copy = s.add(Some("Profile 1"), &Choices::default()).unwrap();
        assert_eq!(copy.name, "Profile 1 (2)");
        // A copy of the copy counts on, and a long name keeps to its length.
        assert_eq!(free(s.all(), "Profile 1 (2)"), "Profile 1 (3)");
        let long = "x".repeat(MAX_NAME);
        let all = [Profile { id: "l".into(), name: long.clone() }];
        assert_eq!(free(&all, &long), format!("{} (2)", "x".repeat(MAX_NAME - 4)));
        // Renamed to another's name, or to its own.
        s.rename(&copy.id, "RETRO").unwrap();
        assert_eq!(s.get(&copy.id).unwrap().name, "RETRO (3)");
        s.rename(&copy.id, "Retro (3)").unwrap();
        assert_eq!(s.get(&copy.id).unwrap().name, "Retro (3)");
        s.remove(&copy.id).unwrap();
        s.rename(&named.id, "Old").unwrap();
        s.rename(&again.id, "   ").unwrap();
        s.remove(&second.id).unwrap();
        assert!(s.remove("first").is_err() && s.remove(&second.id).is_err());
        assert!(!s.file(&second.id).exists());
        let s = Store::open(&dir);
        assert_eq!(s.all().iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Profile 1", "Old", "retro (2)"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_switch_the_launcher_was_closed_in_is_known() {
        let dir = temp_dir("switch");
        let mut s = Store::open(&dir);
        let next = s.add(None, &with_pack("theirs")).unwrap();
        s.begin(&next.id, &with_pack("mine")).unwrap();
        // Closed here: the last one's choices are safe, and the next is to be finished.
        let mut s = Store::open(&dir);
        assert_eq!((s.current(), s.unfinished()), ("first", Some(next.id.as_str())));
        assert_eq!((s.read("first").unwrap(), s.read(&next.id).unwrap()), (with_pack("mine"), with_pack("theirs")));
        s.finish().unwrap();
        let s = Store::open(&dir);
        assert_eq!((s.current(), s.unfinished()), (next.id.as_str(), None));
        // A damaged list is kept beside, and the first profile is there again.
        std::fs::write(dir.join("skin-profiles/profiles.json"), "{").unwrap();
        assert_eq!(Store::open(&dir).current(), "first");
        assert!(dir.join("skin-profiles/profiles.json.bad").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
