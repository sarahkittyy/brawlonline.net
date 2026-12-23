//! Which Project+ release a player's SD card is on. P+ writes no version on the
//! card that tells its releases apart (info.xml says "3.2" on both v3.2.0 and v3.2.1), so a card is
//! known by the sha256 of its /Project+/NETPLAY.GCT, the netplay codeset every release changes (and of
//! /Project+/NETBOOST.GCT, the codes the netplay boot loads after it, where the list has it).
//! data/pplus_build_fingerprints.json lists every release of P+'s GitHub repository (made from
//! its releases' cards).
//!
//! Play refuses a card on another release than the launcher's (bug report #74, 2026-10-21: a player
//! had made their P+ v3.1.5-2601 folder the game files folder, and every game desynced): the player
//! is offered the launcher's release instead (pplus_release replaceProjectPlusCard). A card whose codes
//! are no release's is refused the same way: the community's own builds of P+ (2026-12: SG Build, whose
//! info.xml says "3.2" too) change codes, stages and fighters, and the server cannot tell their players
//! from P+'s, so they met P+ players in every queue.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::InstallResult;
use crate::fsx::{blocking, sha256_hex};
use ppo_brawl_assets::fat32::FatImage;
use serde::Deserialize;
use std::sync::OnceLock;

/// The fingerprints of P+'s releases.
const BUILDS: &str = include_str!("../data/pplus_build_fingerprints.json");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PPlusBuild {
    /// P+'s release tag ("v3.1.5-2601").
    pub release: String,
    pub published_at: String,
    /// sha256 of the card's /Project+/NETPLAY.GCT.
    pub netplay_gct: String,
    /// sha256 of the card's /Project+/NETBOOST.GCT; `None`: not looked at (only the pinned release's is).
    #[serde(default)]
    pub netboost_gct: Option<String>,
    /// info.xml's <version>, as P+ wrote it ("3.2").
    pub info_version: Option<String>,
}

pub const PPLUS_PROBE_PATH: &str = "/Project+/NETPLAY.GCT";
pub const PPLUS_NETBOOST_PATH: &str = "/Project+/NETBOOST.GCT";
pub const PPLUS_INFO_PATH: &str = "/Project+/info.xml";

/// `PPLUS_BUILDS`.
pub fn pplus_builds() -> &'static [PPlusBuild] {
    static PARSED: OnceLock<Vec<PPlusBuild>> = OnceLock::new();
    PARSED.get_or_init(|| serde_json::from_str(BUILDS).expect("pplus_build_fingerprints.json"))
}

/// JavaScript's `\s`.
fn is_js_space(c: char) -> bool {
    ppo_common::js::is_white_space(c)
}

/// `text` without `prefix` at its start, ASCII letters compared without case (the regular
/// expression's `i` flag, which outside the `u` mode pairs no other letter with an ASCII one).
fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &text[prefix.len()..])
}

/// info.xml's <version> ("3.2"), or `None`: `/<version>\s*([^<\s]+)\s*<\/version>/i`.
pub fn read_info_version(xml: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(xml);
    for (at, _) in text.char_indices() {
        let Some(rest) = strip_prefix_ignore_case(&text[at..], "<version>") else {
            continue;
        };
        let rest = rest.trim_start_matches(is_js_space);
        let end = rest.find(|c: char| c == '<' || is_js_space(c)).unwrap_or(rest.len());
        if end == 0 {
            continue;
        }
        let after = rest[end..].trim_start_matches(is_js_space);
        if strip_prefix_ignore_case(after, "</version>").is_some() {
            return Some(rest[..end].to_owned());
        }
    }
    None
}

/// `parseInt(s, 10)`.
fn parse_int(s: &str) -> f64 {
    let s = s.trim_start_matches(is_js_space);
    let (negative, digits) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    if end == 0 {
        return f64::NAN;
    }
    let value: f64 = digits[..end].parse().unwrap_or(f64::NAN);
    if negative {
        -value
    } else {
        value
    }
}

/// `v.replace(/^v/i, "").split(/[.-]/).map((s) => parseInt(s, 10))`.
fn version_numbers(version: &str) -> Vec<f64> {
    let version = version.strip_prefix(['v', 'V']).unwrap_or(version);
    version.split(['.', '-']).map(parse_int).collect()
}

