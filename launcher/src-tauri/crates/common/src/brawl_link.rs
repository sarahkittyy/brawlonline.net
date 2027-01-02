//! `brawlonline://` links (docs/rulesets-protocol.md §4). The website's `/r/<code>` page opens
//! `brawlonline://room/create?ruleset=<code>`: the launcher makes the code the account's remembered
//! ruleset and creates a room with it, as Home's Create room does; `&private=1` (the page's CREATE
//! PRIVATE ROOM) makes the room private. The OS hands the link to the
//! launcher on the command line (Windows, Linux; a running launcher gets it as `second-instance`) or
//! as `open-url` (macOS). The Discord activity's buttons (renderer/lib/discord) go through the website
//! (`/?join=<code>`, `/?watch=<stream>`) to `brawlonline://room/join?code=<code>` (the launcher joins
//! the room, as Join their room does) and `brawlonline://watch?stream=<stream>` (it watches that live
//! game on the Spectate tab). `brawlonline://play` starts the game as the Play button does, with P+ booted (Theatre's
//! Brawl Online button on a TV PC). `brawlonline://mod?id=<id>` opens that GameBanana mod's page on the Skins page
//! (the copied link `/?mod=<id>` goes through the website to it), `bo<number>` one of our own server's, `nu<number>` SSBM Nucleus's. `brawlonline://ruleset/use?code=<code>` (the website's
//! ENABLE THIS RULESET) makes the code the remembered ruleset and opens it on the Rulesets page. `brawlonline://wii` (the
//! website's /wii) opens the Wii page. The website's `/t/<code>` page (docs/design/tournaments-ui.md §8) opens
//! `brawlonline://tournament/<code>?event=<n>`: the launcher shows that tournament on that event; with `&set=<id>` the
//! set's panel is open, and with `&watch=1` too the launcher watches the set's game (or waits for it to start). Nothing
//! else is acted on; anything else in the scheme is logged and dropped.

use crate::product::URL_SCHEME;
use crate::rulesets::parse_ruleset_code;
use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum BrawlLink {
    CreateRoom {
        /// The ruleset code, normalized; None: the remembered one stays.
        ruleset: Option<String>,
        /// `private=1` (or `true`): a private room, joinable by its code only.
        is_private: bool,
    },
    JoinRoom {
        /// 4 letters, no vowels or Y.
        code: String,
    },
    /// Play, with the game booted.
    Play,
    Watch {
        /// A /v1/live stream id (12 hex digits).
        stream: String,
    },
    Tournament {
        /// The tournament's code, normalized (the alphabet of a ruleset's).
        code: String,
        /// The event shown (its number, from 1); None: the tournament's first.
        event: Option<u32>,
        /// A set (its id) whose panel is open; None: none.
        set: Option<u32>,
        /// `watch=1` with a set: its game is watched, or waited for.
        watch: bool,
    },
    /// A mod's page on the Skins page.
    Mod {
        /// GameBanana's id of it.
        id: String,
    },
    /// The ruleset new rooms start with from now on.
    UseRuleset {
        /// Normalized.
        code: String,
    },
    /// The Wii page, where an SD card for a real Wii is made.
    Wii,
}

/// Whether a command-line argument (or an open-url) is one of our links.
pub fn is_brawl_link(arg: &str) -> bool {
    arg.to_lowercase().starts_with(&format!("{URL_SCHEME}:"))
}

/// The first of our links on a command line, if any.
pub fn find_brawl_link<S: AsRef<str>>(argv: &[S]) -> Option<&str> {
    argv.iter().map(AsRef::as_ref).find(|arg| is_brawl_link(arg))
}

/// `url.searchParams.get(name)`.
fn search_param(url: &Url, name: &str) -> Option<String> {
    url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
}

