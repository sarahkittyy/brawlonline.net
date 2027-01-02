//! What a profile (ppo-profiles, docs/design/skin-profiles.md) keeps of the skins: which are on, where, and what the
//! others see. The skins themselves are in the library, once, whichever profiles have them on.

use super::*;

/// What the player chose for a skin.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SkinChoice {
    pub sha256: String,
    /// [`LibrarySkin::file_sha256`]: a check under newer rules may keep the skin as another file ([`Library::recheck`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_sha256: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub enabled: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub replaces: BTreeMap<String, u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback: Option<u32>,
}

impl SkinChoice {
    /// It is on in some build.
    pub fn on(&self) -> bool {
        self.enabled || !self.replaces.is_empty()
    }
}

impl Library {
    /// What is chosen now, for the skins that have something chosen.
    pub fn choices(&self) -> Vec<SkinChoice> {
        let of = |s: &LibrarySkin| SkinChoice {
            sha256: s.sha256.clone(),
            file_sha256: s.file_sha256.clone(),
            enabled: s.enabled,
            replaces: s.replaces.clone(),
            fallback: s.fallback,
        };
        self.skins.iter().map(of).filter(|c| c.on() || c.fallback.is_some()).collect()
    }

    /// The skin that is kept as `sha256`, or was before it was made again, else the one made of the same file.
    pub fn find(&self, sha256: &str, file_sha256: Option<&str>) -> Option<&LibrarySkin> {
        let same_file = |s: &&LibrarySkin| file_sha256.is_some() && s.file_sha256.as_deref() == file_sha256;
        let was = |s: &&LibrarySkin| s.was.iter().any(|w| w == sha256);
        self.get(sha256).or_else(|| self.skins.iter().find(was)).or_else(|| self.skins.iter().find(same_file))
    }

    /// Exactly `choices`: every other skin is off. (Those no longer here, or that can't be used, are left out.)
    pub fn choose(&mut self, choices: &[SkinChoice]) -> Result<(), String> {
        let mut of: BTreeMap<String, &SkinChoice> = BTreeMap::new();
        for c in choices {
            if let Some(s) = self.find(&c.sha256, c.file_sha256.as_deref()) {
                of.insert(s.sha256.clone(), c);
            }
        }
        let mut left = MAX_SKINS_ON;
        for s in &mut self.skins {
            let c = of.get(&s.sha256);
            let on = c.is_some_and(|c| c.enabled) && s.checks.usable() && left > 0;
            left -= usize::from(on);
            s.fallback = c.and_then(|c| c.fallback);
            s.replaces = c.filter(|_| s.checks.usable()).map(|c| c.replaces.clone()).unwrap_or_default();
            if !on {
                s.replaces.remove(PPLUS);
                (s.slot, s.file_no) = (None, None);
            }
            s.enabled = on;
        }
        self.save()
    }

    /// `choices` on top of what is on: a costume's place goes to theirs. Answers the names of the skins that there was
    /// no room for.
    pub fn choose_too(&mut self, choices: &[SkinChoice], card: &Path) -> Result<Vec<String>, String> {
        let mut left_off = Vec::new();
        for c in choices {
            let Some(skin) = self.find(&c.sha256, c.file_sha256.as_deref()).cloned() else { continue };
            let extra = c.enabled && !c.replaces.contains_key(PPLUS);
            let mut fits = skin.checks.usable();
            if fits && extra && !(skin.enabled && !skin.replaces.contains_key(PPLUS)) {
                fits = self.extra_room(card).get(&skin.sha256) != Some(&0) && self.set_enabled(&skin.sha256, true).is_ok();
            }
            if fits {
                fits = c.replaces.iter().all(|(build, no)| self.set_replace(&skin.sha256, build, Some(*no)).is_ok());
            }
            if c.fallback.is_some() {
                self.set_fallback(&skin.sha256, c.fallback)?;
            }
            if !fits {
                left_off.push(skin.name);
            }
        }
        Ok(left_off)
    }
}
