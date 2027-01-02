//! Melee's costumes made again by a launcher that makes them better (docs/design/melee-skins.md). A converted skin keeps
//! the file it was made from beside it, `<sha256>.melee`, and its entry says what made it. Where that isn't this launcher's
//! converter, the skin is made again and takes its own place: name, switch, slot and the player's own pictures stay.

use super::*;
use crate::art::KINDS;
use crate::melee;

const LOG: ppo_core::Scope = ppo_core::Scope::new("skins/library");

/// How many of a skin's earlier files are remembered.
const MAX_WAS: usize = 8;

/// A skin made again, not in the library yet.
pub struct Remade {
    /// The skin's SHA-256 as it is now.
    of: String,
    pac: Vec<u8>,
    checks: SkinChecks,
    /// Its portraits and icon drawn again, as files; none when they can't be.
    pictures: Option<[Vec<u8>; 3]>,
}

impl Library {
    /// Keeps what a Melee skin was made from.
    pub(super) fn keep_melee(&self, sha256: &str, path: &str, file: &[u8], costume: &melee::Costume) {
        let Some(at) = self.picture_path(sha256, MELEE_FILE) else { return };
        // (Without it the skin stays as it is.)
        let _ = costume.to_bytes(path, file).and_then(|b| std::fs::write(at, b).map_err(|e| e.to_string()));
    }

    /// The skins another converter made, whose file is there to make them again.
    pub fn outdated(&self) -> Vec<LibrarySkin> {
        let old = |s: &&LibrarySkin| s.made_by.as_deref() != Some(melee::MADE_BY) && self.picture_path(&s.sha256, MELEE_FILE).is_some_and(ppo_common::fs_stat::is_file);
        self.skins.iter().filter(old).cloned().collect()
    }

    /// Makes the [`outdated`](Library::outdated) skins again, which takes a while and changes nothing.
    pub fn make_again(&self, card: &Path) -> Vec<Remade> {
        let old = self.outdated();
        let Some(vol) = Some(()).filter(|()| !old.is_empty()).and_then(|()| Fat32Volume::open(card).ok()) else { return Vec::new() };
        let stock = self.stock(card);
        self.remake(&old, Some(&vol), &stock)
    }

    /// (`pub(crate)`: a test has a card of its own.)
    pub(crate) fn remake(&self, old: &[LibrarySkin], vol: Option<&Fat32Volume>, stock: &dyn Stock) -> Vec<Remade> {
        let made = on_some_cores(old, |_, skin| self.remade(skin, vol, stock));
        let mut out = Vec::new();
        for (skin, made) in old.iter().zip(made) {
            match made {
                Ok(made) => out.push(made),
                // (Tried again at the next start: the card or the disc may be the reason.)
                Err(e) => LOG.warn(format!("{:?} ({}) stays as it was made before: {e}", skin.name, &skin.sha256[..12])),
            }
        }
        out
    }

    fn remade(&self, skin: &LibrarySkin, vol: Option<&Fat32Volume>, stock: &dyn Stock) -> Result<Remade, String> {
        let fighter = by_cosmetic(skin.fighter).ok_or("no such fighter")?;
        let kept = self.picture_path(&skin.sha256, MELEE_FILE).ok_or("no file")?;
        let (path, pac, costume) = melee::Costume::from_bytes(&std::fs::read(kept).map_err(|e| e.to_string())?)?;
        // (On the costume it stands for already, which the others see. That may be one of the disc's, and wait for it.)
        let slot = u8::try_from(skin.base_slot).map_err(|e| e.to_string())?;
        let own = crate::costume_check::unpack(&stock.file(fighter.cosmetic, slot)?)?;
        let pac = costume.convert(&pac, &own, fighter.cosmetic)?;
        let (pac, report, base_slot) = prepare_for_card(&pac, &path, fighter, skin.base_slot, Some(stock));
        if base_slot != skin.base_slot {
            return Err("it would stand for another costume".into());
        }
        let checks = self.checks_of(vol, skin.kind, base_slot, &read_costume(&pac)?, &report);
        if !checks.usable() || (skin.checks.online() && !checks.online()) {
            return Err(format!("it would be {:?} ({})", report.verdict, checks.findings.join(", ")));
        }
        let image = |r: costume_render::Rgba| encode_png(&Image { width: r.width, height: r.height, rgba: r.rgba });
        let pictures = costume_render::render(&pac, fighter.name).map_err(String::from).and_then(|d| Ok([image(d.csp)?, image(d.stc)?, image(d.bp)?])).ok();
        Ok(Remade { of: skin.sha256.clone(), pac, checks, pictures })
    }