/// Reads a link; None for anything we don't act on (another path, a bad ruleset code).
pub fn parse_brawl_link(link: &str) -> Option<BrawlLink> {
    let url = Url::parse(link).ok()?;
    if url.scheme() != URL_SCHEME {
        return None;
    }
    // `brawlonline://room/create`: host "room", path "/create" (a trailing slash is fine).
    let target = format!("{}{}", url.host_str().unwrap_or(""), url.path());
    let target = target.trim_end_matches('/').to_lowercase();
    // `brawlonline://tournament/<code>`: host "tournament", the code its only path part.
    if let Some(raw) = target.strip_prefix("tournament/").filter(|rest| !rest.is_empty() && !rest.contains('/')) {
        let code = parse_ruleset_code(raw)?;
        // A small whole number, or nothing: an event's number (from 1), a set's id (from 0).
        let whole = |name: &str, least: u32| -> Option<u32> {
            let raw = search_param(&url, name).unwrap_or_default();
            let n = ((1..=6).contains(&raw.len()) && raw.bytes().all(|b| b.is_ascii_digit())).then(|| raw.parse::<u32>().ok()).flatten()?;
            (n >= least).then_some(n)
        };
        let set = whole("set", 0);
        let watching = search_param(&url, "watch").unwrap_or_default().to_lowercase();
        let watch = set.is_some() && (watching == "1" || watching == "true");
        return Some(BrawlLink::Tournament { code, event: whole("event", 1), set, watch });
    }
    match target.as_str() {
        "room/join" => {
            let code = search_param(&url, "code").unwrap_or_default().to_uppercase();
            let is_code = code.len() == 4 && code.bytes().all(|b| b"BCDFGHJKLMNPQRSTVWXZ".contains(&b));
            is_code.then_some(BrawlLink::JoinRoom { code })
        }
        "play" => Some(BrawlLink::Play),
        "wii" => Some(BrawlLink::Wii),
        "watch" => {
            let stream = search_param(&url, "stream").unwrap_or_default().to_lowercase();
            let is_stream = stream.len() == 12 && stream.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            is_stream.then_some(BrawlLink::Watch { stream })
        }
        "mod" => {
            let id = search_param(&url, "id").unwrap_or_default();
            let number = id.strip_prefix("bo").or_else(|| id.strip_prefix("nu")).unwrap_or(&id);
            let is_id = (1..=10).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit()) && !number.starts_with('0');
            is_id.then_some(BrawlLink::Mod { id })
        }
        "ruleset/use" => {
            let code = search_param(&url, "code").unwrap_or_default();
            parse_ruleset_code(&code).map(|code| BrawlLink::UseRuleset { code })
        }
        "room/create" => {
            let private = search_param(&url, "private").unwrap_or_default().to_lowercase();
            let is_private = private == "1" || private == "true";
            match search_param(&url, "ruleset").filter(|raw| !raw.is_empty()) {
                None => Some(BrawlLink::CreateRoom { ruleset: None, is_private }),
                Some(raw) => parse_ruleset_code(&raw).map(|ruleset| BrawlLink::CreateRoom { ruleset: Some(ruleset), is_private }),
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn create(ruleset: Option<&str>, is_private: bool) -> Option<BrawlLink> {
        Some(BrawlLink::CreateRoom { ruleset: ruleset.map(str::to_owned), is_private })
    }

    #[test]
    fn reads_room_create_with_a_ruleset() {
        assert_eq!(parse_brawl_link("brawlonline://room/create?ruleset=KFQBTR"), create(Some("KFQBTR"), false));
        assert_eq!(parse_brawl_link("brawlonline://room/create/?ruleset=kfqbtr"), create(Some("KFQBTR"), false));
        assert_eq!(parse_brawl_link("BRAWLONLINE://Room/Create?ruleset=KFQBTR&x=1"), create(Some("KFQBTR"), false));
        assert_eq!(parse_brawl_link("brawlonline://room/create"), create(None, false));
    }

    #[test]
    fn reads_a_private_create_the_websites_create_private_room() {
        assert_eq!(parse_brawl_link("brawlonline://room/create?ruleset=KFQBTR&private=1"), create(Some("KFQBTR"), true));
        assert_eq!(parse_brawl_link("brawlonline://room/create?private=true"), create(None, true));
        assert_eq!(parse_brawl_link("brawlonline://room/create?ruleset=KFQBTR&private=0"), create(Some("KFQBTR"), false));
        assert_eq!(parse_brawl_link("brawlonline://room/create?ruleset=KFQBTR&private="), create(Some("KFQBTR"), false));
    }

    #[test]
    fn drops_everything_else() {
        for bad in [
            "brawlonline://room/create?ruleset=KFQB",
            "brawlonline://room/create?ruleset=AEIOUY",
            "brawlonline://room/join?code=KFQA",
            "brawlonline://room/join",
            "brawlonline://watch?stream=0123456789",
            "brawlonline://watch?stream=0123456789xy",
            "brawlonline://ruleset/KFQBTR",
            "brawlonline:",
            "https://brawlonline.net/r/KFQBTR",
            "slippi://room/create?ruleset=KFQBTR",
            "not a url",
        ] {
            assert_eq!(parse_brawl_link(bad), None, "{bad}");
        }
    }

    #[test]
    fn reads_the_discord_activitys_room_join_and_watch_through_the_websites_join_and_watch() {
        assert_eq!(parse_brawl_link("brawlonline://room/join?code=KFQB"), Some(BrawlLink::JoinRoom { code: "KFQB".into() }));
        assert_eq!(parse_brawl_link("brawlonline://room/join/?code=kfqb"), Some(BrawlLink::JoinRoom { code: "KFQB".into() }));
        assert_eq!(parse_brawl_link("brawlonline://watch?stream=0123456789AB"), Some(BrawlLink::Watch { stream: "0123456789ab".into() }));
    }

    #[test]
    fn reads_the_websites_tournament_page_links() {
        let tournament = |code: &str, event: Option<u32>, set: Option<u32>, watch: bool| Some(BrawlLink::Tournament { code: code.into(), event, set, watch });
        assert_eq!(parse_brawl_link("brawlonline://tournament/KFQBTR"), tournament("KFQBTR", None, None, false));
        assert_eq!(parse_brawl_link("brawlonline://tournament/kfqbtr/?event=2"), tournament("KFQBTR", Some(2), None, false));
        assert_eq!(parse_brawl_link("brawlonline://tournament/KFQBTR?event=1&set=0&watch=1"), tournament("KFQBTR", Some(1), Some(0), true));
        assert_eq!(parse_brawl_link("brawlonline://tournament/KFQBTR?set=12&watch=true"), tournament("KFQBTR", None, Some(12), true));
        // Watch needs a set; numbers out of range, or not numbers, are none.
        assert_eq!(parse_brawl_link("brawlonline://tournament/KFQBTR?watch=1"), tournament("KFQBTR", None, None, false));
        assert_eq!(parse_brawl_link("brawlonline://tournament/KFQBTR?event=0&set=-1"), tournament("KFQBTR", None, None, false));
        assert_eq!(parse_brawl_link("brawlonline://tournament/KFQBTR?event=1234567&set=x"), tournament("KFQBTR", None, None, false));
        for bad in ["brawlonline://tournament/KFQB", "brawlonline://tournament/", "brawlonline://tournament/KFQBTR/1", "brawlonline://tournament"] {
            assert_eq!(parse_brawl_link(bad), None, "{bad}");
        }
        let value = serde_json::to_value(tournament("KFQBTR", Some(1), None, false).unwrap()).unwrap();
        assert_eq!(value, json!({ "kind": "tournament", "code": "KFQBTR", "event": 1, "set": null, "watch": false }));
    }

    #[test]
    fn reads_play() {
        assert_eq!(parse_brawl_link("brawlonline://play"), Some(BrawlLink::Play));
        assert_eq!(parse_brawl_link("brawlonline://play/"), Some(BrawlLink::Play));
        assert_eq!(parse_brawl_link("brawlonline://play/now"), None);
    }

    #[test]
    fn reads_a_mods_page() {
        assert_eq!(parse_brawl_link("brawlonline://mod?id=247084"), Some(BrawlLink::Mod { id: "247084".into() }));
        // (`bo<number>`: one on our own server; `nu<number>`: SSBM Nucleus's.)
        assert_eq!(parse_brawl_link("brawlonline://mod?id=nu16250"), Some(BrawlLink::Mod { id: "nu16250".into() }));
        assert_eq!(parse_brawl_link("brawlonline://mod?id=bo12"), Some(BrawlLink::Mod { id: "bo12".into() }));
        for id in ["", "0", "12a", "-1", "12345678901", "../1", "bo", "bo0", "bobo1", "bonu1", "xbo1"] {
            assert_eq!(parse_brawl_link(&format!("brawlonline://mod?id={id}")), None, "{id}");
        }
        assert_eq!(parse_brawl_link("brawlonline://mod"), None);
    }

    #[test]
    fn reads_the_websites_enable_this_ruleset() {
        let kfqbtr = Some(BrawlLink::UseRuleset { code: "KFQBTR".into() });
        assert_eq!(parse_brawl_link("brawlonline://ruleset/use?code=KFQBTR"), kfqbtr);
        assert_eq!(parse_brawl_link("brawlonline://ruleset/use/?code=kfqbtr"), kfqbtr);
        assert_eq!(serde_json::to_value(&kfqbtr).unwrap(), json!({"kind": "use-ruleset", "code": "KFQBTR"}));
        for bad in ["brawlonline://ruleset/use", "brawlonline://ruleset/use?code=AEIOUY", "brawlonline://ruleset?code=KFQBTR"] {
            assert_eq!(parse_brawl_link(bad), None, "{bad}");
        }
    }

    #[test]
    fn reads_the_wii_page() {
        assert_eq!(parse_brawl_link("brawlonline://wii"), Some(BrawlLink::Wii));
        assert_eq!(parse_brawl_link("brawlonline://wii/"), Some(BrawlLink::Wii));
        assert_eq!(parse_brawl_link("brawlonline://wii/card"), None);
        assert_eq!(serde_json::to_value(BrawlLink::Wii).unwrap(), json!({ "kind": "wii" }));
    }

    #[test]
    fn finds_a_link_on_a_command_line() {
        assert_eq!(
            find_brawl_link(&["Brawl Online.exe", "--flag", "brawlonline://room/create?ruleset=KFQBTR"]),
            Some("brawlonline://room/create?ruleset=KFQBTR")
        );
        assert_eq!(find_brawl_link(&["Brawl Online.exe", "C:\replaysa.rep"]), None);
    }

    /// tests/golden/brawl_link.json: links written every way (case, slashes, hosts and ports, escapes, repeated and
    /// empty parameters, other schemes, texts that are no URL), each through isBrawlLink and parseBrawlLink.
    #[test]
    fn golden_brawl_link() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/brawl_link.json")).unwrap();
        let links = golden["links"].as_array().unwrap();
        let mut acted_on = 0;
        for case in links {
            let link = case["link"].as_str().unwrap();
            crate::assert_json_eq!(json!(is_brawl_link(link)), case["isBrawlLink"], "{case}");
            let got = parse_brawl_link(link);
            acted_on += usize::from(got.is_some());
            assert_eq!(serde_json::to_string(&got).unwrap(), case["parseBrawlLink"].to_string(), "{case}");
        }
        let lines = golden["findBrawlLink"].as_array().unwrap();
        for case in lines {
            let argv: Vec<&str> = case["argv"].as_array().unwrap().iter().map(|arg| arg.as_str().unwrap()).collect();
            crate::assert_json_eq!(json!(find_brawl_link(&argv)), case["out"], "{case}");
        }
        assert!(links.len() >= 1000 && acted_on >= 200 && lines.len() >= 20, "{} {acted_on} {}", links.len(), lines.len());
    }
}
