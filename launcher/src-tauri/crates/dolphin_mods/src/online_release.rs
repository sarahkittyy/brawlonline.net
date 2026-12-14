//! A mod plays online on its catalog game's newest release (docs/design/mod-releases.md section 8).
//! A release of a mod can keep the game keys of the one before (its codes and boot file the same)
//! and still change fighters: mm cannot tell the two apart and pairs them, and the match desyncs.
//! So Play, the queue and a switch to the game take a card of the newest release only, and the
//! games manager brings the update first.
//!
//! The port of `mods/online_release.ts`.

use serde::{Deserialize, Serialize};

use crate::types::ModBuild;

/// A catalog game's newest release, as the catalog has it now (games.ts `newestRelease`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogNewest {
    pub release: String,
    /// The card roots of its older releases (a player's own copy of one of those cards is an
    /// older release too).
    pub older_roots: Vec<String>,
}

/// Whether `build`, whose card is a release of mm's game from catalog game `catalog_id`, may play
/// it online. Null `newest`: the catalog could not be read, or has not the game, or mm's game is a
/// set release (`catalogRelease` in games.json); whatever is here plays, as before. A download of
/// the catalog game must be its newest release; a player's own copy plays unless its card is one
/// of the older releases'.
pub fn on_newest_release(build: &ModBuild, catalog_id: &str, newest: Option<&CatalogNewest>) -> bool {
    let Some(newest) = newest else {
        return true;
    };
    if let Some(own) = build.catalog_id.as_deref().filter(|c| !c.is_empty()) {
        return own != catalog_id || build.catalog_release.as_deref() == Some(newest.release.as_str());
    }
    let root = build.parts.as_ref().and_then(|p| p.as_ref()).and_then(|p| p.sd_card.as_ref()).and_then(|r| r.as_deref());
    match root.filter(|r| !r.is_empty()) {
        None => true,
        Some(root) => !newest.older_roots.iter().any(|r| r == root),
    }
}

/// The player's games in the order Play, the queue, a game switch and a replay take a mod's card
/// from: the catalog's downloads first (the card every other player of the release has), then the
/// games the player added themselves, each in the list's order. Bug #568: a REX the player had
/// added in October, whose Mythra files were not REX's (a 4.5 MB FitMythra.pac, too big for the
/// fighter heap: every game with Mythra froze on the load screen), was ahead of REX from our store
/// in the list, so the store's REX they downloaded later never played.
pub fn catalog_games_first<T: Clone>(builds: &[T], catalog_id: impl Fn(&T) -> Option<&str>) -> Vec<T> {
    let has = |b: &T| catalog_id(b).is_some_and(|c| !c.is_empty());
    builds.iter().filter(|b| has(b)).chain(builds.iter().filter(|b| !has(b))).cloned().collect()
}

/// [`catalog_games_first`] of builds.
pub fn catalog_builds_first(builds: &[ModBuild]) -> Vec<ModBuild> {
    catalog_games_first(builds, |b| b.catalog_id.as_deref())
}
