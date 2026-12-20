//! What a check of a mod says (docs/design/skins-library.md §10.3). Every kind of mod (costumes now;
//! music, stages, menus, Dolphin texture packs later) is checked by its own verifier and answers the
//! same [`Report`], so the launcher, the packaging CLI and the catalog read one shape:
//!
//! - [`Verdict::Safe`]: fine online. A client-side copy changes nothing another machine computes, and
//!   the file may go into the catalog.
//! - [`Verdict::OfflineOnly`]: the game loads it, but online it could change the match on this
//!   machine alone (a costume whose skeleton is not the stock one moves hitboxes) or not fit what
//!   online play has room for. Never used online, never in the catalog.
//! - [`Verdict::Refused`]: not loaded at all (damaged, out of bounds, not what it says it is).

use serde::Serialize;

/// The kinds of mod the tool knows. Only `Costume` is verified today; the others are named so the
/// report and the bundle already have a place for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// `pf/fighter/<folder>/Fit<Name><NN>.pac`.
    Costume,
    /// A BRSTM song (`pf/sound/strm/`).
    Music,
    /// A stage's `.pac` / `.rel` (`pf/stage/`).
    Stage,
    /// A menu's files (`pf/menu2/`, `pf/system/`).
    Menu,
    /// Dolphin's own texture replacements (`tex1_WxH_<hash>_<fmt>.png`): never part of the game's
    /// memory, so always client-side safe.
    DolphinTextures,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    Safe,
    OfflineOnly,
    Refused,
}

/// One thing a verifier found that keeps a mod from being [`Verdict::Safe`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// Stable code (the page shows a message per code): "skeleton", "tooLarge", "structure", ...
    pub code: String,
    /// What exactly, for logs and the admin's report (not shown to players as is).
    pub detail: String,
    pub verdict: Verdict,
}

impl Finding {
    pub fn new(code: &str, detail: impl Into<String>, verdict: Verdict) -> Finding {
        Finding { code: code.to_owned(), detail: detail.into(), verdict }
    }
}

/// A verifier's answer for one file (or one set of files) of a mod.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub kind: Kind,
    /// The file's path in what was read.
    pub path: String,
    pub verdict: Verdict,
    pub findings: Vec<Finding>,
    /// What was measured (sizes, bones, ...), per kind.
    pub facts: serde_json::Map<String, serde_json::Value>,
}

impl Report {
    pub fn new(kind: Kind, path: impl Into<String>) -> Report {
        Report { kind, path: path.into(), verdict: Verdict::Safe, findings: Vec::new(), facts: serde_json::Map::new() }
    }

    /// Adds a finding; the verdict is the worst one found.
    pub fn find(&mut self, finding: Finding) {
        self.verdict = self.verdict.max(finding.verdict);
        self.findings.push(finding);
    }

    pub fn fact(&mut self, key: &str, value: impl Into<serde_json::Value>) {
        self.facts.insert(key.to_owned(), value.into());
    }
}

/// Dolphin's texture replacement names: `tex1_<w>x<h>_<hash>[_<tlut hash>]_<format>.png`.
pub fn is_dolphin_texture(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    name.starts_with("tex1_") && name.ends_with(".png") && name.split('_').nth(1).is_some_and(|wh| wh.contains('x'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worst_finding_decides() {
        let mut r = Report::new(Kind::Costume, "FitMario.pac");
        assert_eq!(r.verdict, Verdict::Safe);
        r.find(Finding::new("tooLarge", "1.2 MB", Verdict::OfflineOnly));
        assert_eq!(r.verdict, Verdict::OfflineOnly);
        r.find(Finding::new("structure", "bad ARC", Verdict::Refused));
        r.find(Finding::new("skeleton", "bone 3", Verdict::OfflineOnly));
        assert_eq!(r.verdict, Verdict::Refused);
        assert_eq!(serde_json::to_value(&r).unwrap()["verdict"], "refused");
    }

    #[test]
    fn knows_dolphin_texture_packs() {
        assert!(is_dolphin_texture("x/tex1_512x512_m_6e4b790dbef003a1_14.png"));
        assert!(!is_dolphin_texture("render/stock.png"));
    }
}
