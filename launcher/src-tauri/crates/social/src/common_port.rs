//! The two files of `src/common` this module reads that `ppo-common` does not have yet, as far as
//! social_client.ts uses them.
// TODO(port): use ppo_common::badges::{is_icon_id, parse_badges} and
// ppo_common::profile::{character_name, country_name} once they are ported, and delete this file.

pub mod badges {
    //! common/badges.ts
    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    /// Where a badge can show. A badge with no places listed shows in all of them.
    pub const BADGE_PLACES: [&str; 6] = ["profile", "hover", "online", "chat", "leaderboard", "rooms"];

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct NameBadge {
        /// The icon's id.
        pub icon: String,
        /// The hover text.
        #[serde(skip_serializing_if = "Option::is_none", default)]
        pub label: Option<String>,
        /// Where it shows; absent: everywhere.
        #[serde(skip_serializing_if = "Option::is_none", default)]
        pub places: Option<Vec<String>>,
    }

    /// The most badges a player has (server: MAX_BADGES).
    pub const MAX_BADGES: usize = 8;

    /// An icon id: 20 hex digits (the start of the file's SHA-256).
    pub fn is_icon_id(v: Option<&Value>) -> bool {
        v.and_then(Value::as_str).is_some_and(|s| s.len() == 20 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
    }

    /// Badges as the server sends them, checked: bad entries are dropped, unknown places too.
    pub fn parse_badges(v: Option<&Value>) -> Option<Vec<NameBadge>> {
        let list = v?.as_array()?;
        let mut out = Vec::new();
        for b in list.iter().take(MAX_BADGES) {
            // `typeof b !== "object"`: an array is an object too, but has no icon.
            if !b.is_object() || !is_icon_id(b.get("icon")) {
                continue;
            }
            let mut badge = NameBadge { icon: b["icon"].as_str().expect("an icon id").to_owned(), label: None, places: None };
            if let Some(label) = b.get("label").and_then(Value::as_str).filter(|l| !l.is_empty()) {
                badge.label = Some(ppo_common::js::slice(label, 0, Some(60)));
            }
            if let Some(places) = b.get("places").and_then(Value::as_array) {
                badge.places = Some(
                    places.iter().filter_map(Value::as_str).filter(|p| BADGE_PLACES.contains(p)).map(str::to_owned).collect(),
                );
            }
            out.push(badge);
        }
        (!out.is_empty()).then_some(out)
    }
}

pub mod profile {
    //! common/profile.ts
    use std::sync::OnceLock;

    /// P+'s roster as a profile's mains, in the picker's order, plus Random: the stock icon key.
    const CHARACTER_KEYS: [&str; 43] = [
        "mario",
        "luigi",
        "peach",
        "bowser",
        "donkey_kong",
        "diddy_kong",
        "yoshi",
        "wario",
        "link",
        "zelda",
        "sheik",
        "ganondorf",
        "toon_link",
        "samus",
        "zero_suit_samus",
        "pit",
        "ice_climbers",
        "rob",
        "kirby",
        "meta_knight",
        "king_dedede",
        "olimar",
        "fox",
        "falco",
        "wolf",
        "captain_falcon",
        "pikachu",
        "squirtle",
        "ivysaur",
        "charizard",
        "lucario",
        "jigglypuff",
        "mewtwo",
        "marth",
        "ike",
        "roy",
        "ness",
        "lucas",
        "mr_game_and_watch",
        "snake",
        "sonic",
        "knuckles",
        "random",
    ];

    /// `characterName(key)` as the social client uses it: whether the key is a character's.
    pub fn is_character(key: &str) -> bool {
        CHARACTER_KEYS.contains(&key)
    }

    /// `countryName(code)` as the social client uses it: whether the code is in countries.json with
    /// a name (the TypeScript's own file, so the two launchers know the same flags).
    pub fn is_country(code: &str) -> bool {
        static CODES: OnceLock<Vec<String>> = OnceLock::new();
        CODES
            .get_or_init(|| {
                let list: serde_json::Value =
                    serde_json::from_str(include_str!("../../../../src/common/countries.json")).expect("countries.json is JSON");
                list.as_array()
                    .expect("countries.json is a list")
                    .iter()
                    .filter(|c| c["name"].as_str().is_some_and(|n| !n.is_empty()))
                    .filter_map(|c| c["code"].as_str().map(str::to_owned))
                    .collect()
            })
            .iter()
            .any(|c| c == code)
    }
}