/// -1, 0 or 1 as version `a` ("3.1.5") is older than, the same as or newer than `b`, by number.
pub fn compare_versions(a: &str, b: &str) -> i32 {
    let pa = version_numbers(a);
    let pb = version_numbers(b);
    for i in 0..pa.len().max(pb.len()) {
        let number = |list: &[f64]| list.get(i).copied().filter(|n| !n.is_nan()).unwrap_or(0.0);
        let (x, y) = (number(&pa), number(&pb));
        if x != y {
            return if x < y { -1 } else { 1 };
        }
    }
    0
}

/// What [`other_project_plus_build`] calls a card whose codes are no release's (a regional build, a
/// player's own codes): the page words it (pplus_build_dialog.tsx `CUSTOM_BUILD`), and the card is kept
/// as `sd (Project+ custom).raw`.
pub const CUSTOM_PPLUS_BUILD: &str = "custom";

/// `build` ([`other_project_plus_build`]'s answer) in a sentence: "Project+ v3.1.5", "a custom build".
pub fn pplus_build_name(build: &str) -> String {
    if build == CUSTOM_PPLUS_BUILD {
        "a custom build".to_owned()
    } else {
        format!("Project+ {build}")
    }
}

/// The Project+ release `card` is on when it is not `release`, the one the launcher plays, else `None`.
/// A card whose NETPLAY.GCT is a release's own is that release (the first of those that share it:
/// v3.1.5-2601 has v3.1.5's game files). Any other NETPLAY.GCT, or a NETBOOST.GCT that is not
/// `release`'s, is no release: named by info.xml's version when that is older than `release`'s ("v3.1"),
/// else [`CUSTOM_PPLUS_BUILD`]. A card that cannot be read, or has no NETPLAY.GCT, is left to the other
/// checks (`None`).
///
/// `builds`: `None` is [`pplus_builds`].
pub async fn other_project_plus_build(card: &str, release: &str, builds: Option<&[PPlusBuild]>) -> Option<String> {
    let builds = builds.unwrap_or_else(|| pplus_builds());
    let card = card.to_owned();
    type CardFiles = (Vec<u8>, Option<Vec<u8>>, Option<Vec<u8>>);
    let read = blocking(move || -> InstallResult<CardFiles> {
        let mut image = FatImage::open(&card)?;
        let gct = image.read_file(PPLUS_PROBE_PATH)?;
        let boost = if image.exists(PPLUS_NETBOOST_PATH)? { Some(image.read_file(PPLUS_NETBOOST_PATH)?) } else { None };
        let info = if image.exists(PPLUS_INFO_PATH)? { Some(image.read_file(PPLUS_INFO_PATH)?) } else { None };
        Ok((gct, boost, info))
    })
    .await;
    let (gct, boost, info) = read.ok()?;
    // a release we have no fingerprint of (a test override): nothing to compare
    let ours = builds.iter().find(|b| b.release == release)?;
    let hash = sha256_hex(&gct);
    let mut same: Vec<&PPlusBuild> = builds.iter().filter(|b| b.netplay_gct == hash).collect();
    if same.iter().any(|b| b.release == release) {
        let boost = boost.map(|boost| sha256_hex(&boost));
        let own_boost = ours.netboost_gct.is_some() && boost != ours.netboost_gct;
        return own_boost.then(|| CUSTOM_PPLUS_BUILD.to_owned());
    }
    if !same.is_empty() {
        // (localeCompare of two dates as "2025-10-12": the order of their characters)
        same.sort_by(|a, b| a.published_at.cmp(&b.published_at));
        return Some(same[0].release.clone());
    }
    let info_version = info.and_then(|info| read_info_version(&info)).filter(|version| !version.is_empty());
    match (info_version, ours.info_version.as_deref().filter(|version| !version.is_empty())) {
        (Some(info_version), Some(ours_version)) if compare_versions(&info_version, ours_version) < 0 => {
            Some(format!("v{}", info_version.strip_prefix(['v', 'V']).unwrap_or(&info_version)))
        }
        _ => Some(CUSTOM_PPLUS_BUILD.to_owned()),
    }
}
