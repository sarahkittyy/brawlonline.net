//! The builds of the game mm lets play (`docs/design/pplus-mods.md` §3).
//!
//! A game says which build it runs in `hello` and in every ticket (`game`, Dolphin's
//! `Online/GameBuild.h`): `<folder>:<32 hex digits>`, the build's folder on the SD card and a hash
//! of the file Dolphin booted and of the codesets in that folder. P+ and its mods (Cobalt, P+Ex)
//! run the same online menus and gameplay rollback, but two builds can't play each other: their
//! characters, stages and code differ. So mm pairs tickets and admits to a room only within one
//! build, and each build has its own stage lists.
//!
//! `config/games.json` (or `MM_GAMES_FILE`; or a newer table published with `pp-admin games publish`, which mm reads
//! every 30 s and plays from then on: [`crate::server`]) lists them. The first entry is the default, P+: a
//! game that names no build is P+ (every build before the field), and so is any codeset in P+'s
//! folder (players' own P+ codesets played before this, at their own risk, and still do). A mod
//! must be listed with the exact hashes of its release: a new release of a mod plays once its
//! entry is added, and never against the old one (another `id`).
//!
//! ```json
//! {"games": [
//!   {"id": "pplus", "name": "Project+", "folder": "Project+"},
//!   {"id": "cobalt-1.34", "name": "Cobalt 1.34", "folder": "Cobalt",
//!    "codes": ["fe22b89a8cf4cdaac89bc39227111c9f"],
//!    "modes": ["direct", "unranked", "teams"],
//!    "starters": [1, 19], "counterpicks": [2],
//!    "rulesets": {"unranked": {"stages": [1, 2, 19], "rules": {"pause": "hold"}}}}
//! ]}
//! ```
//!
//! - `codes`: the hash part of the keys this entry is (`tools/gamecode/game_key.py`; one per boot
//!   file a player may start it with). Empty only for the default.
//! - `modes`: the modes it plays (`teams` is a room's game). Default for a mod: Direct, Unranked
//!   and rooms; Ranked and the 2v2 queue are P+'s alone unless listed.
//! - `rulesets`: per mode, in place of `config/rulesets.json`'s entry (the same shape); a mode
//!   without one plays the shared entry.
//! - `starters`, `counterpicks`: the stages of a room's default ruleset, in place of P+'s: its
//!   Ranked lists, as P+ default's are P+'s Ranked nine (a set on it strikes and counterpicks
//!   within them). Its single games draw their random stages from the casual list (its Unranked
//!   stages), as Unranked and Direct do (`rooms::RoomBook::random_stages`).
//! - `layout`: where the game code's own things go on a build whose menu art is not P+'s.
//! - `bannedCharacters`: characters its online games do not play (REX's Metal Mario).
//! - `ownLauncher`: for the launcher, which reads this table too.
//! - `retired`: an older release, kept so its replays are known (with `catalogRelease`, the
//!   catalog's release the launcher gets for them); mm plays it no more.
//! - `ladder`: the Ranked ladder of a new release of a mod: the id of its first release, so its
//!   ratings and leaderboard carry on (`mm_matches.ladder`).

use std::collections::{HashMap, HashSet};

use common::proto::Mode;
use common::rooms::Layout;
use serde::Deserialize;

use crate::ruleset::{ModeRules, Rulesets, MAX_STAGE_ID};

/// The repository's `config/games.json`, used when no file is configured.
pub const DEFAULT_GAMES: &str = include_str!("../../../config/games.json");

