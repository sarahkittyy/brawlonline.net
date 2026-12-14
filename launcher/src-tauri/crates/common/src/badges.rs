//! common/badges.ts.
//!
//! Badges before a player's name and the icon an admin set in place of their primary main (docs/design/profiles.md
//! §10). Only `pp-admin` gives them; the server sends each as an icon id, and the launcher builds the icon's address
//! from it (`/v1/icons/<id>.png` on the accounts server). The server keeps the same places
//! (server/crates/common/src/badges.rs).

use crate::js;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Where a badge can show. A badge with no places listed shows in all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BadgePlace {
    Profile,
    Hover,
    Online,
    Chat,
    Leaderboard,
    Rooms,
}

pub const BADGE_PLACES: [BadgePlace; 6] = [
    BadgePlace::Profile,
    BadgePlace::Hover,
    BadgePlace::Online,
    BadgePlace::Chat,
    BadgePlace::Leaderboard,
    BadgePlace::Rooms,
];

impl BadgePlace {
    pub fn as_str(self) -> &'static str {
        match self {
            BadgePlace::Profile => "profile",
            BadgePlace::Hover => "hover",
            BadgePlace::Online => "online",
            BadgePlace::Chat => "chat",
            BadgePlace::Leaderboard => "leaderboard",
            BadgePlace::Rooms => "rooms",
        }
    }

    fn of(name: &str) -> Option<Self> {
        BADGE_PLACES.into_iter().find(|place| place.as_str() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameBadge {
    /// The icon's id.
    pub icon: String,
    /// The hover text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Where it shows; absent: everywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub places: Option<Vec<BadgePlace>>,
}

/// The most badges a player has (server: MAX_BADGES).
pub const MAX_BADGES: usize = 8;

/// An icon id: 20 hex digits (the start of the file's SHA-256).
pub fn is_icon_id(v: &Value) -> bool {
    v.as_str().is_some_and(is_icon_id_str)
}

/// [`is_icon_id`] of a text.
pub fn is_icon_id_str(v: &str) -> bool {
    v.len() == 20 && v.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// An icon's address on the accounts server (`base`: its URL, no trailing slash).
pub fn icon_url(base: &str, id: &str) -> String {
    format!("{base}/v1/icons/{id}.png")
}

/// Badges as the server sends them, checked: bad entries are dropped, unknown places too.
pub fn parse_badges(v: &Value) -> Option<Vec<NameBadge>> {
    let list = v.as_array()?;
    let mut out: Vec<NameBadge> = Vec::new();
    for b in list.iter().take(MAX_BADGES) {
        let Some(icon) = b.get("icon").filter(|_| b.is_object()).and_then(Value::as_str).filter(|id| is_icon_id_str(id)) else {
            continue;
        };
        let mut badge = NameBadge { icon: icon.to_owned(), label: None, places: None };
        if let Some(label) = b.get("label").and_then(Value::as_str).filter(|label| !label.is_empty()) {
            // 60 UTF-16 units, as `slice(0, 60)` counts.
            badge.label = Some(js::slice(label, 0, Some(60)));
        }
        if let Some(places) = b.get("places").and_then(Value::as_array) {
            badge.places = Some(places.iter().filter_map(|p| p.as_str().and_then(BadgePlace::of)).collect());
        }
        out.push(badge);
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// The badges that show in `place`.
pub fn badges_for(badges: Option<&[NameBadge]>, place: BadgePlace) -> Vec<NameBadge> {
    badges
        .unwrap_or(&[])
        .iter()
        .filter(|b| b.places.as_ref().is_none_or(|places| places.contains(&place)))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "0123456789abcdef0123";

    #[test]
    fn takes_only_icon_ids() {
        assert!(is_icon_id(&json!(ID)));
        assert!(!is_icon_id(&json!("../../v1/me00000000")));
        assert!(!is_icon_id(&json!(ID.to_uppercase())));
        assert_eq!(icon_url("https://brawlonline.net", ID), format!("https://brawlonline.net/v1/icons/{ID}.png"));
    }

    #[test]
    fn checks_what_the_server_sends() {
        assert_eq!(parse_badges(&Value::Null), None);
        assert_eq!(parse_badges(&json!([{ "icon": "nope" }])), None);
        assert_eq!(
            parse_badges(&json!([{ "icon": ID, "label": "Dev", "places": ["chat", "spectate"] }, { "icon": "x" }, null, { "icon": ID }])),
            Some(vec![
                NameBadge { icon: ID.into(), label: Some("Dev".into()), places: Some(vec![BadgePlace::Chat]) },
                NameBadge { icon: ID.into(), label: None, places: None },
            ])
        );
        let twenty: Vec<Value> = (0..20).map(|_| json!({ "icon": ID })).collect();
        assert_eq!(parse_badges(&Value::Array(twenty)).map(|badges| badges.len()), Some(8));
    }

    #[test]
    fn shows_a_badge_where_it_is_listed_or_everywhere() {
        let everywhere = NameBadge { icon: ID.into(), label: None, places: None };
        let chat = NameBadge { icon: ID.into(), label: None, places: Some(vec![BadgePlace::Chat]) };
        let both = [everywhere.clone(), chat.clone()];
        assert_eq!(badges_for(Some(&both), BadgePlace::Chat), vec![everywhere.clone(), chat]);
        assert_eq!(badges_for(Some(&both), BadgePlace::Profile), vec![everywhere]);
        assert_eq!(badges_for(None, BadgePlace::Online), vec![]);
    }

    /// tests/golden/badges.json: what the server could send, checked.
    #[test]
    fn golden_badges() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/badges.json")).unwrap();
        let ids = golden["isIconId"].as_array().unwrap();
        for case in ids {
            crate::assert_json_eq!(json!(is_icon_id(&case["v"])), case["out"], "{case}");
        }
        let parsed = golden["parseBadges"].as_array().unwrap();
        for case in parsed {
            let got = parse_badges(&case["v"]);
            // `undefined` (no badges) is written as null in the file.
            assert_eq!(serde_json::to_string(&got).unwrap(), case["out"].to_string(), "{case}");
            for (place, shown) in case["badgesFor"].as_object().unwrap() {
                let place = BadgePlace::of(place).unwrap();
                crate::assert_json_eq!(json!(badges_for(got.as_deref(), place)), *shown, "{case} in {place:?}");
            }
        }
        crate::assert_json_eq!(json!(BADGE_PLACES), golden["constants"][0]["BADGE_PLACES"]);
        crate::assert_json_eq!(json!(MAX_BADGES), golden["constants"][0]["MAX_BADGES"]);
        assert!(ids.len() >= 20 && parsed.len() >= 200, "{} {}", ids.len(), parsed.len());
    }
}