    /// Puts the skins made again in the place of what they were. Answers those that are another now: the SHA-256 before,
    /// and the one now. What they were stays on the disk until [`Library::sweep`], for a game that has just started with it.
    pub fn take_remade(&mut self, remade: Vec<Remade>) -> Result<Vec<(String, String)>, String> {
        let mut changed = Vec::new();
        for made in remade {
            // (Removed by the player while it was made.)
            let Some(i) = self.skins.iter().position(|s| s.sha256 == made.of) else { continue };
            let (old, sha) = (self.skins[i].clone(), sha256_hex(&made.pac));
            let mut new = old.clone();
            new.made_by = Some(melee::MADE_BY.into());
            if sha != old.sha256 {
                if let Some(other) = self.skins.iter_mut().find(|s| s.sha256 == sha) {
                    // It was brought in again since, and is here as it is made now: one of the two is enough.
                    if !other.enabled && other.replaces.is_empty() {
                        (other.enabled, other.replaces, other.fallback) = (old.enabled, old.replaces, old.fallback);
                    }
                    other.was.push(old.sha256.clone());
                    self.skins.remove(i);
                    changed.push((old.sha256, sha));
                    continue;
                }
                let failed = |e: std::io::Error| format!("Could not save the skin: {e}");
                std::fs::write(self.pac_path(&sha), &made.pac).map_err(failed)?;
                for kind in FILES_BESIDE {
                    if let (Some(from), Some(to)) = (self.picture_path(&old.sha256, kind), self.picture_path(&sha, kind)) {
                        if ppo_common::fs_stat::is_file(&from) {
                            std::fs::copy(from, to).map_err(failed)?;
                        }
                    }
                }
                new.sha256 = sha.clone();
                new.size = made.pac.len() as u64;
                new.was.push(old.sha256.clone());
                let over = new.was.len().saturating_sub(MAX_WAS);
                new.was.drain(..over);
            }
            new.checks = made.checks;
            let mut drawn = false;
            for (kind, png) in KINDS.iter().zip(made.pictures.iter().flatten()) {
                // (Those drawn of it, not those the player gave it, nor ones it has none of.)
                let is_drawn = new.custom.iter().any(|k| k == kind) && !new.given.iter().any(|k| k == kind);
                let Some(at) = self.picture_path(&sha, kind).filter(|_| is_drawn) else { continue };
                if std::fs::read(&at).is_ok_and(|have| have == *png) {
                    continue;
                }
                drawn |= std::fs::write(at, png).is_ok();
            }
            if drawn {
                new.pictures_at = Some(now_ms());
            }
            if drawn || sha != old.sha256 {
                changed.push((old.sha256, sha));
            }
            self.skins[i] = new;
        }
        self.save()?;
        Ok(changed)
    }

    /// Removes the files of what the skins were before they were made again.
    pub fn sweep(&self) {
        for was in self.skins.iter().flat_map(|s| &s.was).filter(|w| valid_sha(w) && self.get(w).is_none()) {
            self.remove_files(was);
        }
    }

    pub(super) fn remove_files(&self, sha256: &str) {
        let beside = FILES_BESIDE.iter().filter_map(|kind| self.picture_path(sha256, kind));
        for file in beside.chain([self.pac_path(sha256)]) {
            let _ = std::fs::remove_file(file);
        }
    }
}