/// The modes a mod plays unless its entry says otherwise.
const MOD_MODES: [&str; 3] = ["direct", "unranked", "teams"];
const MODE_NAMES: [&str; 6] = ["ranked", "unranked", "direct", "teams", "party", "twos"];
/// A key's hash part: 32 lowercase hex digits.
const CODE_LEN: usize = 32;
pub const MAX_KEY_LEN: usize = 96;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Game {
    /// What rooms, records and logs call it (`cobalt-1.34`).
    pub id: String,
    /// What players read ("Cobalt 1.34").
    pub name: String,
    pub folder: String,
    #[serde(default)]
    pub codes: Vec<String>,
    #[serde(default)]
    pub modes: Vec<String>,
    #[serde(default)]
    pub rulesets: HashMap<String, ModeRules>,
    #[serde(default)]
    pub starters: Vec<u16>,
    #[serde(default)]
    pub counterpicks: Vec<u16>,
    /// Every stage the build's stage select offers (`srStageKind`, read off the build's own stage
    /// tables: the page and slot tables of its stage switch, or its `StageTable.asm`). A stage id
    /// names another stage on another build (P+'s Temple of Time slot 0x09 is vanilla Pirate
    /// Ship), so with this list every stage of the entry's own lists must be on it, the build
    /// needs its own list for every mode it plays (the shared P+ lists are other stages there),
    /// and a room of the build refuses a ruleset with a stage that is not on it. Empty: not
    /// known (P+, whose rulesets the launcher makes from P+'s stages, and P+ Ex, whose stage
    /// select is P+'s); nothing is checked.
    #[serde(default)]
    pub stage_select: Vec<u16>,
    /// Where the game code's own things go on the build's screens, for a build whose menu art is
    /// not P+'s (`common::rooms::Layout`): the stage select's turn line, the cards' name plates,
    /// the character select's bar and its word buttons, each as the numbers the game code places
    /// them by. It goes to the build's Dolphin in `hello-resp` (`layout`), which passes it on to
    /// the game; a build with none has P+'s.
    #[serde(default)]
    pub layout: Option<Layout>,
    /// Characters (`gmCharacterKind`s) the build's online games do not play, past the forms the
    /// game code refuses on every build (Giga Bowser, Wario-Man and BrawlEx's Super, Mega and Giant
    /// forms: its `Build::bannedForm`). REX's Metal Mario (kind 0xA1, an L-load of Mario) is one;
    /// REX Raturdays, whose Metal Mario was rebalanced, plays it. It goes to the build's Dolphin in
    /// `hello-resp` (`bannedCharacters`), which passes it on to the game: its character select
    /// plays the slot's own character for such an L-load, and refuses one from another machine.
    #[serde(default)]
    pub banned_characters: Vec<u8>,
    /// Lucario's "MAX aura" up taunt (Brawl Minus: it takes him to 999%) does nothing past the taunt in the build's
    /// online matches. It goes to the match in `get-ticket-resp` (`noMaxAura`), only when every player's build knows
    /// it (`common::rules::NO_MAX_AURA_RELEASE`).
    #[serde(default)]
    pub no_max_aura: bool,
    /// The launcher's (`launcher/src-tauri/crates/dolphin_mods/src/plus_family.rs`, which reads this table): the
    /// build boots its own launcher file instead of P+'s Netplay Launcher. mm does not use it.
    #[serde(default)]
    pub own_launcher: bool,
    /// The launcher's: the build boots P+'s Offline Launcher online too, so it plays on the codes its makers keep up
    /// and not on its card's netplay copies of them. Its `codes` are then that boot's key alone. mm does not use it.
    #[serde(default)]
    pub offline_boot: bool,
    /// An older table's key (which of the plugin's files the build took, before one file served every build): read
    /// and ignored, so an `MM_GAMES_FILE` written before it went still starts mm.
    #[serde(default, rename = "plugin")]
    _plugin: Option<serde::de::IgnoredAny>,
    /// The launcher's: the game is in the launcher's game menu (its logo), under this name
    /// ("Cobalt Online"), and the whole client switches to it there (docs/design/pplus-mods.md
    /// §8). mm does not use it.
    #[serde(default)]
    pub online_name: Option<String>,
    /// The launcher's colour while switched to it (`#rrggbb`, in place of the default one; a
    /// colour the player chose in Settings stays). mm does not use it.
    #[serde(default)]
    pub theme_color: Option<String>,
    /// Its id in Other Games' catalog (`cobalt-x`): the launcher downloads it from there while
    /// switched to it. mm does not use it.
    #[serde(default)]
    pub catalog_id: Option<String>,
    /// The release of the catalog game it is ("1.1.1"), when the catalog has newer ones: a replay of it
    /// gets that release (the catalog keeps every release, `tools/games/games.py`). mm does not use it.
    #[serde(default)]
    pub catalog_release: Option<String>,
    /// An older release kept in the table for its replays (the launcher reads its codes to know a
    /// replay's build): mm plays it no more. A `hello` or ticket of it is an unknown build's, and it
    /// plays no mode.
    #[serde(default)]
    pub retired: bool,
    /// The Ranked ladder it plays on: an older release's id, so a new release of a mod keeps its
    /// ratings, tiers and leaderboard (`mm_matches.ladder`, `ratings.game`). None: its own id.
    #[serde(default)]
    pub ladder: Option<String>,
    /// The launcher's: the release whose launcher tables it uses (its stage select's names, pages and icons, its
    /// fighters, its Special Versus words, its netplay stage select's file), by id. A new release of a mod whose card
    /// kept them names the older one, so the launcher plays it from this table alone, with no launcher release
    /// (docs/design/mod-releases.md section 11). None: its own id's. mm does not use it.
    #[serde(default)]
    pub tables: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct GamesFile {
    /// Which table is newer: mm plays a published table (`pp-admin games publish`) only when its version is higher
    /// than its own file's, so a deploy of a newer file wins over an older published one. Raised with every change.
    #[serde(default)]
    version: u64,
    games: Vec<Game>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Games {
    games: Vec<Game>,
    version: u64,
    /// The file as it was read: the status listener's `GET /games`, which accounts serves launchers
    /// (`GET /v1/games`), so a launcher reads the table mm plays.
    json: std::sync::Arc<str>,
}

/// A key no entry has: the folder it names (for the log), or the key when it has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownGame(pub String);

impl Default for Games {
    fn default() -> Self {
        Self::parse(DEFAULT_GAMES).expect("config/games.json")
    }
}

impl Games {
    pub fn parse(json: &str) -> anyhow::Result<Self> {
        let file: GamesFile = serde_json::from_str(json)?;
        anyhow::ensure!(!file.games.is_empty(), "no games");
        let mut ids = HashSet::new();
        let mut keys = HashSet::new();
        for (i, g) in file.games.iter().enumerate() {
            let id_ok = !g.id.is_empty()
                && g.id.len() <= 32
                && g.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-._".contains(&b));
            anyhow::ensure!(id_ok, "game id {:?}: 1-32 of a-z, 0-9, '-', '.', '_'", g.id);
            anyhow::ensure!(ids.insert(g.id.as_str()), "game id {:?} listed twice", g.id);
            anyhow::ensure!(!g.name.trim().is_empty() && g.name.len() <= 48, "{}: a name of 1-48 bytes", g.id);
            anyhow::ensure!(!g.folder.is_empty() && !g.folder.contains(':'), "{}: a folder", g.id);
            anyhow::ensure!(i == 0 || !g.codes.is_empty(), "{}: a mod needs its codes", g.id);
            anyhow::ensure!(i == 0 || g.folder != file.games[0].folder, "{}: the default game's folder", g.id);
            anyhow::ensure!(i > 0 || (!g.retired && g.ladder.is_none()), "{}: the default game is P+'s own", g.id);
            if let Some(l) = &g.ladder {
                let ok = !l.is_empty()
                    && l.len() <= 32
                    && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-.".contains(&b));
                anyhow::ensure!(ok, "{}: ladder {l:?}: 1-32 of a-z, 0-9, '-', '.'", g.id);
            }
            for c in &g.codes {
                let hex = c.len() == CODE_LEN && c.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
                anyhow::ensure!(hex, "{}: code {c:?} is not {CODE_LEN} lowercase hex digits", g.id);
                // A retired release may share its codes with the one after it (a release that changed only the
                // card's files): mm never plays it, so a key is still one build to mm.
                anyhow::ensure!(
                    keys.insert((g.retired, g.folder.as_str(), c.as_str())),
                    "{}: code {c} listed twice",
                    g.id
                );
            }
            for m in &g.modes {
                anyhow::ensure!(MODE_NAMES.contains(&m.as_str()), "{}: unknown mode {m:?}", g.id);
            }
            anyhow::ensure!(g.layout.as_ref().map_or(true, Layout::is_sane), "{}: a layout number out of range", g.id);
            let mut banned = HashSet::new();
            for &k in &g.banned_characters {
                anyhow::ensure!(k != 0xFF && banned.insert(k), "{}: banned character {k} invalid or listed twice", g.id);
            }
            Rulesets { modes: g.rulesets.clone() }.validate().map_err(|e| anyhow::anyhow!("{}: {e}", g.id))?;
            let mut seen = HashSet::new();
            for &s in g.starters.iter().chain(&g.counterpicks) {
                anyhow::ensure!(s <= MAX_STAGE_ID, "{}: stage id {s} out of range", g.id);
                anyhow::ensure!(seen.insert(s), "{}: stage id {s} listed twice", g.id);
            }
            anyhow::ensure!(
                g.starters.is_empty() == g.counterpicks.is_empty() || !g.starters.is_empty(),
                "{}: counterpicks without starters",
                g.id
            );
            Self::check_stage_select(g)?;
        }
        for g in &file.games {
            if let Some(t) = &g.tables {
                let to = file.games.iter().find(|o| &o.id == t);
                anyhow::ensure!(
                    t != &g.id && t != &file.games[0].id && to.is_some_and(|o| o.tables.is_none()),
                    "{}: tables {t:?} is not another mod's id (one with its own tables)",
                    g.id
                );
            }
        }
        Ok(Games { games: file.games, version: file.version, json: json.into() })
    }

    /// The table's `version` (0: none).
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The table as mm read it (JSON): what launchers get (`GET /games` on the status listener).
    pub fn json(&self) -> std::sync::Arc<str> {
        self.json.clone()
    }

    /// An entry's `stageSelect` (none: nothing to check): every stage of its own lists is on it,
    /// and it has its own list for every mode it plays (a room plays Direct's; Ranked's has its
    /// five starters).
    fn check_stage_select(g: &Game) -> anyhow::Result<()> {
        if g.stage_select.is_empty() {
            return Ok(());
        }
        let mut select = HashSet::new();
        for &s in &g.stage_select {
            anyhow::ensure!(s >= 1 && s <= MAX_STAGE_ID, "{}: stageSelect id {s} out of range", g.id);
            anyhow::ensure!(select.insert(s), "{}: stageSelect id {s} listed twice", g.id);
        }
        let mut lists: Vec<(String, &[u16])> =
            vec![("starters".into(), &g.starters), ("counterpicks".into(), &g.counterpicks)];
        for (mode, r) in &g.rulesets {
            lists.push((format!("{mode} stages"), &r.stages));
            lists.push((format!("{mode} starters"), &r.starters));
            lists.push((format!("{mode} hazardStages"), &r.rules.hazard_stages));
        }
        for (what, list) in lists {
            if let Some(s) = list.iter().find(|s| !select.contains(s)) {
                anyhow::bail!("{}: {what}: stage {s} is not on the build's stage select", g.id);
            }
        }
        let modes: Vec<&str> =
            if g.modes.is_empty() { MOD_MODES.to_vec() } else { g.modes.iter().map(String::as_str).collect() };
        for m in modes {
            let own = match m {
                "teams" => "direct",
                "party" => continue,
                m => m,
            };
            let r = g.rulesets.get(own);
            anyhow::ensure!(
                r.is_some_and(|r| !r.stages.is_empty()),
                "{}: plays {m} without its own {own} stages (P+'s are other stages on its stage select)",
                g.id
            );
            anyhow::ensure!(
                own != "ranked" || r.is_some_and(|r| r.starters.len() == 5),
                "{}: Ranked needs its own five starters",
                g.id
            );
        }
        Ok(())
    }

    pub fn load(path: Option<&str>) -> anyhow::Result<Self> {
        match path {
            Some(p) if !p.is_empty() => Self::parse(&std::fs::read_to_string(p)?),
            _ => Self::parse(DEFAULT_GAMES),
        }
    }

    /// P+.
    pub fn default_game(&self) -> &Game {
        &self.games[0]
    }

    pub fn is_default(&self, id: &str) -> bool {
        id.is_empty() || id == self.games[0].id
    }

    /// Every game of the table, P+ first.
    pub fn all(&self) -> &[Game] {
        &self.games
    }

    /// The modes a game plays, by name (MODE_NAMES' order): Home's Play rows show these
    /// (docs/design/every-game.md: the table's `modes` are each game's switch).
    pub fn mode_names(&self, game: &Game) -> Vec<String> {
        [Mode::Ranked, Mode::Unranked, Mode::Direct, Mode::Teams, Mode::Twos]
            .into_iter()
            .filter(|m| self.plays(game, *m))
            .map(|m| m.name().to_string())
            .collect()
    }

    /// The mods of P+: every game but the default.
    pub fn mods(&self) -> impl Iterator<Item = &Game> {
        self.games[1..].iter()
    }

    /// The game of a record's or a room's id; an id that is gone from the file reads as P+.
    pub fn get(&self, id: &str) -> &Game {
        self.games.iter().find(|g| g.id == id).unwrap_or(&self.games[0])
    }

    /// The game a `hello` or a ticket names (`game`).
    pub fn resolve(&self, key: &str) -> Result<&Game, UnknownGame> {
        if key.is_empty() {
            return Ok(&self.games[0]);
        }
        if key.len() > MAX_KEY_LEN {
            return Err(UnknownGame(String::new()));
        }
        let Some((folder, code)) = key.split_once(':') else {
            return Err(UnknownGame(key.chars().filter(|c| !c.is_control()).collect()));
        };
        if folder == self.games[0].folder {
            return Ok(&self.games[0]);
        }
        self.games[1..]
            .iter()
            .find(|g| !g.retired && g.folder == folder && g.codes.iter().any(|c| c == code))
            .ok_or_else(|| UnknownGame(folder.chars().filter(|c| !c.is_control()).collect()))
    }

    /// The Ranked ladder of a record's id (`record_id`): its entry's `ladder`, else the id itself
    /// (empty for P+). The key of `ratings.game` and `mm_matches.ladder`.
    pub fn ladder(&self, id: &str) -> String {
        if self.is_default(id) {
            return String::new();
        }
        self.games.iter().find(|g| g.id == id).and_then(|g| g.ladder.clone()).unwrap_or_else(|| id.to_string())
    }

    /// The id a match record and a room keep: empty for P+ (every row before the column).
    pub fn record_id(&self, game: &Game) -> String {
        if self.is_default(&game.id) {
            String::new()
        } else {
            game.id.clone()
        }
    }

    pub fn plays(&self, game: &Game, mode: Mode) -> bool {
        if game.retired {
            return false;
        }
        if self.is_default(&game.id) && game.modes.is_empty() {
            return true;
        }
        if game.modes.is_empty() {
            MOD_MODES.contains(&mode.name())
        } else {
            game.modes.iter().any(|m| m == mode.name())
        }
    }

    /// A mode's rules for a game: its own entry, else the shared one.
    pub fn rules(&self, game: &Game, mode: Mode, shared: &Rulesets) -> ModeRules {
        game.rulesets.get(mode.name()).cloned().unwrap_or_else(|| shared.for_mode(mode))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COBALT: &str = "Cobalt:ebd84436bb4cfa166beb80d998d6f602";

    #[test]
    fn the_default_file_has_pplus_and_the_three_mods() {
        let g = Games::default();
        assert_eq!(g.default_game().id, "pplus");
        assert_eq!(g.resolve("").unwrap().id, "pplus");
        // Any codeset in P+'s folder is P+.
        assert_eq!(g.resolve("Project+:bc298983bc1e2e55afc2156e77069341").unwrap().id, "pplus");
        assert_eq!(g.resolve("Project+:00000000000000000000000000000000").unwrap().id, "pplus");
        // The mods by their exact keys: the netplay and the offline launcher's.
        assert_eq!(g.resolve(COBALT).unwrap().id, "cobalt-1.35.2");
        assert_eq!(g.resolve("Cobalt:87845816f72b1a5c3dd1c9f816c3bcff").unwrap().id, "cobalt-1.35.2");
        // Cobalt 1.34 is retired: its keys are an unknown build's, its entry kept for its replays, and 1.35
        // plays on its ladder.
        assert_eq!(g.resolve("Cobalt:fe22b89a8cf4cdaac89bc39227111c9f"), Err(UnknownGame("Cobalt".into())));
        assert_eq!(g.resolve("Cobalt:ee8a6422b0cd2077861a51574b09e742"), Err(UnknownGame("Cobalt".into())));
        assert!(g.get("cobalt-1.34").retired && !g.plays(g.get("cobalt-1.34"), Mode::Unranked));
        // So is 1.35 (and its refresh 1.35.1, same keys): 1.35.2 changed BOOST.GCT, a key's codeset.
        assert_eq!(g.resolve("Cobalt:ddf5a650825fa98d7a81d83351f091aa"), Err(UnknownGame("Cobalt".into())));
        assert_eq!(g.resolve("Cobalt:76f206408cd31b2404112978161fe302"), Err(UnknownGame("Cobalt".into())));
        assert!(g.get("cobalt-1.35").retired && !g.plays(g.get("cobalt-1.35"), Mode::Unranked));
        assert_eq!(g.get("cobalt-1.35").catalog_release.as_deref(), Some("1.35.1"));
        assert_eq!(
            (g.ladder("cobalt-1.35.2"), g.ladder("cobalt-1.35"), g.ladder("cobalt-1.34")),
            ("cobalt-1.34".into(), "cobalt-1.34".into(), "cobalt-1.34".into())
        );
        assert_eq!(g.resolve("P+Ex:812d2df3a26681ce57c335c54e675a8a").unwrap().id, "pex-1.8");
        assert_eq!(g.resolve("Cobalt:00000000000000000000000000000000"), Err(UnknownGame("Cobalt".into())));
        assert_eq!(g.resolve("REX:812d2df3a26681ce57c335c54e675a8a"), Err(UnknownGame("REX".into())));
        // REX 0.5 (folder "rex_"), booted from its own .elf launchers.
        assert_eq!(g.resolve("rex_:747b3fc31200c2aea36293fa91b2c657").unwrap().id, "rex-0.5");
        assert_eq!(g.resolve("rex_:2ca73eed0dbd9a83044d040a74bede71").unwrap().id, "rex-0.5");
        assert_eq!(g.get("rex-0.5").name, "REX 0.5");
        // REX bans its Metal Mario (an L-load, 0xA1) online; Raturdays plays its rebalanced one.
        // Cobalt bans its L-loads and hidden fighters (Daisy, Palutena, Dr. Mario, the special
        // Roy/Falco/Wolf, Kirby's Knuckle Joe, ...; Knuckles 0x60's fighter is not on the card), none on its roster.
        assert_eq!(g.get("rex-0.5").banned_characters, vec![0xA1]);
        assert!(g.get("rplus-2027.01.01").banned_characters.is_empty());
        assert_eq!(
            g.get("cobalt-1.35.2").banned_characters,
            vec![0x47, 0x49, 0x4A, 0x4B, 0x4C, 0x54, 0x5A, 0x5C, 0x5E, 0x5F, 0x60, 0x61, 0x6A, 0x71, 0x7A, 0x7B, 0x7C]
        );
        // P+Ex's hash under Cobalt's folder is not Cobalt.
        assert!(g.resolve("Cobalt:812d2df3a26681ce57c335c54e675a8a").is_err());
        assert_eq!(g.resolve("nonsense"), Err(UnknownGame("nonsense".into())));
        assert!(g.resolve(&"x".repeat(200)).is_err());
        assert_eq!(g.record_id(g.resolve("").unwrap()), "");
        assert_eq!(g.record_id(g.resolve(COBALT).unwrap()), "cobalt-1.35.2");
        assert_eq!(g.get("cobalt-1.35.2").name, "Cobalt 1.35.2");
        assert_eq!(g.get("cobalt-1.34").name, "Cobalt 1.34");
        // Cobalt's stage select has its own turn line place (the header strip right of "STAGE
        // SELECT", c4a68f336) and Brawl's own cards (the pencil at the plate's right end); P+
        // Ex's art is P+'s.
        let cobalt = g.get("cobalt-1.35.2").layout.clone().unwrap();
        assert_eq!(cobalt.sss_line, Some([276.0, -359.0, 596.0, -399.0, 0.8]));
        assert_eq!(cobalt.card_plates, Some([-22.6, 14.5, 4.3]));
        // Its bar is P+'s but for the room's ruleset line, a column under the host's lines.
        assert_eq!(cobalt.css_bar.map(|b| b[10]), Some(-905.0));
        assert!(cobalt.css_buttons.is_none());
        assert!(g.get("pex-1.8").layout.is_none() && g.get("").layout.is_none());
        // REX's own stage select header and bar, its buttons as words, P+'s card; its own launcher.
        let rex = g.get("rex-0.5").layout.clone().unwrap();
        assert!(rex.sss_line.is_some() && rex.css_bar.is_some() && rex.card_plates.is_none());
        assert_eq!(rex.css_buttons.unwrap()[3][1], 527.0);
        // Ranked's stage select cards beside REX's full-width stage page; P+'s for Cobalt.
        assert_eq!(rex.sss_cards.map(|c| c[4]), Some(0.52));
        assert!(cobalt.sss_cards.is_none());
        // The room's ruleset line as a column under the host's lines where the grid covers it
        // (Cobalt), dark on vBrawl's light art; P+'s one white line for REX.
        assert_eq!(cobalt.css_text.map(|t| t[3]), Some(1.0));
        assert_eq!(g.get("vbrawl-v4").layout.clone().unwrap().css_text.map(|t| t[0]), Some(0.0));
        assert!(rex.css_text.is_none());
        assert!(g.get("rex-0.5").own_launcher && !g.get("cobalt-1.35.2").own_launcher);
        // one plugin for every build (game-code/PPOnline/include/variant.h): an older table's file name is ignored
        let named = r#"{"games": [{"id": "pplus", "name": "P+", "folder": "Project+", "plugin": "rex"}]}"#;
        assert_eq!(Games::parse(named).unwrap().get("").id, "pplus");
        // a layout group of another length, or a number no screen has
        let bad = |layout: &str| {
            Games::parse(&format!(
                r#"{{"games": [{{"id": "pplus", "name": "P+", "folder": "Project+"}},
                   {{"id": "m", "name": "M", "folder": "M", "codes": ["{}"], "layout": {layout}}}]}}"#,
                "0".repeat(32)
            ))
            .is_err()
        };
        assert!(bad(r#"{"sssLine": [1, 2, 3, 4]}"#) && bad(r#"{"cardPlates": [1, 2, 1e9]}"#) && bad(r#"{"row": 1}"#));
        assert!(bad(r#"{"sssCards": [1, 2, 3, 4]}"#) && !bad(r#"{"sssCards": [-36.7, -6, 37, -6, 0.52]}"#));
        assert!(bad(r#"{"sssHint": [27, 16]}"#) && bad(r#"{"sssHint": [27, 16, 0]}"#) && !bad(r#"{"sssHint": [27, 16, 2.5]}"#));
        assert!(bad(r#"{"cssText": [300, 0, 0, 1, 0]}"#) && !bad(r#"{"cssText": [0, 0, 0, 1, 0.5]}"#));
        assert!(bad(r#"{"hazards": [2]}"#) && bad(r#"{"hazards": [0.5]}"#) && !bad(r#"{"hazards": [1]}"#));
        assert!(!bad(r#"{"cardPlates": [1, 2, 3]}"#));
        // the hand's rects on own-placed cards (Combo Mode): three rows of four, each a real rect
        assert!(bad(r#"{"cardRects": [-8, 6.5, -9.5, 8.5]}"#) && bad(r#"{"cardRects": [[1, 0, 0, 1], [0, 1, 0, 1], [0, 1, 0, 1]]}"#));
        assert!(!bad(r#"{"cardRects": [[-8, 6.5, -9.5, 8.5], [-5, 7, -9.3, -6], [-8, -4.3, 4.5, 8]]}"#));
        assert!(g.get("combo-1.2.1").layout.as_ref().and_then(|l| l.card_rects).is_some());
        // The Final Smash guard (bug report #784): Combo Mode's alone, a 0 or 1
        assert!(bad(r#"{"finalSmashGuard": [2]}"#) && bad(r#"{"finalSmashGuard": true}"#) && !bad(r#"{"finalSmashGuard": [0]}"#));
        for game in g.all() {
            let on = game.layout.as_ref().and_then(|l| l.final_smash_guard) == Some([1.0]);
            assert_eq!(on, game.folder == "ComboMode+/rsbe", "{}", game.id);
        }
        assert_eq!(g.get("").id, "pplus");
        assert_eq!(g.get("gone-9.9").id, "pplus");
    }

    #[test]
    fn mods_play_direct_unranked_and_rooms() {
        let g = Games::default();
        let (pplus, pex) = (g.get("pplus"), g.get("pex-1.8"));
        let (cobalt, rex) = (g.get("cobalt-1.35.2"), g.get("rex-0.5"));
        // Every game can play every mode (2026-12-07); the table's `modes` are each game's switch (docs/design/every-game.md).
        // Ranked stays off on P+ Ex until it is played there (card 1297); vBrawl V4 has it since 2026-12-08.
        for mode in [Mode::Ranked, Mode::Unranked, Mode::Direct, Mode::Teams, Mode::Twos] {
            for game in [pplus, pex, cobalt, rex, g.get("vbrawl-v4")] {
                let off = mode == Mode::Ranked && game.id == "pex-1.8";
                assert_eq!(g.plays(game, mode), !off, "{} {mode:?}", game.id);
            }
        }
        assert_eq!(g.mode_names(rex), vec!["ranked", "unranked", "direct", "teams", "twos"]);
        // Their Ranked plays their own stages, never P+'s ids.
        let shared = Rulesets::parse(crate::ruleset::DEFAULT_RULESETS).unwrap();
        assert_eq!(g.rules(cobalt, Mode::Ranked, &shared).starters, vec![25, 33, 1, 46, 74]);
        assert_eq!(g.rules(rex, Mode::Ranked, &shared).starters, vec![1, 4, 41, 33, 46]);
        let all = Games::parse(
            r#"{"games": [{"id": "a", "name": "A", "folder": "A"},
                           {"id": "b", "name": "B", "folder": "B", "codes": ["00000000000000000000000000000000"],
                            "modes": ["ranked", "unranked"]}]}"#,
        )
        .unwrap();
        assert!(all.plays(all.get("b"), Mode::Ranked) && !all.plays(all.get("b"), Mode::Direct));
    }

    #[test]
    fn a_mod_has_its_own_stages_or_the_shared_ones() {
        let g = Games::default();
        let shared = Rulesets::parse(crate::ruleset::DEFAULT_RULESETS).unwrap();
        let (pplus, cobalt, pex) = (g.get("pplus"), g.get("cobalt-1.35.2"), g.get("pex-1.8"));
        // P+Ex's stage select is P+'s: the shared lists.
        for mode in [Mode::Unranked, Mode::Direct] {
            assert_eq!(g.rules(pplus, mode, &shared), shared.for_mode(mode));
            assert_eq!(g.rules(pex, mode, &shared), shared.for_mode(mode));
        }
        // Cobalt's (the user's Ranked list, 2026-12-10; srStageKind as Cobalt's stage slots
        // number them, launcher game_stages.ts). Starters Castle Siege 0x19, Smashville 0x21,
        // Battlefield 0x01, Pokémon Stadium 2 0x2E, Radical Highway 0x4A; counterpicks Green
        // Hill Zone 0x23, Frigate Husk 0x0C, Final Destination 0x02, Skyworld 0x1E (Temple of
        // Time and Luigi's Mansion left it). 2v2 and a room's default lists are those nine. The
        // casual list (Unranked, Direct, a room's default's random stages) is Cobalt's own
        // default random stage switch, stage for stage (bug report #583: its card's
        // pf/stage/switch/Switch00.rss, preset 0, which Cobalt loads offline), in that file's
        // stage select order. It was the ten and the rest of P+'s first page's places, nine of
        // them stages that switch has off (Luigi's Mansion, Bowser's Castle, Dream Land...).
        let starters = [0x19, 0x21, 0x01, 0x2E, 0x4A];
        let counterpicks = [0x23, 0x0C, 0x02, 0x1E];
        let ranked_nine: Vec<u16> = starters.iter().chain(&counterpicks).copied().collect();
        let casual: Vec<u16> = vec![
            0x2A, 0x19, 0x47, 0x49, 0x13, 0x15, 0x46, 0x18, 0x07, 0x17, 0x52, 0x23, 0x02, 0x0C, 0x1E, 0x4C, 0x29,
            0x25, 0x09, 0x21, 0x01, 0x2E, 0x4A, 0x1F, 0x33, 0x16, 0x22, 0x4F, 0x50,
        ];
        assert_eq!(cobalt.starters, starters);
        assert_eq!(cobalt.counterpicks, counterpicks);
        assert_eq!(cobalt.stage_select.len(), 61);
        let ranked = g.rules(cobalt, Mode::Ranked, &shared);
        assert_eq!(ranked.starters, starters);
        assert_eq!(ranked.stages.len(), 9);
        assert_eq!(g.rules(cobalt, Mode::Twos, &shared).stages, ranked_nine);
        for mode in [Mode::Unranked, Mode::Direct] {
            let r = g.rules(cobalt, mode, &shared);
            assert_eq!(r.stages, casual, "{mode:?}");
            assert_eq!(r.items, 0);
            // No Fountain of Dreams in Cobalt's list: no stage keeps its hazards.
            assert!(r.rules.hazard_stages.is_empty());
            assert_eq!(r.rules.stocks, 4);
        }
        assert_eq!(g.rules(cobalt, Mode::Unranked, &shared).rules.pause, common::rules::Pause::Hold);
        assert_eq!(g.rules(cobalt, Mode::Direct, &shared).rules.pause, common::rules::Pause::Normal);
        // Cobalt plays auto L-cancel on in every mode, rooms too (they play Direct's rules; board
        // card, 2026-12-09); P+ and the other games keep it off.
        for mode in [Mode::Ranked, Mode::Unranked, Mode::Direct, Mode::Twos] {
            assert!(g.rules(cobalt, mode, &shared).rules.auto_l_cancel, "{mode:?}");
            for other in ["pplus", "pex-1.8", "rex-0.5", "rplus-2027.01.01", "vbrawl-v4"] {
                assert!(!g.rules(g.get(other), mode, &shared).rules.auto_l_cancel, "{other} {mode:?}");
            }
        }
        assert!(pex.starters.is_empty() && pplus.starters.is_empty());
    }

    /// A game whose stages always play their hazards (layout `hazards` 1: REX, Raturdays, vBrawl;
    /// 2026-12-08) has them on in every mode, with no stage of its own; P+'s mods keep P+'s switch.
    #[test]
    fn a_game_without_a_hazard_switch_plays_hazards_on() {
        let g = Games::default();
        let shared = Rulesets::parse(crate::ruleset::DEFAULT_RULESETS).unwrap();
        let kind = |id: &str| common::rooms::hazards_of(g.get(id).layout.as_ref());
        for id in ["rex-0.5", "rplus-2027.01.01", "vbrawl-v4"] {
            assert_eq!(kind(id), common::rooms::HAZARDS_NONE, "{id}");
            for mode in [Mode::Ranked, Mode::Unranked, Mode::Direct, Mode::Twos] {
                let r = g.rules(g.get(id), mode, &shared).rules;
                assert!(r.hazards && r.hazard_stages.is_empty(), "{id} {mode:?}");
            }
        }
        for id in ["pplus", "cobalt-1.35.2", "pex-1.8"] {
            assert_eq!(kind(id), common::rooms::HAZARDS_PER_STAGE, "{id}");
        }
    }

    /// One casual list per game (2026-12-08): Unranked's stages are what Direct draws from (and a
    /// room's default, `rooms::RoomBook::random_stages`); a room's default lists are the game's
    /// Ranked ones, as P+ default's are P+'s Ranked nine.
    #[test]
    fn every_game_draws_its_casual_stages_from_one_list() {
        let g = Games::default();
        let shared = Rulesets::parse(crate::ruleset::DEFAULT_RULESETS).unwrap();
        let sorted = |mut v: Vec<u16>| {
            v.sort();
            v
        };
        for game in g.all() {
            let casual = sorted(g.rules(game, Mode::Unranked, &shared).stages);
            assert!(!casual.is_empty(), "{}", game.id);
            assert_eq!(sorted(g.rules(game, Mode::Direct, &shared).stages), casual, "{}: Direct", game.id);
            if !game.starters.is_empty() {
                let room: Vec<u16> = game.starters.iter().chain(&game.counterpicks).copied().collect();
                let ranked = g.rules(game, Mode::Ranked, &shared);
                assert_eq!(sorted(room), sorted(ranked.stages.clone()), "{}: a room's default", game.id);
                assert_eq!(sorted(game.starters.clone()), sorted(ranked.starters), "{}: starters", game.id);
            }
        }
    }

    /// `tables` (the launcher's, docs/design/mod-releases.md section 11) names another entry with tables of its
    /// own; the table keeps the file as read, for launchers (`GET /games`).
    #[test]
    fn the_file_has_a_version_and_a_table_without_one_is_version_0() {
        assert!(Games::parse(DEFAULT_GAMES).unwrap().version() >= 1);
        let none = r#"{"games": [{"id": "pplus", "name": "Project+", "folder": "Project+"}]}"#;
        assert_eq!(Games::parse(none).unwrap().version(), 0);
        let text = r#"{"version": "2", "games": [{"id": "pplus", "name": "Project+", "folder": "Project+"}]}"#;
        assert!(Games::parse(text).is_err());
    }

    #[test]
    fn a_release_may_take_another_entrys_launcher_tables() {
        let g = Games::default();
        assert_eq!(g.get("cobalt-1.35.2").tables.as_deref(), Some("cobalt-1.35"));
        assert_eq!(g.get("cobalt-1.35").tables, None);
        assert_eq!(&*g.json(), DEFAULT_GAMES);
        let with = |tables: &str| {
            let mut v: serde_json::Value = serde_json::from_str(DEFAULT_GAMES).unwrap();
            let games = v["games"].as_array_mut().unwrap();
            let at = games.iter().position(|e| e["id"] == "rplus-2027.01.01").unwrap();
            games[at]["tables"] = serde_json::json!(tables);
            Games::parse(&v.to_string())
        };
        assert!(with("rex-raturdays-1.2.0").is_ok());
        for bad in ["rplus-2027.01.01", "gone-1.0", "cobalt-1.35.2", "", "pplus"] {
            let err = with(bad).unwrap_err().to_string();
            assert!(err.contains("tables"), "{bad}: {err}");
        }
    }

    #[test]
    fn rex_plays_pplus_stages_by_its_own_kinds() {
        // REX 0.5 plays P+'s lists (P+'s legal stage list, 2026-11-16), the
        // same stages by name in REX's own slots (its StageTable.asm): Temple of Time is REX's
        // 0x29 (P+ 0x09), Fountain of Dreams 0x07 (P+ 0x1F), Metal Cavern 0x79 (P+ 0x05),
        // Bowser's Castle 0x6B (P+ 0x06); the rest have P+'s kinds.
        let g = Games::default();
        let shared = Rulesets::parse(crate::ruleset::DEFAULT_RULESETS).unwrap();
        let rex = g.get("rex-0.5");
        let to_rex = |k: u16| match k {
            0x09 => 0x29,
            0x1F => 0x07,
            0x05 => 0x79,
            0x06 => 0x6B,
            k => k,
        };
        let starters: Vec<u16> = common::rules::PPLUS_STARTERS.iter().map(|&k| to_rex(k)).collect();
        assert_eq!(rex.starters, starters);
        let counterpicks: Vec<u16> = common::rules::PPLUS_COUNTERPICKS.iter().map(|&k| to_rex(k)).collect();
        assert_eq!(rex.counterpicks, counterpicks);
        // P+'s Yoshi's Island (0x0D) and Dead Line (0x44) are not in REX: its 0x0D is Flower Garden
        // and its 0x44 Gaur Plain, so they are left out.
        assert!(!rex.stage_select.is_empty());
        for mode in [Mode::Unranked, Mode::Direct, Mode::Twos] {
            let (p, r) = (shared.for_mode(mode), g.rules(rex, mode, &shared));
            let want: Vec<u16> = p.stages.iter().filter(|&&k| k != 0x0D && k != 0x44).map(|&k| to_rex(k)).collect();
            assert_eq!(r.stages, want, "{mode:?}");
            assert_eq!(r.items, p.items);
            // REX's stages always play their hazards (no switch: its Fountain of Dreams' platforms
            // move with the hazard bit set, seen 2026-12-08), so its rules have them on.
            assert_eq!(p.rules.hazard_stages, vec![0x1F]);
            let want = common::rules::MatchRules { hazards: true, hazard_stages: vec![], ..p.rules.clone() };
            assert_eq!(r.rules, want, "{mode:?}");
        }
    }

    /// vBrawl V4 is vanilla Brawl's stages in vanilla's slots (its pf/stage/switch/SwitchFF.rss
    /// pages through their slot table; names from pf/stage/stageslot/<kind>.asl): P+ put its own
    /// stages in vanilla slots, so P+'s lists name other stages there (0x09 is Pirate Ship, 0x2E
    /// Pokémon Stadium 1, 0x14 Pokémon Stadium 2). Its lists are vanilla Brawl's competitive ones
    /// (a Brawl player's list from a board card, 2026-12-22: no Castle Siege in Ranked and 2v2).
    /// Unranked and Direct add Castle Siege; PictoChat, whose drawings come and go, left them on
    /// 2026-12-31 (bug report #1201), and Pokémon Stadium 1, which left with it, is back. Never Pokémon
    /// Stadium 2.
    #[test]
    fn vbrawl_plays_vanilla_stages() {
        let g = Games::default();
        let shared = Rulesets::parse(crate::ruleset::DEFAULT_RULESETS).unwrap();
        let vb = g.get("vbrawl-v4");
        assert_eq!(vb.stage_select.len(), 41);
        // Starters Battlefield, Final Destination, Smashville, Yoshi's Island, Lylat Cruise;
        // counterpicks Pokémon Stadium 1, Frigate Orpheon, Halberd, Delfino Plaza.
        assert_eq!(vb.starters, [0x01, 0x02, 0x21, 0x0D, 0x13]);
        let ranked = g.rules(vb, Mode::Ranked, &shared);
        assert_eq!(ranked.starters, vb.starters);
        assert_eq!(ranked.stages.len(), 9);
        let counterpicks: Vec<u16> = ranked.stages.iter().copied().filter(|s| !vb.starters.contains(s)).collect();
        assert_eq!(counterpicks, [0x2E, 0x0C, 0x0E, 0x03]);
        assert_eq!(vb.counterpicks, counterpicks);
        // 2v2 plays Ranked's stages; Unranked and Direct add Castle Siege 0x19.
        assert_eq!(g.rules(vb, Mode::Twos, &shared).stages, [0x01, 0x02, 0x21, 0x0D, 0x13, 0x2E, 0x0C, 0x0E, 0x03]);
        for mode in [Mode::Unranked, Mode::Direct] {
            let want = [0x01, 0x02, 0x21, 0x0D, 0x13, 0x2E, 0x0C, 0x0E, 0x03, 0x19];
            assert_eq!(g.rules(vb, mode, &shared).stages, want, "{mode:?}");
        }
        // No Pokémon Stadium 2 anywhere. No Fountain of Dreams: no stage keeps its hazards.
        for mode in [Mode::Ranked, Mode::Unranked, Mode::Direct, Mode::Twos] {
            assert!(!g.rules(vb, mode, &shared).stages.contains(&0x14), "{mode:?}: Pokémon Stadium 2");
            let r = g.rules(vb, mode, &shared);
            assert!(r.rules.hazard_stages.is_empty(), "{mode:?}");
            assert!(!r.stages.contains(&0x09), "{mode:?}: Pirate Ship");
        }
        // The MK stage clause (board card, 2026-12-13): Ranked plays it, and its rules menu's DAMAGE
        // GAUGE line is it; no other game has it.
        assert!(ranked.rules.mk_stage_clause);
        for mode in [Mode::Unranked, Mode::Direct, Mode::Twos] {
            assert!(!g.rules(vb, mode, &shared).rules.mk_stage_clause, "{mode:?}");
        }
        // The Ice Climbers clause with it, and a ledge grab limit of 30 in every mode (board card,
        // 2026-12-22); no other game has the clause, and Brawl Minus alone a limit (its own, 40).
        assert!(ranked.rules.ics_fd_clause);
        for mode in [Mode::Ranked, Mode::Unranked, Mode::Direct, Mode::Twos] {
            assert_eq!(g.rules(vb, mode, &shared).rules.ledge_grab_limit, 30, "{mode:?}");
        }
        for other in g.all().iter().filter(|o| o.id != vb.id) {
            for mode in [Mode::Ranked, Mode::Unranked, Mode::Direct] {
                let r = g.rules(other, mode, &shared).rules;
                let limit = if other.id == "minus-5.1.5" { 40 } else { 0 };
                assert!(!r.ics_fd_clause && r.ledge_grab_limit == limit, "{} {mode:?}", other.id);
            }
        }
        assert_eq!(vb.layout.as_ref().and_then(|l| l.mk_clause), Some([1.0]));
        for other in g.all().iter().filter(|o| o.id != vb.id) {
            assert!(other.layout.as_ref().and_then(|l| l.mk_clause).is_none(), "{}", other.id);
            assert!(!g.rules(other, Mode::Ranked, &shared).rules.mk_stage_clause, "{}", other.id);
        }
    }

    /// Combo Mode 1.2.1: its files are in "ComboMode+/rsbe" and its codesets one folder up, in
    /// "ComboMode+" (core's GameBuild CodeFolders), so the key is the file folder and the codesets
    /// read there. Its stage select is the 49 stages of its three pages (14/14/21). Its legal
    /// stages are its first page but The Pit 0x45 (a smaller Final Destination, banned): Unranked
    /// and Direct play those 13. Ranked (and 2v2, a room's default) the first ten, five each
    /// (the user's list, 2026-12-13: Final Destination a counterpick, the rest as P+'s): starters
    /// Battlefield 0x01, Pokémon Stadium 3 0x14, Smashville 0x21, Yoshi's Island 0x0D, Wario Land
    /// 0x41; counterpicks Final Destination (Melee) 0x02, Snowman's Land 0x40 (Dream Land's
    /// layout, a P+ counterpick), Green Hill Zone 0x43, Delfino Plaza 0x03, Frigate Husk 0x42. Olimar 0x1A and Greninja 0x44 (RANDOM's extra
    /// fighters, unfinished: they crash) do not play online. Every mode is 4 stocks, 8 minutes.
    #[test]
    fn combo_mode_reads_its_codesets_a_folder_up() {
        let g = Games::default();
        let shared = Rulesets::parse(crate::ruleset::DEFAULT_RULESETS).unwrap();
        assert_eq!(g.resolve("ComboMode+/rsbe:1176eda1848df7dc6ecdc40b9e3abb03").unwrap().id, "combo-1.2.1");
        assert_eq!(g.resolve("ComboMode+/rsbe:8ba7f4796a8ea25e189bae6bf45a381c").unwrap().id, "combo-1.2.1");
        assert!(g.resolve("ComboMode+/rsbe:00000000000000000000000000000000").is_err());
        let combo = g.get("combo-1.2.1");
        assert!(combo.own_launcher);
        // 49 on its stage select, The Pit off ours (the launcher takes it off the card's pages).
        assert_eq!(combo.stage_select.len(), 48);
        assert_eq!(combo.starters.len(), 5);
        for mode in [Mode::Ranked, Mode::Unranked, Mode::Direct, Mode::Twos] {
            let r = g.rules(combo, mode, &shared);
            assert!(r.stages.iter().all(|s| combo.stage_select.contains(s)), "{mode:?}");
            assert!(r.rules.hazard_stages.is_empty(), "{mode:?}");
        }
        let ranked = g.rules(combo, Mode::Ranked, &shared);
        let counterpicks: Vec<u16> = ranked.stages.iter().copied().filter(|s| !combo.starters.contains(s)).collect();
        assert_eq!(combo.counterpicks, counterpicks);
        assert_eq!(combo.starters, [0x01, 0x14, 0x21, 0x0D, 0x41]);
        assert_eq!(counterpicks, [0x02, 0x40, 0x43, 0x03, 0x42]);
        assert_eq!(g.rules(combo, Mode::Twos, &shared).stages, ranked.stages);
        let casual = [0x01, 0x02, 0x14, 0x21, 0x0D, 0x40, 0x41, 0x43, 0x03, 0x42, 0x44, 0x46, 0x47];
        for mode in [Mode::Unranked, Mode::Direct] {
            assert_eq!(g.rules(combo, mode, &shared).stages, casual, "{mode:?}");
        }
        assert!(!combo.stage_select.contains(&0x45), "The Pit");
        assert_eq!(combo.banned_characters, vec![0x1A, 0x44]);
        // 4 stocks, 8 minutes, as Project M plays (the user's, 2026-12-13).
        for mode in [Mode::Ranked, Mode::Unranked, Mode::Direct, Mode::Twos] {
            let r = g.rules(combo, mode, &shared).rules;
            assert_eq!((r.stocks, r.time_minutes), (4, 8), "{mode:?}");
        }
    }

    /// Brawl Minus 5.1.5 (docs/design/brawl-minus.md): its own card and our copy with the plugin loader's
    /// codes are two keys of one game. Ranked's list is Minus's 5.1.5 tournament ruleset (2026-12-25): starters
    /// Battlefield, Final Destination, Smashville, Spear Pillar, Brawl Minus Arena; counterpicks Lylat Cruise,
    /// WarioWare, Yoshi's Story; three bans, a ledge grab limit of 40 and Lucario's 999% taunt off. 2v2, Unranked
    /// and Direct play Sarah's thirteen, those but WarioWare and six more.
    #[test]
    fn brawl_minus_plays_its_official_lists() {
        let g = Games::default();
        let shared = Rulesets::parse(crate::ruleset::DEFAULT_RULESETS).unwrap();
        for key in ["79c664131758faa3c12f093162b6d4dd", "7ab01604e9d79eb27c493c62e67e19da"] {
            assert_eq!(g.resolve(&format!("Minusery:{key}")).unwrap().id, "minus-5.1.5");
        }
        let minus = g.get("minus-5.1.5");
        assert!(minus.own_launcher);
        assert_eq!(minus.starters, [0x01, 0x02, 0x21, 0x15, 0x61]);
        assert_eq!(minus.counterpicks, [0x13, 0x1C, 0x2A]);
        assert!(minus.no_max_aura && g.all().iter().filter(|o| o.no_max_aura).count() == 1);
        // Princess Peach's Castle 0x5D has a place on its stage select and no stage list on the card.
        assert_eq!(minus.stage_select.len(), 60);
        assert!(!minus.stage_select.contains(&0x5D));
        let eight: Vec<u16> = minus.counterpicks.iter().chain(&minus.starters).copied().collect();
        let casual = vec![0x01, 0x02, 0x08, 0x0D, 0x13, 0x62, 0x15, 0x61, 0x21, 0x24, 0x2A, 0x23, 0x2D];
        for (mode, stages) in [(Mode::Ranked, &eight), (Mode::Twos, &casual), (Mode::Unranked, &casual), (Mode::Direct, &casual)] {
            let r = g.rules(minus, mode, &shared);
            assert_eq!(&r.stages, stages, "{mode:?}");
            assert_eq!((r.rules.stocks, r.rules.time_minutes), (4, 8), "{mode:?}");
            assert_eq!((r.rules.ledge_grab_limit, r.bans), (40, (mode == Mode::Ranked).then_some(3)), "{mode:?}");
            // its stages always play their hazards (Pokémon Stadium 2, frozen in Ranked and 2v2 until
            // 2026-12-25, is in no list any more)
            assert!(r.rules.hazards && r.rules.hazard_stages.is_empty(), "{mode:?}");
        }
        assert_eq!(minus.layout.clone().unwrap().hazards, Some([1.0]));
    }

    /// REX Raturdays TE 1.2.0's own stage table (its Source/Project+/StageTable.asm and
    /// pf/stage/stageslot): 0x07 is Q*bert, 0x0C Lumine Hall and 0x1F Brinstar there, not REX's
    /// Fountain of Dreams and Frigate Husk. Its lists (the user's Ranked list, 2026-12-07):
    /// starters Battlefield 0x01, REX 0x5E, Malt Shop 0x4D, Lumine Hall 0x0C, Pokémon Stadium 2
    /// 0x2E; counterpicks Green Hill Zone 0x23, Dive to the Heart 0x4F, High Charity 0x75, Fancy
    /// Ruins 0x76. 2v2 and a room's default lists are those nine. The casual list (Unranked,
    /// Direct, a room's default's random stages)
    /// adds Ratura 0x72, Q*bert 0x07, Dream Land 0x2D, Yoshi's Story 0x2A, Golden Temple 0x77 and
    /// Metal Cavern 0x79.
    #[test]
    fn raturdays_plays_its_own_numbers() {
        let g = Games::default();
        let shared = Rulesets::parse(crate::ruleset::DEFAULT_RULESETS).unwrap();
        let rat = g.get("rplus-2027.01.01");
        let starters = [0x01, 0x5E, 0x4D, 0x0C, 0x2E];
        let counterpicks = [0x23, 0x4F, 0x75, 0x76];
        let casual_more = [0x72, 0x07, 0x2D, 0x2A, 0x77, 0x79];
        let ranked_nine: Vec<u16> = starters.iter().chain(&counterpicks).copied().collect();
        let casual: Vec<u16> = ranked_nine.iter().chain(&casual_more).copied().collect();
        assert_eq!(rat.starters, starters);
        assert_eq!(rat.counterpicks, counterpicks);
        assert!(g.plays(rat, Mode::Ranked));
        let ranked = g.rules(rat, Mode::Ranked, &shared);
        assert_eq!(ranked.starters, starters);
        assert_eq!(ranked.stages.len(), 9);
        assert_eq!(g.rules(rat, Mode::Twos, &shared).stages, ranked_nine);
        for mode in [Mode::Unranked, Mode::Direct, Mode::Twos] {
            let r = g.rules(rat, mode, &shared);
            if mode != Mode::Twos {
                assert_eq!(r.stages, casual, "{mode:?}");
            }
            // 0x07 is Q*bert here, not Fountain of Dreams: no stage keeps its hazards.
            assert!(r.rules.hazard_stages.is_empty(), "{mode:?}");
        }
    }

    /// A build's `stageSelect`: its lists' stages must be on it, and it needs its own list for
    /// every mode it plays.
    #[test]
    fn a_stage_select_checks_the_builds_lists() {
        let entry_of = |select: &str, rest: &str| {
            format!(
                r#"{{"games": [{{"id": "a", "name": "A", "folder": "A"}}, {{"id": "b", "name": "B", "folder": "B",
                    "codes": ["00000000000000000000000000000000"], "stageSelect": {select}, {rest}}}]}}"#
            )
        };
        let entry = |rest: &str| entry_of("[1, 2, 3, 4, 5, 6]", rest);
        let own = r#""rulesets": {"direct": {"stages": [1, 2]}, "unranked": {"stages": [1, 2, 3]}}"#;
        assert!(Games::parse(&entry(&format!(r#""modes": ["direct", "unranked", "teams"], {own}"#))).is_ok());
        for bad in [
            // a stage not on the select: a mode's list, a hazard stage, a room's starters
            r#""modes": ["direct"], "rulesets": {"direct": {"stages": [1, 7]}}"#.to_string(),
            r#""modes": ["direct"], "rulesets": {"direct": {"stages": [1], "rules": {"hazardStages": [9]}}}"#.into(),
            format!(r#""modes": ["direct", "unranked"], "starters": [1, 2, 3, 4, 9], "counterpicks": [5], {own}"#),
            // a mode it plays without its own list (P+'s shared lists are other stages)
            format!(r#""modes": ["direct", "unranked", "twos"], {own}"#),
            r#""modes": ["teams"], "rulesets": {"unranked": {"stages": [1]}}"#.into(),
            // Ranked without its five starters
            format!(r#""modes": ["ranked"], "rulesets": {{"ranked": {{"stages": [1, 2, 3]}}}}"#),
        ] {
            assert!(Games::parse(&entry(&bad)).is_err(), "{bad}");
        }
        // the select itself: out of range, a stage twice
        let direct = r#""modes": ["direct"], "rulesets": {"direct": {"stages": [1]}}"#;
        assert!(Games::parse(&entry_of("[1, 256]", direct)).is_err());
        assert!(Games::parse(&entry_of("[0, 1]", direct)).is_err());
        assert!(Games::parse(&entry_of("[1, 1]", direct)).is_err());
        assert!(Games::parse(&entry_of("[1]", direct)).is_ok());
    }

    #[test]
    fn a_retired_release_plays_no_more_and_a_new_one_keeps_its_ladder() {
        let code = "00000000000000000000000000000001";
        let json = r#"{"games": [
            {"id": "pplus", "name": "Project+", "folder": "Project+"},
            {"id": "rex-1.1", "name": "REX 1.1", "folder": "rex_", "codes": ["CODE"], "retired": true,
             "catalogId": "rex", "catalogRelease": "1.1"},
            {"id": "rex-1.2", "name": "REX 1.2", "folder": "rex_", "codes": ["CODE"], "ladder": "rex-1.1",
             "modes": ["ranked", "direct"]}
        ]}"#
        .replace("CODE", code);
        let games = Games::parse(&json).unwrap();
        // The key is the new release's (the retired one's is the same, and mm never plays it).
        assert_eq!(games.resolve(&format!("rex_:{code}")).unwrap().id, "rex-1.2");
        let old = games.get("rex-1.1");
        assert!(!games.plays(old, Mode::Direct) && games.mode_names(old).is_empty());
        assert_eq!(games.ladder("rex-1.2"), "rex-1.1");
        assert_eq!(games.ladder("rex-1.1"), "rex-1.1");
        assert_eq!(games.ladder(""), "");
        // Retired alone: an unknown build to mm.
        let alone = r#"{"games": [{"id": "pplus", "name": "P", "folder": "Project+"},
            {"id": "rex-1.1", "name": "REX", "folder": "rex_", "codes": ["CODE"], "retired": true}]}"#
            .replace("CODE", code);
        assert!(Games::parse(&alone).unwrap().resolve(&format!("rex_:{code}")).is_err());
        // Two current entries with one key, a bad ladder, a retired P+: refused.
        for bad in [
            json.replace(r#""retired": true"#, r#""retired": false"#),
            json.replace(r#""ladder": "rex-1.1""#, r#""ladder": "REX 1.1""#),
            json.replace(r#""folder": "Project+"}"#, r#""folder": "Project+", "retired": true}"#),
        ] {
            assert!(Games::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn bad_files_are_refused() {
        let code = "00000000000000000000000000000000";
        for bad in [
            r#"{"games": []}"#.to_string(),
            r#"{"games": [{"id": "A", "name": "A", "folder": "A"}]}"#.into(),
            r#"{"games": [{"id": "a", "name": "", "folder": "A"}]}"#.into(),
            r#"{"games": [{"id": "a", "name": "A", "folder": ""}]}"#.into(),
            r#"{"games": [{"id": "a", "name": "A", "folder": "A"}, {"id": "a", "name": "B", "folder": "B", "codes": ["CODE"]}]}"#
                .replace("CODE", code),
            // A mod without codes, with a bad code, in the default's folder, with a code twice.
            r#"{"games": [{"id": "a", "name": "A", "folder": "A"}, {"id": "b", "name": "B", "folder": "B"}]}"#.into(),
            r#"{"games": [{"id": "a", "name": "A", "folder": "A"}, {"id": "b", "name": "B", "folder": "B", "codes": ["XYZ"]}]}"#.into(),
            r#"{"games": [{"id": "a", "name": "A", "folder": "A"}, {"id": "b", "name": "B", "folder": "A", "codes": ["CODE"]}]}"#
                .replace("CODE", code),
            r#"{"games": [{"id": "a", "name": "A", "folder": "A"}, {"id": "b", "name": "B", "folder": "B", "codes": ["CODE", "CODE"]}]}"#
                .replace("CODE", code),
            r#"{"games": [{"id": "a", "name": "A", "folder": "A", "modes": ["rankd"]}]}"#.into(),
            r#"{"games": [{"id": "a", "name": "A", "folder": "A", "rulesets": {"unranked": {"stages": [1, 1]}}}]}"#.into(),
            r#"{"games": [{"id": "a", "name": "A", "folder": "A", "starters": [1], "counterpicks": [1]}]}"#.into(),
            r#"{"games": [{"id": "a", "name": "A", "folder": "A", "counterpicks": [1]}]}"#.into(),
            r#"{"games": [{"id": "a", "name": "A", "folder": "A", "stagez": [1]}]}"#.into(),
        ] {
            assert!(Games::parse(&bad).is_err(), "{bad}");
        }
        assert!(Games::load(Some("does/not/exist.json")).is_err());
        assert_eq!(Games::load(None).unwrap(), Games::default());
    }
}
