//! Node 20's `net.isIP`, `net.isIPv4` and `net.isIPv6` (lib/internal/net.js): the same patterns.
//! Not a file of the TypeScript.

use regex::Regex;
use std::sync::OnceLock;

// IPv4 Segment
const V4_SEG: &str = "(?:25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9][0-9]|[0-9])";
// IPv6 Segment
const V6_SEG: &str = "(?:[0-9a-fA-F]{1,4})";

fn v4_str() -> String {
    format!("(?:{V4_SEG}\\.){{3}}{V4_SEG}")
}

fn ipv4_reg() -> &'static Regex {
    static REG: OnceLock<Regex> = OnceLock::new();
    REG.get_or_init(|| Regex::new(&format!("^{}$", v4_str())).expect("a pattern"))
}

fn ipv6_reg() -> &'static Regex {
    static REG: OnceLock<Regex> = OnceLock::new();
    REG.get_or_init(|| {
        let v4 = v4_str();
        let v6 = V6_SEG;
        let pattern = format!(
            "^(?:\
             (?:{v6}:){{7}}(?:{v6}|:)|\
             (?:{v6}:){{6}}(?:{v4}|:{v6}|:)|\
             (?:{v6}:){{5}}(?::{v4}|(?::{v6}){{1,2}}|:)|\
             (?:{v6}:){{4}}(?:(?::{v6}){{0,1}}:{v4}|(?::{v6}){{1,3}}|:)|\
             (?:{v6}:){{3}}(?:(?::{v6}){{0,2}}:{v4}|(?::{v6}){{1,4}}|:)|\
             (?:{v6}:){{2}}(?:(?::{v6}){{0,3}}:{v4}|(?::{v6}){{1,5}}|:)|\
             (?:{v6}:){{1}}(?:(?::{v6}){{0,4}}:{v4}|(?::{v6}){{1,6}}|:)|\
             (?::(?:(?::{v6}){{0,5}}:{v4}|(?::{v6}){{1,7}}|:))\
             )(?:%[0-9a-zA-Z\\-.:]{{1,}})?$"
        );
        Regex::new(&pattern).expect("a pattern")
    })
}

pub fn is_ipv4(s: &str) -> bool {
    ipv4_reg().is_match(s)
}

pub fn is_ipv6(s: &str) -> bool {
    ipv6_reg().is_match(s)
}

/// 4, 6, or 0 for anything else.
pub fn is_ip(s: &str) -> u8 {
    if is_ipv4(s) {
        4
    } else if is_ipv6(s) {
        6
    } else {
        0
    }
}
