//! What a player can put on their profile (docs/design/profiles.md): mains, a country and social media accounts. The
//! server keeps the same lists and checks them (server/crates/common/src/profile.rs, countries.rs); keep both in step.

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// A main: the stock icon key (ppo-brawl-assets' catalog) and name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Character {
    pub key: &'static str,
    pub name: &'static str,
}

const CHARACTER_ROWS: [(&str, &str); 43] = [
    ("mario", "Mario"),
    ("luigi", "Luigi"),
    ("peach", "Peach"),
    ("bowser", "Bowser"),
    ("donkey_kong", "Donkey Kong"),
    ("diddy_kong", "Diddy Kong"),
    ("yoshi", "Yoshi"),
    ("wario", "Wario"),
    ("link", "Link"),
    ("zelda", "Zelda"),
    ("sheik", "Sheik"),
    ("ganondorf", "Ganondorf"),
    ("toon_link", "Toon Link"),
    ("samus", "Samus"),
    ("zero_suit_samus", "Zero Suit Samus"),
    ("pit", "Pit"),
    ("ice_climbers", "Ice Climbers"),
    ("rob", "R.O.B."),
    ("kirby", "Kirby"),
    ("meta_knight", "Meta Knight"),
    ("king_dedede", "King Dedede"),
    ("olimar", "Olimar"),
    ("fox", "Fox"),
    ("falco", "Falco"),
    ("wolf", "Wolf"),
    ("captain_falcon", "Captain Falcon"),
    ("pikachu", "Pikachu"),
    ("squirtle", "Squirtle"),
    ("ivysaur", "Ivysaur"),
    ("charizard", "Charizard"),
    ("lucario", "Lucario"),
    ("jigglypuff", "Jigglypuff"),
    ("mewtwo", "Mewtwo"),
    ("marth", "Marth"),
    ("ike", "Ike"),
    ("roy", "Roy"),
    ("ness", "Ness"),
    ("lucas", "Lucas"),
    ("mr_game_and_watch", "Mr. Game & Watch"),
    ("snake", "Snake"),
    ("sonic", "Sonic"),
    ("knuckles", "Knuckles"),
    ("random", "Random"),
];

/// P+'s roster as a profile's mains, in the picker's order, plus Random: the stock icon key (ppo-brawl-assets' catalog)
/// and name. Giga Bowser, Wario-Man and Brawl's Pokemon Trainer are left out (not picked on P+'s character select).
pub const CHARACTERS: [Character; 43] = {
    let mut out = [Character { key: "", name: "" }; 43];
    let mut i = 0;
    while i < 43 {
        out[i] = Character { key: CHARACTER_ROWS[i].0, name: CHARACTER_ROWS[i].1 };
        i += 1;
    }
    out
};

/// Most mains a profile may have: two rows of half-size stock icons (18 a row at 16 px), as the server allows.
pub const MAX_MAINS: usize = 36;

pub fn character_name(key: &str) -> Option<&'static str> {
    CHARACTER_ROWS.iter().find(|(k, _)| *k == key).map(|(_, name)| *name)
}

/// One of the social media a profile can link (`platform` is launcher/src/accounts/types.ts' SocialPlatform).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SocialPlatformInfo {
    pub platform: &'static str,
    pub name: &'static str,
    pub placeholder: &'static str,
}

/// The social media a profile can link, in the order it shows them.
pub const SOCIAL_PLATFORMS: [SocialPlatformInfo; 7] = [
    SocialPlatformInfo { platform: "discord", name: "Discord", placeholder: "username" },
    SocialPlatformInfo { platform: "twitter", name: "X (Twitter)", placeholder: "@username or x.com link" },
    SocialPlatformInfo { platform: "twitch", name: "Twitch", placeholder: "username or twitch.tv link" },
    SocialPlatformInfo { platform: "youtube", name: "YouTube", placeholder: "@handle or youtube.com link" },
    SocialPlatformInfo { platform: "tiktok", name: "TikTok", placeholder: "@username or tiktok.com link" },
    SocialPlatformInfo { platform: "instagram", name: "Instagram", placeholder: "username or instagram.com link" },
    SocialPlatformInfo { platform: "startgg", name: "start.gg", placeholder: "" },
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Country {
    pub code: String,
    pub name: String,
}

/// `COUNTRIES`: every country a profile can show, by name: flag-icons' list (ISO 3166-1 plus regions and groups such
/// as England, Catalonia, the EU) with short everyday names ("United States"). Written by tools/profiles/countries.py,
/// with the server's copy (server/crates/common/src/countries.rs). Read from common/countries.json where it is.
pub fn countries() -> &'static [Country] {
    static COUNTRIES: OnceLock<Vec<Country>> = OnceLock::new();
    COUNTRIES.get_or_init(|| serde_json::from_str(include_str!("../../../../src/common/countries.json")).expect("common/countries.json"))
}

pub fn country_name(code: &str) -> Option<&'static str> {
    countries().iter().find(|c| c.code == code).map(|c| c.name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    /// tests/golden/profile.json: the lists, and every key and code (and some that are not) by name.
    #[test]
    fn golden_profile() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/profile.json")).unwrap();
        let constants = &golden["constants"][0];
        assert_eq!(serde_json::to_string(&CHARACTERS[..]).unwrap(), constants["CHARACTERS"].to_string());
        assert_eq!(serde_json::to_string(&SOCIAL_PLATFORMS[..]).unwrap(), constants["SOCIAL_PLATFORMS"].to_string());
        assert_eq!(serde_json::to_string(countries()).unwrap(), constants["COUNTRIES"].to_string());
        crate::assert_json_eq!(json!(MAX_MAINS), constants["MAX_MAINS"]);
        let characters = golden["characterName"].as_array().unwrap();
        for case in characters {
            crate::assert_json_eq!(json!(character_name(case["key"].as_str().unwrap())), case["out"], "{case}");
        }
        let countries = golden["countryName"].as_array().unwrap();
        for case in countries {
            crate::assert_json_eq!(json!(country_name(case["code"].as_str().unwrap())), case["out"], "{case}");
        }
        assert!(characters.len() >= 50 && countries.len() >= 270, "{} {}", characters.len(), countries.len());
    }
}
