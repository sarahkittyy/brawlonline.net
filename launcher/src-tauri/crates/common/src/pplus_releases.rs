//! common/pplus_releases.ts.
//!
//! Which Project+ release a replay was recorded on (docs/design/pplus-versions.md). A replay only
//! plays as it was played on the same release's game files: v3.2.1 changed the codeset, fighters and
//! stages, so a v3.2.0 game run on v3.2.1's card is refused or plays differently.
//!
//! Recordings carry it in INFO `build.pplus` (from the launcher's installed release). Older ones
//! don't: their `build.dolphin` is the launcher build that recorded them, `v0.1.<CI run number>`,
//! and the launcher moved from v3.2.0 to v3.2.1 between run 89 and run 90 (afda0da8, 5e41bf9e). A
//! development build writes a commit hash there: its release is unknown.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::js;
use serde_json::Value;
use std::cmp::Ordering;

/// The last launcher build (CI run) that played Project+ v3.2.0.
const LAST_V3_2_0_BUILD: f64 = 89.0;

/// Takes 1 to `max` ASCII digits off the front of `s`.
fn digits(s: &[u8], max: usize) -> Option<&[u8]> {
    let n = s.iter().take_while(|b| b.is_ascii_digit()).count();
    if n == 0 || n > max {
        None
    } else {
        Some(&s[n..])
    }
}

/// `/^v\d{1,3}\.\d{1,3}(\.\d{1,3})?([a-z][0-9a-z]{0,8})?$/.test(s)`.
pub fn is_pplus_release_str(s: &str) -> bool {
    let Some(rest) = s.as_bytes().strip_prefix(b"v") else {
        return false;
    };
    let Some(rest) = digits(rest, 3) else {
        return false;
    };
    let Some(rest) = rest.strip_prefix(b".") else {
        return false;
    };
    let Some(mut rest) = digits(rest, 3) else {
        return false;
    };
    if let Some(after_dot) = rest.strip_prefix(b".") {
        match digits(after_dot, 3) {
            Some(after) => rest = after,
            None => return false,
        }
    }
    match rest.split_first() {
        None => true,
        Some((first, more)) => {
            first.is_ascii_lowercase() && more.len() <= 8 && more.iter().all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
        }
    }
}

/// `isPPlusRelease` of a value of any type: a text that is a release name.
pub fn is_pplus_release(s: &Value) -> bool {
    s.as_str().is_some_and(is_pplus_release_str)
}

/// A replay's P+ release from its INFO `build`, or `None` when it is unknown (a development build).
/// `pplus` and `dolphin` are `build.pplus` and `build.dolphin` when they are texts (the TypeScript
/// takes any value and uses only texts).
pub fn replay_pplus_release(pplus: Option<&str>, dolphin: Option<&str>) -> Option<String> {
    if let Some(pplus) = pplus.filter(|p| is_pplus_release_str(p)) {
        return Some(pplus.to_owned());
    }
    // /^v0\.1\.(\d{1,6})$/
    let run = dolphin?.strip_prefix("v0.1.")?;
    if run.is_empty() || run.len() > 6 || !run.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // (Builds from 90 on write build.pplus once they have it; until then they played v3.2.1.)
    let run: f64 = run.parse().ok()?;
    Some(if run <= LAST_V3_2_0_BUILD { "v3.2.0" } else { "v3.2.1" }.to_owned())
}

/// A release as the launcher shows it: with its "v" ("Project+ v3.2.0").
pub fn pplus_release_label(release: &str) -> String {
    if release.starts_with('v') {
        release.to_owned()
    } else {
        format!("v{release}")
    }
}

/// `parseInt(x, 10) || 0`.
fn parse_int_or_zero(x: &str) -> f64 {
    let x = js::trim_start(x);
    let (negative, x) = match x.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, x.strip_prefix('+').unwrap_or(x)),
    };
    let n = x.bytes().take_while(u8::is_ascii_digit).count();
    if n == 0 {
        return 0.0;
    }
    let value: f64 = x[..n].parse().unwrap_or(0.0);
    if value == 0.0 {
        // -0 || 0 is 0.
        0.0
    } else if negative {
        -value
    } else {
        value
    }
}

fn parts(r: &str) -> Vec<f64> {
    r.strip_prefix('v').unwrap_or(r).split('.').map(parse_int_or_zero).collect()
}

