//! semver 7.7.4 as electron-updater uses it (not loose): `parse`, `new SemVer` with its error
//! texts, `compare` (so `eq`, `gt`, `lt`).

use super::js_value::JsValue;
use ppo_common::js;
use std::cmp::Ordering;

const MAX_LENGTH: usize = 256;
const MAX_SAFE_INTEGER: f64 = 9007199254740991.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Identifier {
    Number(f64),
    Text(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct SemVer {
    pub major: f64,
    pub minor: f64,
    pub patch: f64,
    pub prerelease: Vec<Identifier>,
    pub build: Vec<String>,
    /// `version`: without the build.
    pub version: String,
}

fn typeof_name(v: &JsValue) -> &'static str {
    match v {
        JsValue::Undefined => "undefined",
        JsValue::Bool(_) => "boolean",
        JsValue::Number(_) => "number",
        JsValue::String(_) => "string",
        _ => "object",
    }
}

fn numeric_identifier(s: &str) -> bool {
    s == "0" || (!s.is_empty() && s.as_bytes()[0] != b'0' && s.bytes().all(|b| b.is_ascii_digit()))
}

fn letter_dash_number(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn prerelease_identifier(s: &str) -> bool {
    // NONNUMERICIDENTIFIER (\d*[a-zA-Z-][a-zA-Z0-9-]*) or NUMERICIDENTIFIER.
    numeric_identifier(s) || (letter_dash_number(s) && s.bytes().any(|b| b.is_ascii_alphabetic() || b == b'-'))
}

impl SemVer {
    /// `new SemVer(version)`: the TypeError's message on failure.
    pub fn new(version: &JsValue) -> Result<SemVer, String> {
        let JsValue::String(version) = version else {
            return Err(format!("Invalid version. Must be a string. Got type \"{}\".", typeof_name(version)));
        };
        Self::from_str(version)
    }

    pub fn from_str(version: &str) -> Result<SemVer, String> {
        if js::length(version) > MAX_LENGTH {
            return Err(format!("version is longer than {MAX_LENGTH} characters"));
        }
        let invalid = || format!("Invalid Version: {version}");
        let s = js::trim(version);
        let s = s.strip_prefix('v').unwrap_or(s);
        let (rest, build) = match s.find('+') {
            Some(i) => (&s[..i], Some(&s[i + 1..])),
            None => (s, None),
        };
        let (main, pre) = match rest.find('-') {
            Some(i) => (&rest[..i], Some(&rest[i + 1..])),
            None => (rest, None),
        };
        let parts: Vec<&str> = main.split('.').collect();
        if parts.len() != 3 || !parts.iter().all(|p| numeric_identifier(p)) {
            return Err(invalid());
        }
        if let Some(pre) = pre {
            if !pre.split('.').all(prerelease_identifier) {
                return Err(invalid());
            }
        }
        if let Some(build) = build {
            if !build.split('.').all(letter_dash_number) {
                return Err(invalid());
            }
        }
        let num = |p: &str| p.parse::<f64>().unwrap_or(f64::INFINITY);
        let (major, minor, patch) = (num(parts[0]), num(parts[1]), num(parts[2]));
        if major > MAX_SAFE_INTEGER {
            return Err("Invalid major version".into());
        }
        if minor > MAX_SAFE_INTEGER {
            return Err("Invalid minor version".into());
        }
        if patch > MAX_SAFE_INTEGER {
            return Err("Invalid patch version".into());
        }
        let prerelease: Vec<Identifier> = pre
            .map(|pre| {
                pre.split('.')
                    .map(|id| {
                        if id.bytes().all(|b| b.is_ascii_digit()) {
                            let n = num(id);
                            if n < MAX_SAFE_INTEGER {
                                return Identifier::Number(n);
                            }
                        }
                        Identifier::Text(id.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut version = format!("{}.{}.{}", js::number_to_string(major), js::number_to_string(minor), js::number_to_string(patch));
        if !prerelease.is_empty() {
            let ids: Vec<String> = prerelease
                .iter()
                .map(|i| match i {
                    Identifier::Number(n) => js::number_to_string(*n),
                    Identifier::Text(t) => t.clone(),
                })
                .collect();
            version = format!("{version}-{}", ids.join("."));
        }
        Ok(SemVer { major, minor, patch, prerelease, build: build.map(|b| b.split('.').map(str::to_string).collect()).unwrap_or_default(), version })
    }

    /// `semver.parse(value)`.
    pub fn parse(value: &JsValue) -> Option<SemVer> {
        Self::new(value).ok()
    }

    pub fn compare(&self, other: &SemVer) -> Ordering {
        if self.version == other.version {
            return Ordering::Equal;
        }
        self.major
            .partial_cmp(&other.major)
            .unwrap_or(Ordering::Equal)
            .then(self.minor.partial_cmp(&other.minor).unwrap_or(Ordering::Equal))
            .then(self.patch.partial_cmp(&other.patch).unwrap_or(Ordering::Equal))
            .then_with(|| self.compare_pre(other))
    }

    fn compare_pre(&self, other: &SemVer) -> Ordering {
        match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
            (false, true) => return Ordering::Less,
            (true, false) => return Ordering::Greater,
            (true, true) => return Ordering::Equal,
            _ => {}
        }
        let mut i = 0;
        loop {
            match (self.prerelease.get(i), other.prerelease.get(i)) {
                (None, None) => return Ordering::Equal,
                (Some(_), None) => return Ordering::Greater,
                (None, Some(_)) => return Ordering::Less,
                (Some(a), Some(b)) if a == b => {}
                (Some(a), Some(b)) => return compare_identifiers(a, b),
            }
            i += 1;
        }
    }
}

fn compare_identifiers(a: &Identifier, b: &Identifier) -> Ordering {
    let text = |i: &Identifier| match i {
        Identifier::Number(n) => js::number_to_string(*n),
        Identifier::Text(t) => t.clone(),
    };
    if let (Identifier::Number(x), Identifier::Number(y)) = (a, b) {
        return x.partial_cmp(y).unwrap_or(Ordering::Equal);
    }
    let (sa, sb) = (text(a), text(b));
    let anum = !sa.is_empty() && sa.bytes().all(|c| c.is_ascii_digit());
    let bnum = !sb.is_empty() && sb.bytes().all(|c| c.is_ascii_digit());
    if anum && bnum {
        let (x, y) = (sa.parse::<f64>().unwrap_or(0.0), sb.parse::<f64>().unwrap_or(0.0));
        return if x == y { Ordering::Equal } else if x < y { Ordering::Less } else { Ordering::Greater };
    }
    if sa == sb {
        Ordering::Equal
    } else if anum && !bnum {
        Ordering::Less
    } else if bnum && !anum {
        Ordering::Greater
    } else {
        js::compare(&sa, &sb)
    }
}

/// `semver.lt(a, b)`: the TypeError's message when either is no version.
pub fn lt(a: &JsValue, b: &JsValue) -> Result<bool, String> {
    let a = SemVer::new(a)?;
    let b = SemVer::new(b)?;
    Ok(a.compare(&b) == Ordering::Less)
}