/// Orders releases: negative when `a` is older than `b`. The number `comparePPlusReleases` gives: the
/// difference of the first numbers that differ, else `a.localeCompare(b)` as -1, 0 or 1.
///
/// `localeCompare` is the system's language's order of texts. For texts of `.`, digits and lowercase
/// English letters, which every release name is, that is the order of their characters, and that is
/// what this gives for any text (see PORT_NOTES.md).
pub fn compare_pplus_releases(a: &str, b: &str) -> f64 {
    let pa = parts(a);
    let pb = parts(b);
    for i in 0..pa.len().max(pb.len()) {
        let d = pa.get(i).copied().unwrap_or(0.0) - pb.get(i).copied().unwrap_or(0.0);
        if d != 0.0 {
            return d;
        }
    }
    match crate::intl::locale_compare(a, b) {
        Ordering::Less => -1.0,
        Ordering::Equal => 0.0,
        Ordering::Greater => 1.0,
    }
}

/// [`compare_pplus_releases`] for `sort_by` (as `sort(comparePPlusReleases)` reads the number: below
/// zero before, above zero after, anything else equal; both sorts keep equal items in their order).
pub fn pplus_release_order(a: &str, b: &str) -> Ordering {
    let d = compare_pplus_releases(a, b);
    if d < 0.0 {
        Ordering::Less
    } else if d > 0.0 {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// dolphin/install/pplus_versions.test.ts, "replayPPlusRelease".
    #[test]
    fn takes_build_pplus_else_the_launcher_build_that_recorded_it() {
        assert_eq!(replay_pplus_release(Some("v3.2.1"), Some("v0.1.50")).as_deref(), Some("v3.2.1"));
        assert_eq!(replay_pplus_release(None, Some("v0.1.70")).as_deref(), Some("v3.2.0"));
        assert_eq!(replay_pplus_release(None, Some("v0.1.89")).as_deref(), Some("v3.2.0"));
        assert_eq!(replay_pplus_release(None, Some("v0.1.90")).as_deref(), Some("v3.2.1"));
        assert_eq!(replay_pplus_release(None, Some("v0.1.120")).as_deref(), Some("v3.2.1"));
        // A development build (a commit hash): unknown.
        assert_eq!(replay_pplus_release(None, Some("ec0a8220")), None);
        assert_eq!(replay_pplus_release(Some("3.2.0; rm -rf"), Some("x")), None);
    }

    /// tests/golden/pplus_releases.json.
    #[test]
    fn golden_pplus_releases() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/pplus_releases.json")).unwrap();
        let names = golden["isPPlusRelease"].as_array().unwrap();
        for case in names {
            crate::assert_json_eq!(json!(is_pplus_release(&case["s"])), case["out"], "{case}");
            if let Some(s) = case["s"].as_str() {
                crate::assert_json_eq!(json!(pplus_release_label(s)), case["label"], "{case}");
            }
        }
        let builds = golden["replayPPlusRelease"].as_array().unwrap();
        for case in builds {
            let got = replay_pplus_release(case["build"]["pplus"].as_str(), case["build"]["dolphin"].as_str());
            crate::assert_json_eq!(json!(got), case["out"], "{case}");
        }
        let pairs = golden["comparePPlusReleases"].as_array().unwrap();
        for case in pairs {
            let (a, b) = (case["a"].as_str().unwrap(), case["b"].as_str().unwrap());
            assert_eq!(compare_pplus_releases(a, b), case["out"].as_f64().unwrap(), "{case}");
        }
        // Same numbers, other letters: localeCompare's order in the language the file was made in.
        let locale = golden["locale"][0]["locale"].as_str().unwrap();
        if crate::intl::default_locale() == locale {
            let pairs = golden["localeCompare"].as_array().unwrap();
            assert!(pairs.len() > 500);
            for case in pairs {
                let (a, b) = (case["a"].as_str().unwrap(), case["b"].as_str().unwrap());
                assert_eq!(compare_pplus_releases(a, b), case["out"].as_f64().unwrap(), "{case}");
            }
        } else {
            eprintln!("localeCompare's pairs not compared: made in {locale}, this system's is {}", crate::intl::default_locale());
        }
        let sorts = golden["sort"].as_array().unwrap();
        for case in sorts {
            let mut names: Vec<&str> = case["names"].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect();
            names.sort_by(|a, b| pplus_release_order(a, b));
            crate::assert_json_eq!(json!(names), case["out"], "{case}");
        }
        assert!(
            names.len() >= 150 && builds.len() >= 60 && pairs.len() >= 1500 && sorts.len() >= 10,
            "{} {} {} {}",
            names.len(),
            builds.len(),
            pairs.len(),
            sorts.len()
        );
    }
}
