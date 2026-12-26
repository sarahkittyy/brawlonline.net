//! The rules of a match: what the server decides and every client applies before the match
//! starts (`docs/design/room-rules.md` §3). Sent as `get-ticket-resp.rules` (ours; Slippi has no
//! such field and plays one fixed ruleset). Dolphin writes them into the game's SESSION block and
//! the game puts them into Brawl's set rule, the menu record's items, the stage select's hazard
//! switch and P+'s Code Menu (`OnlineMenu::applyRules`); the gameplay session compares what was
//! applied on every machine before the match runs.
//!
//! The defaults are P+'s competitive set (P+ v3.2's "Default Settings Modifier": stock, 4 stocks,
//! damage 1.0, an 8-minute time limit, team attack on, pause on; items off) with stage hazards
//! off (the user's, 2026-10-12; P+'s own default is on). Every field is a line of P+'s rules
//! menu (RULES, MORE RULES, the item switch, the hazard switch); where the game keeps each one is
//! `docs/game-code.md` §14, "Room rules RE".

use serde::{Deserialize, Serialize};

/// Brawl's `GameRule` (`gmSetRule::m_rule`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    Time,
    #[default]
    Stock,
    Coin,
}

/// P+'s PAUSE line (MORE RULES): NORMAL, or HOLD (P+'s "Pause Set to Off -> Hold Start to
/// Pause": START held for 50 frames). P+ has no pause that is off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pause {
    #[default]
    Normal,
    Hold,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct MatchRules {
    pub style: Style,
    /// Stock: the stock count, 1-99.
    pub stocks: u8,
    /// MORE RULES' TIME LIMIT in minutes, for every style (P+: "Stock Time Limit Handles Time
    /// Limit for All Rules"): 1-99 for time and coin; for stock 0-99, 0 = no limit.
    pub time_minutes: u8,
    /// 0.5-2.0 in steps of 0.1 (the rules menu's damage ratio; Brawl keeps it times 10).
    pub damage_ratio: f64,
    pub team_attack: bool,
    pub pause: Pause,
    /// Brawl's item frequency: 0 none, 1 low, 2 medium, 3 high.
    pub item_frequency: u8,
    /// The ITEM SWITCH screen's 8 bytes (the menu record's switches, `+0x818`).
    pub item_switch: [u8; 8],
    /// Stage hazards, for every stage but [`MatchRules::hazard_stages`] (the launcher's "Stage
    /// hazards (default)").
    pub hazards: bool,
    /// The stages whose hazards are the other way from `hazards` (P+'s hazard switch keeps a bit
    /// per stage; the game sets the played stage's at the match setup). At most
    /// [`MAX_HAZARD_STAGES`], each once. Not written when empty, so the hash of every ruleset from
    /// before it (2026-10-26) stays the same and an older client still reads them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hazard_stages: Vec<u16>,
    /// MORE RULES' AUTO L-CANCEL (for every player).
    pub auto_l_cancel: bool,
    /// MORE RULES' INPUT ASSIST (P+'s 3-frame input buffer, for every player).
    pub input_assist: bool,
    /// MORE RULES' SCORE DISPLAY, Brawl's, where a build has it in place of P+'s auto L-cancel
    /// (vBrawl, Combo Mode; on every other build `auto_l_cancel` is that line). Not written when
    /// off, so the hash of every ruleset from before it (2026-12-13) stays the same and an older
    /// client still reads them.
    #[serde(skip_serializing_if = "is_false")]
    pub score_display: bool,
    /// MORE RULES' DAMAGE GAUGE, Brawl's, where a build has it in place of P+'s input assist (as
    /// `score_display`): false hides every player's damage. Not written when on (Brawl's default).
    #[serde(skip_serializing_if = "is_true")]
    pub damage_gauge: bool,
    /// The MK stage clause (vBrawl's, its rules menu's DAMAGE GAUGE line; board card 2026-12-13):
    /// in a game of a set (or a struck game) where one side plays Meta Knight and the other has
    /// none, the other side picks the stage from all of the set's stages, with no strikes, bans or
    /// DSR; a team with one or two Meta Knights is a Meta Knight side. Not written when off, so the
    /// hash of every ruleset from before it stays the same (an older client refuses rules with it).
    #[serde(skip_serializing_if = "is_false")]
    pub mk_stage_clause: bool,
    /// The Ice Climbers' Final Destination clause (vBrawl's; board card, 2026-12-22): in a game of
    /// a set (or a struck game) where one side plays Ice Climbers and the other has none, Final
    /// Destination is not played and the Ice Climbers side's first strike or ban is spent on it
    /// (a side that only picks in that game just cannot pick it). With it, Meta Knight against
    /// Ice Climbers is neither clause's game: the usual steps, Final Destination among them
    /// ([`MatchRules::mk_ics_strikes`]). Set in the launcher only (the
    /// game's rules menu has no line for it: a room's rules edited there keep it). Not written
    /// when off (an older client refuses rules with it).
    #[serde(skip_serializing_if = "is_false")]
    pub ics_fd_clause: bool,
    /// The ledge grab limit (LGL), 0 off: a game that ends on time with a player over it (the
    /// game's own count of their ledge grabs, as its results show it) is lost by that player's
    /// side, whatever the stocks and damage; a team loses when either player is over. When both
    /// sides have a player over it, the time-out is decided as without it. Set in the launcher
    /// only, as `ics_fd_clause`. Not written when 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub ledge_grab_limit: u8,
    /// RULES' STOCK CONTROL (P+'s rename of Brawl's handicap): each player picks their own stock
    /// count on their panel's STOCKS box; a player who picks none plays `stocks`. Stock matches
    /// only, as P+'s menu (the box is hidden in time and coin). Not written when off, so that the
    /// hash of every ruleset from before it stays the same and an older client still reads them
    /// (one that doesn't know the key refuses the rules: "Update to play with these rules.").
    #[serde(skip_serializing_if = "is_false")]
    pub stock_control: bool,
    /// P+'s Special Versus box (docs/design/special-rules.md): the set rule's +0x18..+0x1F. Not
    /// written while every row is off, and a row that is off is left out, so every ruleset from
    /// before it (2026-10-27) keeps its JSON and hash, and an older client refuses rules that use it.
    #[serde(skip_serializing_if = "SpecialRules::is_off")]
    pub special: SpecialRules,
    /// P+'s STAMINA TYPE (its RULES page with stamina on), 1-5: blast zones and knockback in a
    /// stamina match (set rule +7 = type - 1). 1 unless `special.stamina` is stamina, and then
    /// not written.
    #[serde(skip_serializing_if = "is_one")]
    pub stamina_type: u8,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

fn is_true(b: &bool) -> bool {
    *b
}

fn is_one(n: &u8) -> bool {
    *n == 1
}

/// The values of one row of P+'s Special Versus box: off (P+'s OFF) or one of its two values,
/// kept by the game as 0, 1 or 2 in the row's byte of the set rule.
macro_rules! special_row {
    ($(#[$m:meta])* $name:ident { $(#[$m1:meta])* $one:ident = $s1:literal, $(#[$m2:meta])* $two:ident = $s2:literal }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
        pub enum $name {
            #[default]
            #[serde(rename = "off")]
            Off,
            $(#[$m1])*
            #[serde(rename = $s1)]
            $one,
            $(#[$m2])*
            #[serde(rename = $s2)]
            $two,
        }

        impl $name {
            /// The row's byte in the set rule.
            pub fn byte(self) -> u8 {
                self as u8
            }
            pub fn from_byte(b: u8) -> Option<Self> {
                match b {
                    0 => Some(Self::Off),
                    1 => Some(Self::$one),
                    2 => Some(Self::$two),
                    _ => None,
                }
            }
            pub fn is_off(&self) -> bool {
                *self == Self::Off
            }
        }
    };
}

special_row!(
    /// STAMINA: everyone starts at 300%, or P+'s stamina (each player's HP, picked on their panel).
    Stamina { Start300 = "300", Stamina = "stamina" }
);
special_row!(
    /// SIZE: giant or tiny fighters.
    Size { Mega = "mega", Mini = "mini" }
);
special_row!(
    /// ATTACK: P+'s random element hits, or regen (P+'s zero-to-death: damage heals after a second
    /// without being hit; the RULES page's STOCK CONTROL is then its FRAME CONTROL).
    Attack { Element = "element", Regen = "regen" }
);
special_row!(
    /// BODY: metal or invisible fighters.
    Body { Metal = "metal", Clear = "clear" }
);
special_row!(
    /// STATUS: P+'s Turbo (Brawl's curry) or the bunny hood.
    Status { Turbo = "turbo", Bunny = "bunny" }
);
special_row!(
    /// GRAVITY: light or heavy.
    Gravity { Light = "light", Heavy = "heavy" }
);
special_row!(
    /// SPEED: P+'s Wild (Brawl's slow) or fast.
    Speed { Wild = "wild", Fast = "fast" }
);
special_row!(
    /// OTHER: P+'s Final Smash meter (Brawl's fixed camera) or All-Star (a different character
    /// for each stock, each player's roster picked on the character select).
    Other { Meter = "meter", AllStar = "all-star" }
);

/// P+'s Special Versus box: one value per row, in the box's order (the set rule's +0x18..+0x1F).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct SpecialRules {
    #[serde(skip_serializing_if = "Stamina::is_off")]
    pub stamina: Stamina,
    #[serde(skip_serializing_if = "Size::is_off")]
    pub size: Size,
    #[serde(skip_serializing_if = "Attack::is_off")]
    pub attack: Attack,
    #[serde(skip_serializing_if = "Body::is_off")]
    pub body: Body,
    #[serde(skip_serializing_if = "Status::is_off")]
    pub status: Status,
    #[serde(skip_serializing_if = "Gravity::is_off")]
    pub gravity: Gravity,
    #[serde(skip_serializing_if = "Speed::is_off")]
    pub speed: Speed,
    #[serde(skip_serializing_if = "Other::is_off")]
    pub other: Other,
}

impl SpecialRules {
    pub fn is_off(&self) -> bool {
        *self == SpecialRules::default()
    }

    /// The set rule's +0x18..+0x1F.
    pub fn bytes(&self) -> [u8; 8] {
        [
            self.stamina.byte(),
            self.size.byte(),
            self.attack.byte(),
            self.body.byte(),
            self.status.byte(),
            self.gravity.byte(),
            self.speed.byte(),
            self.other.byte(),
        ]
    }

    /// From the set rule's bytes; `None` if one is not 0-2.
    pub fn from_bytes(b: [u8; 8]) -> Option<SpecialRules> {
        Some(SpecialRules {
            stamina: Stamina::from_byte(b[0])?,
            size: Size::from_byte(b[1])?,
            attack: Attack::from_byte(b[2])?,
            body: Body::from_byte(b[3])?,
            status: Status::from_byte(b[4])?,
            gravity: Gravity::from_byte(b[5])?,
            speed: Speed::from_byte(b[6])?,
            other: Other::from_byte(b[7])?,
        })
    }
}

/// P+'s item frequencies past HIGH on its ITEM SWITCH page (Brawl's four, then P+'s): 0 none,
/// 1 low, 2 medium, 3 high, 4 very high, 5 intense, 6 bomb rain (P+'s "Bomb Rain is an Item
/// Frequency Setting": sudden death's bombs).
pub const MAX_ITEM_FREQUENCY: u8 = 6;
/// P+'s stamina types (STAMINA TYPE 1-5).
pub const STAMINA_TYPES: u8 = 5;

/// P+ v3.2's item switch after a fresh boot (its save's default): Stage Items and EX Items on.
pub const PPLUS_ITEM_SWITCH: [u8; 8] = [0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

/// Our default item switch: P+'s with Stage Items (bit 49) off (the user's, 2026-10-13), so a
/// ruleset that turns an item or two on does not also get the stages' items. EX Items stays on.
pub const DEFAULT_ITEM_SWITCH: [u8; 8] = [0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

impl Default for MatchRules {
    fn default() -> Self {
        MatchRules {
            style: Style::Stock,
            stocks: 4,
            time_minutes: 8,
            damage_ratio: 1.0,
            team_attack: true,
            pause: Pause::Normal,
            item_frequency: 0,
            item_switch: DEFAULT_ITEM_SWITCH,
            // Stage hazards off (the user's, 2026-10-12): new rulesets, rooms' P+ default and
            // Unranked, Ranked and Direct.
            hazards: false,
            hazard_stages: Vec::new(),
            auto_l_cancel: false,
            input_assist: false,
            score_display: false,
            damage_gauge: true,
            mk_stage_clause: false,
            ics_fd_clause: false,
            ledge_grab_limit: 0,
            stock_control: false,
            special: SpecialRules::default(),
            stamina_type: 1,
        }
    }
}

/// The most stocks a player's pick on their panel's STOCKS box can say (stock control). P+'s
/// picker is Brawl's handicap list (0%, 10%, 20%, ...), which P+ reads in tenths (10% = 1 stock);
/// 0 is "none picked" (the rules' stock count). Online the pick travels as a byte, refused above
/// this.
pub const MAX_PICKED_STOCKS: u8 = 99;

/// The most HP a pick on a panel's STAMINA box can say (a stamina match). P+'s box goes in steps
/// of 10 from its default 150; online the pick travels as a u16, refused above this.
pub const MAX_PICKED_HP: u16 = 999;

/// The most stages whose hazards can differ from the rules' `hazards`: the game's SESSION rules
/// keep them as 8 stage ids (`ppom.h` `Rules::hazardStages`).
pub const MAX_HAZARD_STAGES: usize = 8;

/// The first Brawl Online release whose games know `icsFdClause` and `ledgeGrabLimit`.
pub const VBRAWL_CLAUSES_RELEASE: (u64, u64, u64) = (0, 2, 65);
/// The first release whose games know `GetTicketResp::mk_ics_strikes`.
pub const MK_ICS_STRIKES_RELEASE: (u64, u64, u64) = (0, 2, 75);
/// The first release whose game code keeps Pokémon Stadium 2 from transforming where the build has no hazard
/// switch ([`MatchRules::frozen_stages`]).
pub const FROZEN_STAGES_RELEASE: (u64, u64, u64) = (0, 2, 75);
/// The first release whose games know `GetTicketResp::bans` (a Ranked set's bans when they are not two).
pub const RANKED_BANS_RELEASE: (u64, u64, u64) = (0, 2, 76);
/// The first release whose game code can keep Lucario's 999% taunt off (`GetTicketResp::no_max_aura`).
pub const NO_MAX_AURA_RELEASE: (u64, u64, u64) = (0, 2, 76);
/// The stages it can do that to: Pokémon Stadium 2 (the disc's `st_stadium.rel`, which Brawl Minus plays).
pub const FREEZABLE_STAGES: [u16; 1] = [0x14];
/// The `appVersion` of a build CI did not stamp (staging, the harness): today's code.
const DEVELOPMENT_RELEASE: (u64, u64, u64) = (0, 1, 0);

/// Whether every one of `releases` (each player's `appVersion`, parsed) is `first` or later, or a development build.
/// For what every game of a match works out itself: one that does not know it would play another match.
pub fn all_know(first: (u64, u64, u64), releases: impl IntoIterator<Item = (u64, u64, u64)>) -> bool {
    releases.into_iter().all(|r| r >= first || r == DEVELOPMENT_RELEASE)
}

impl MatchRules {
    /// These rules as games of `releases` (each player's `appVersion`, parsed) can all play them:
    /// without the rules the oldest does not know. A game refuses rules with a key it does not
    /// know ("Update to play with these rules."), and a server deploy is live before the launchers
    /// of the same push, and hours or days before the recomp and the phone apps (2026-12-23: every
    /// vBrawl game was refused). Every player of a game must get the same rules, so pass them all.
    pub fn for_releases(&self, releases: impl IntoIterator<Item = (u64, u64, u64)>) -> MatchRules {
        let mut rules = self.clone();
        if releases.into_iter().any(|r| r < VBRAWL_CLAUSES_RELEASE && r != DEVELOPMENT_RELEASE) {
            rules.ics_fd_clause = false;
            rules.ledge_grab_limit = 0;
        }
        rules
    }

    /// Whether these rules (as [`MatchRules::for_releases`] gives them) play Meta Knight against Ice
    /// Climbers with the usual strikes, Final Destination among them (`GetTicketResp::mk_ics_strikes`;
    /// Sarah's, 2026-12-25). Each game works out the stage steps itself, so all must know it: with an
    /// older build in the game, everyone plays the clause's older rule (Final Destination out).
    pub fn mk_ics_strikes(&self, releases: impl IntoIterator<Item = (u64, u64, u64)>) -> bool {
        self.ics_fd_clause && releases.into_iter().all(|r| r >= MK_ICS_STRIKES_RELEASE || r == DEVELOPMENT_RELEASE)
    }

    /// For a build with no hazard switch ([`crate::rooms::HAZARDS_NONE`]): the `hazard_stages` whose hazards the game
    /// code turns off itself (Brawl Minus's Ranked and 2v2: Pokémon Stadium 2, bug report #1049). Only when every
    /// player's build does: the stage would change on one machine and not on the other.
    pub fn frozen_stages(&self, releases: impl IntoIterator<Item = (u64, u64, u64)>) -> Vec<u16> {
        if !self.hazards || !releases.into_iter().all(|r| r >= FROZEN_STAGES_RELEASE || r == DEVELOPMENT_RELEASE) {
            return Vec::new();
        }
        self.hazard_stages.iter().copied().filter(|s| FREEZABLE_STAGES.contains(s)).collect()
    }

    /// The damage ratio as Brawl keeps it (times 10, 5-20).
    pub fn damage_ratio_tenths(&self) -> u8 {
        (self.damage_ratio * 10.0).round().clamp(0.0, 255.0) as u8
    }

    /// Checks every value against what the rules menu allows.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=99).contains(&self.stocks) {
            return Err(format!("stocks {} is not 1-99", self.stocks));
        }
        let min_time = if self.style == Style::Stock { 0 } else { 1 };
        if !(min_time..=99).contains(&self.time_minutes) {
            return Err(format!("timeMinutes {} is not {min_time}-99", self.time_minutes));
        }
        let tenths = self.damage_ratio * 10.0;
        if !self.damage_ratio.is_finite()
            || !(5..=20).contains(&self.damage_ratio_tenths())
            || (tenths - tenths.round()).abs() > 1e-6
        {
            return Err(format!("damageRatio {} is not 0.5-2.0 in steps of 0.1", self.damage_ratio));
        }
        if self.item_frequency > MAX_ITEM_FREQUENCY {
            return Err(format!("itemFrequency {} is not 0-{MAX_ITEM_FREQUENCY}", self.item_frequency));
        }
        if !(1..=STAMINA_TYPES).contains(&self.stamina_type) {
            return Err(format!("staminaType {} is not 1-{STAMINA_TYPES}", self.stamina_type));
        }
        if self.stamina_type != 1 && self.special.stamina != Stamina::Stamina {
            return Err("The stamina type is for stamina matches".into());
        }
        if self.hazard_stages.len() > MAX_HAZARD_STAGES {
            return Err(format!("At most {MAX_HAZARD_STAGES} stages can have their own hazards"));
        }
        for (i, &s) in self.hazard_stages.iter().enumerate() {
            if s == 0 || s > MAX_STAGE_ID {
                return Err(format!("Stage id {s} is out of range"));
            }
            if self.hazard_stages[..i].contains(&s) {
                return Err(format!("Stage id {s} is listed twice"));
            }
        }
        Ok(())
    }

    /// Clears what the rules leave unused (the stamina type outside stamina matches), so rules
    /// that play the same have the same JSON. The server normalizes the host's room rules and
    /// every ruleset before it validates them.
    pub fn normalize(&mut self) {
        if self.special.stamina != Stamina::Stamina {
            self.stamina_type = 1;
        }
        self.hazard_stages.sort_unstable();
        self.hazard_stages.dedup();
    }

    /// Whether stage `stage` (`srStageKind`) plays with its hazards.
    pub fn hazards_on(&self, stage: u16) -> bool {
        self.hazards != self.hazard_stages.contains(&stage)
    }
}

// ---------------------------------------------------------------- rulesets

/// The ruleset format this build writes and reads (`Ruleset::format`). A ruleset of a newer
/// format is refused ("made by a newer version"), so a field added later is never dropped.
pub const RULESET_FORMAT: u32 = 1;
/// Letters in a ruleset code: 6 from the room codes' 20 (64 M codes), never confused with a
/// 4-letter room code (`docs/design/room-rules.md` §2).
pub const RULESET_CODE_LEN: usize = 6;
/// A ruleset's name: 1-32 characters of what a display name may hold
/// ([`crate::codes::is_name_char`]: the game's font draws it on the RULES screen).
pub const MAX_RULESET_NAME_LEN: usize = 32;
/// `srStageKind` values fit in a byte (as `mm::ruleset::MAX_STAGE_ID`).
pub const MAX_STAGE_ID: u16 = 0xFF;
/// Winner bans a ruleset can ask for (games 2+ of a set).
pub const MAX_BANS: u8 = 3;
/// Turns in a strike pattern at most: one stage struck a turn over [`MAX_STAGE_ID`] starters is
/// already more than any stage select holds.
pub const MAX_STRIKE_TURNS: usize = 64;

/// P+ v3.2's legal stages (`srStageKind`; `mm::ruleset`'s table and `config/rulesets.json`):
/// what the launcher's ruleset editor offers.
pub const PPLUS_LEGAL_STAGES: [u16; 15] =
    [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x09, 0x0C, 0x0D, 0x1C, 0x1F, 0x21, 0x23, 0x2D, 0x2E];
/// Ranked's starters (`config/rulesets.json`; the user's list, 2026-10-12): Battlefield, Luigi's
/// Mansion, Temple of Time, Smashville, Pokémon Stadium 2. The default ruleset's starters.
pub const PPLUS_STARTERS: [u16; 5] = [0x01, 0x04, 0x09, 0x21, 0x2E];
/// Ranked's counterpicks, the stages games 2+ add to the starters: Frigate Husk, Fountain of
/// Dreams, Green Hill Zone, Dream Land. The default ruleset's counterpicks. Unranked
/// draws its random stages from all nine and five more (`mm::ruleset::UNRANKED_EXTRA_STAGES`);
/// Direct picks any stage.
pub const PPLUS_COUNTERPICKS: [u16; 4] = [0x0C, 0x1F, 0x23, 0x2D];

/// A key the format had until 2026-10-11 and no longer has: `players` (1v1 / 2v2 / ffa), when a
/// ruleset was for one player count. Every ruleset works in any room now (room-rules.md decision
/// G); the key of an older draft, file or published ruleset is read and dropped, never written,
/// and is not part of the hash.
#[derive(Debug, Clone, Copy, Default)]
pub struct Dropped;

impl PartialEq for Dropped {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<'de> Deserialize<'de> for Dropped {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        serde::de::IgnoredAny::deserialize(d).map(|_| Dropped)
    }
}

/// How the stage is chosen without a set (`bestOf` 0), every game (decision 17).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StageChoice {
    /// Game 1 random, then the loser picks any stage of P+'s stage select; the stage list only
    /// feeds the random stages.
    #[default]
    LoserPicks,
    /// Game 1 random, then the loser picks from the stage list: the stage select greys the other
    /// stages (the user's, 2026-10-12, `room-rules.md` §2).
    LoserPicksList,
    /// Strike from the starters with the ruleset's pattern, the first striker random each game
    /// (a tournament's Bo1). Not for FFA.
    Strike,
    /// A random stage every game.
    Random,
    /// Every player of the game picks on the stage select at once, game 1 too, each seeing the
    /// others' cursors; the first pick the game's host sees is played (2026-10-29). Any stage; P+'s random (START) draws from the
    /// stage list. Players who sit out do not pick.
    AnyonePicks,
}

/// The stage lists. Two separate lists, as tournament rulesets write them: game 1 of a set (and
/// every game with [`StageChoice::Strike`]) strikes from `starters`; games 2+ pick from both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct StageLists {
    pub starters: Vec<u16>,
    /// The extra stages of games 2+ (none of the starters).
    pub counterpicks: Vec<u16>,
}

impl Default for StageLists {
    fn default() -> Self {
        StageLists {
            starters: PPLUS_STARTERS.to_vec(),
            counterpicks: PPLUS_COUNTERPICKS.to_vec(),
        }
    }
}

impl StageLists {
    /// Every stage, starters first.
    pub fn all(&self) -> impl Iterator<Item = u16> + '_ {
        self.starters.iter().chain(&self.counterpicks).copied()
    }
}

/// A published ruleset (`docs/design/room-rules.md` §4): a name, the match rules, the stages and
/// the set. Published snapshots are immutable and named by a code; the full SHA-256 of the
/// canonical JSON ([`Ruleset::hash`]) names it for machines. JSON as the accounts API
/// (`docs/rulesets-protocol.md`), the launcher's import/export files and `get-ticket-resp` carry it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Ruleset {
    /// [`RULESET_FORMAT`] when written.
    pub format: u32,
    pub name: String,
    /// 1, 2, ... within one ruleset's versions; assigned by the server when published (0 in a
    /// draft or a file).
    pub version: u32,
    /// The publisher's display name, filled by the server. Not part of the hash (it follows
    /// renames).
    pub by: String,
    pub rules: MatchRules,
    pub stages: StageLists,
    /// The old `players` key ([`Dropped`]).
    #[serde(rename = "players", skip_serializing)]
    pub legacy_players: Dropped,
    /// 0 (no set: one game at a time), 3, 5 or 7. A set (and striking) is played when the room
    /// makes two sides (two players, or two teams of two); otherwise its games are single games.
    pub best_of: u8,
    /// No set only (with a set it is [`StageChoice::LoserPicks`] and unused).
    pub stage_choice: StageChoice,
    /// P+'s alternate stages: every stage pick (a loser's, a set's counterpick) plays the layout
    /// the picker's held L, R or Z selects. Off (the default, the user's, 2026-10-19): every pick
    /// plays the stage's normal layout. A room without a ruleset has them on (mm's P+ default,
    /// 2026-10-27); this default stays off, as it fills the key in rulesets written without it. Only with a pick (a set, or a loser who picks). Not written
    /// when off, so the hash of every ruleset from before it stays the same.
    #[serde(skip_serializing_if = "is_false")]
    pub alternate_stages: bool,
    /// The strike pattern over the starters, players taking turns (`[1, 2, 1]`: the first striker
    /// strikes one, the other two, the first one): it leaves exactly one stage. Used by game 1 of
    /// a set and by [`StageChoice::Strike`]; empty otherwise.
    pub strikes: Vec<u8>,
    /// Games 2+ of a set: the winner bans 0-3 stages.
    pub bans: u8,
    /// Games 2+ of a set: the loser can't pick a stage they won on (Slippi's and Ranked's rule).
    pub dsr: bool,
    /// The build of the game its stage ids are of: mm's id of a mod of P+ (`cobalt-1.34`,
    /// `docs/design/pplus-mods.md` section 3), empty for Project+. A stage id names another stage
    /// on another build, so a room plays only rulesets of its own. Not written when empty, so the
    /// hash of every P+ ruleset stays the same.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub game: String,
}

impl Default for Ruleset {
    /// P+'s defaults as rooms play them today: P+'s competitive rules, Ranked's starters and
    /// counterpicks, no set, loser picks.
    fn default() -> Self {
        Ruleset {
            format: RULESET_FORMAT,
            name: "P+ default".into(),
            version: 0,
            by: String::new(),
            rules: MatchRules::default(),
            stages: StageLists::default(),
            legacy_players: Dropped,
            best_of: 0,
            stage_choice: StageChoice::LoserPicks,
            alternate_stages: false,
            strikes: Vec::new(),
            bans: 0,
            dsr: false,
            game: String::new(),
        }
    }
}

impl Ruleset {
    /// Whether this ruleset strikes (game 1 of a set, or every game with [`StageChoice::Strike`]).
    pub fn strikes_used(&self) -> bool {
        self.best_of > 0 || self.stage_choice == StageChoice::Strike
    }

    /// Whether a player picks a stage in some game: a set's games 2+, a loser without a set, or
    /// anyone ([`StageChoice::AnyonePicks`]).
    pub fn picks_used(&self) -> bool {
        self.best_of > 0
            || matches!(
                self.stage_choice,
                StageChoice::LoserPicks | StageChoice::LoserPicksList | StageChoice::AnyonePicks
            )
    }

    /// Whether every player picks the stage, first pick played ([`StageChoice::AnyonePicks`]; not
    /// with a set).
    pub fn anyone_picks(&self) -> bool {
        self.best_of == 0 && self.stage_choice == StageChoice::AnyonePicks
    }

    /// Whether a loser's stage pick is held to the stage list ([`StageChoice::LoserPicksList`]; a
    /// set picks from its list in its own steps).
    pub fn pick_from_stages(&self) -> bool {
        self.best_of == 0 && self.stage_choice == StageChoice::LoserPicksList
    }

    /// Clears what the set format leaves unused, so two rulesets that play the same have the same
    /// JSON (and hash): trims the name; with a set the stage choice is `loser-picks`; without one
    /// no bans and no DSR; no strike pattern unless one is used; no alternate stages without a
    /// pick. The server normalizes before it validates and publishes.
    pub fn normalize(&mut self) {
        self.name = self.name.trim().to_string();
        if self.best_of > 0 {
            self.stage_choice = StageChoice::LoserPicks;
        } else {
            self.bans = 0;
            self.dsr = false;
        }
        if !self.strikes_used() {
            self.strikes.clear();
        }
        if !self.picks_used() {
            self.alternate_stages = false;
        }
        self.rules.normalize();
    }

    /// Checks everything a published ruleset must satisfy. Expects [`Ruleset::normalize`]d input:
    /// an unused field with a value is refused rather than silently kept.
    pub fn validate(&self) -> Result<(), String> {
        if self.format == 0 || self.format > RULESET_FORMAT {
            return Err(if self.format > RULESET_FORMAT {
                "This ruleset was made by a newer version. Update to use it.".into()
            } else {
                format!("format {} is not a ruleset format", self.format)
            });
        }
        let len = self.name.chars().count();
        if len == 0 || self.name.trim() != self.name {
            return Err("The name can't be empty or start or end with a space".into());
        }
        if len > MAX_RULESET_NAME_LEN {
            return Err(format!("The name is longer than {MAX_RULESET_NAME_LEN} characters"));
        }
        if !self.name.chars().all(crate::codes::is_name_char) {
            return Err("The name can only have letters, numbers, Hiragana, Katakana and punctuation".into());
        }
        if self.game.len() > 32
            || !self.game.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-._".contains(&b))
        {
            return Err("game is not a game's id".into());
        }
        self.rules.validate()?;

        if self.stages.starters.is_empty() {
            return Err("There are no starter stages".into());
        }
        let mut seen = std::collections::HashSet::new();
        for s in self.stages.all() {
            if s == 0 || s > MAX_STAGE_ID {
                return Err(format!("Stage id {s} is out of range"));
            }
            if !seen.insert(s) {
                return Err(format!("Stage id {s} is listed twice"));
            }
        }

        if ![0, 3, 5, 7].contains(&self.best_of) {
            return Err(format!("bestOf {} is not 0 (no set), 3, 5 or 7", self.best_of));
        }
        if self.best_of > 0 && self.stage_choice != StageChoice::LoserPicks {
            return Err("The stage choice is for rulesets without a set".into());
        }
        if self.alternate_stages && !self.picks_used() {
            return Err("Alternate stages need a stage pick: a set, the loser or anyone picks".into());
        }

        if self.strikes_used() {
            let left = self.stages.starters.len() - 1;
            if self.strikes.contains(&0) {
                return Err("A strike turn strikes at least one stage".into());
            }
            let total: usize = self.strikes.iter().map(|&n| n as usize).sum();
            if total != left {
                return Err(format!(
                    "The strike pattern strikes {total} of {} starters; it has to leave exactly one ({left} strikes)",
                    self.stages.starters.len()
                ));
            }
        } else if !self.strikes.is_empty() {
            return Err("This ruleset doesn't strike, so it has no strike pattern".into());
        }

        if self.bans > MAX_BANS {
            return Err(format!("bans {} is not 0-{MAX_BANS}", self.bans));
        }
        if self.best_of == 0 && (self.bans > 0 || self.dsr) {
            return Err("Bans and DSR are for sets".into());
        }
        if self.bans as usize >= self.stages.all().count() {
            return Err("The winner's bans would leave no stage to pick".into());
        }
        Ok(())
    }

    /// The canonical JSON the hash is taken of: every field but `by`, keys sorted, no spaces,
    /// numbers and strings as serde_json writes them.
    pub fn canonical_json(&self) -> String {
        let mut v = serde_json::to_value(self).expect("a ruleset serializes");
        if let serde_json::Value::Object(m) = &mut v {
            m.remove("by");
        }
        let mut out = String::new();
        write_canonical(&v, &mut out);
        out
    }

    /// SHA-256 of [`Ruleset::canonical_json`], lowercase hex: what a match, result and replay
    /// record of the ruleset.
    pub fn hash(&self) -> String {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(self.canonical_json().as_bytes()))
    }

    /// Whether two rulesets play the same (everything but `version` and `by`): publishing an
    /// unchanged copy of the latest version is refused.
    pub fn same_content(&self, other: &Ruleset) -> bool {
        Ruleset { version: 0, by: String::new(), ..self.clone() }
            == Ruleset { version: 0, by: String::new(), ..other.clone() }
    }
}

fn write_canonical(v: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k).expect("a string serializes"));
                out.push(':');
                write_canonical(&m[k], out);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(x, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// Normalizes a ruleset code typed anywhere (any case, full width, spaces around it): `None`
/// unless it is 6 letters of [`crate::rooms::ROOM_CODE_ALPHABET`].
pub fn parse_ruleset_code(input: &str) -> Option<String> {
    use unicode_normalization::UnicodeNormalization;
    let normalized: String = input.nfkc().collect::<String>().trim().to_ascii_uppercase();
    (normalized.len() == RULESET_CODE_LEN && normalized.bytes().all(|b| crate::rooms::ROOM_CODE_ALPHABET.contains(&b)))
        .then_some(normalized)
}

/// A random ruleset code (the server retries while it is taken).
pub fn random_ruleset_code(rng: &mut impl rand::Rng) -> String {
    let alphabet = crate::rooms::ROOM_CODE_ALPHABET;
    (0..RULESET_CODE_LEN).map(|_| alphabet[rng.gen_range(0..alphabet.len())] as char).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_pplus_competitive_and_valid() {
        let r = MatchRules::default();
        assert_eq!((r.style, r.stocks, r.time_minutes, r.damage_ratio_tenths()), (Style::Stock, 4, 8, 10));
        assert!(r.team_attack && !r.hazards && !r.auto_l_cancel && !r.input_assist);
        assert_eq!(r.pause, Pause::Normal);
        assert_eq!((r.item_frequency, r.item_switch), (0, DEFAULT_ITEM_SWITCH));
        assert_eq!(DEFAULT_ITEM_SWITCH, [PPLUS_ITEM_SWITCH[0], PPLUS_ITEM_SWITCH[1] & !0x02, 0, 0, 0, 0, 0, 0]);
        r.validate().unwrap();
    }

    #[test]
    fn wire_shape() {
        let r = MatchRules { auto_l_cancel: true, pause: Pause::Hold, ..Default::default() };
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            serde_json::json!({
                "style": "stock", "stocks": 4, "timeMinutes": 8, "damageRatio": 1.0,
                "teamAttack": true, "pause": "hold", "itemFrequency": 0,
                "itemSwitch": [0, 4, 0, 0, 0, 0, 0, 0], "hazards": false, "autoLCancel": true,
                "inputAssist": false
            })
        );
        // Stock control is written only when on (the hash of older rulesets stays the same).
        let sc = MatchRules { stock_control: true, ..Default::default() };
        assert_eq!(serde_json::to_value(&sc).unwrap()["stockControl"], serde_json::json!(true));
        let back: MatchRules = serde_json::from_value(serde_json::to_value(&sc).unwrap()).unwrap();
        assert_eq!(back, sc);
        // Per-stage hazards, the same: written only when a stage has its own.
        let hz = MatchRules { hazard_stages: vec![0x1F], ..Default::default() };
        assert_eq!(serde_json::to_value(&hz).unwrap()["hazardStages"], serde_json::json!([31]));
        let back: MatchRules = serde_json::from_value(serde_json::to_value(&hz).unwrap()).unwrap();
        assert_eq!(back, hz);
        // Brawl's score display and damage gauge, the same: written only when not Brawl's default.
        let mk = serde_json::to_value(MatchRules { mk_stage_clause: true, ..Default::default() }).unwrap();
        assert_eq!(mk["mkStageClause"], serde_json::json!(true));
        assert!(serde_json::to_value(MatchRules::default()).unwrap().get("mkStageClause").is_none());
        // The Ice Climbers clause and the ledge grab limit, the same: written only when on.
        let lgl = MatchRules { ics_fd_clause: true, ledge_grab_limit: 30, ..Default::default() };
        let v = serde_json::to_value(&lgl).unwrap();
        assert_eq!((&v["icsFdClause"], &v["ledgeGrabLimit"]), (&serde_json::json!(true), &serde_json::json!(30)));
        assert_eq!(serde_json::from_value::<MatchRules>(v).unwrap(), lgl);
        let off = serde_json::to_value(MatchRules::default()).unwrap();
        assert!(off.get("icsFdClause").is_none() && off.get("ledgeGrabLimit").is_none());
        let brawl = MatchRules { score_display: true, damage_gauge: false, ..Default::default() };
        let v = serde_json::to_value(&brawl).unwrap();
        assert_eq!((&v["scoreDisplay"], &v["damageGauge"]), (&serde_json::json!(true), &serde_json::json!(false)));
        let back: MatchRules = serde_json::from_value(v).unwrap();
        assert_eq!(back, brawl);
        // Missing fields take the defaults; unknown ones are refused.
        let partial: MatchRules = serde_json::from_str(r#"{"stocks": 3, "style": "time"}"#).unwrap();
        assert_eq!((partial.stocks, partial.style, partial.time_minutes), (3, Style::Time, 8));
        assert!(serde_json::from_str::<MatchRules>(r#"{"stock": 3}"#).is_err());
    }

    #[test]
    fn bad_values_are_refused() {
        let bad = [
            MatchRules { stocks: 0, ..Default::default() },
            MatchRules { stocks: 100, ..Default::default() },
            MatchRules { style: Style::Time, time_minutes: 0, ..Default::default() },
            MatchRules { time_minutes: 100, ..Default::default() },
            MatchRules { damage_ratio: 0.4, ..Default::default() },
            MatchRules { damage_ratio: 2.1, ..Default::default() },
            MatchRules { damage_ratio: 1.05, ..Default::default() },
            MatchRules { damage_ratio: f64::NAN, ..Default::default() },
            MatchRules { item_frequency: 7, ..Default::default() },
            MatchRules { stamina_type: 0, ..Default::default() },
            MatchRules { stamina_type: 2, ..Default::default() },
            MatchRules {
                stamina_type: 6,
                special: SpecialRules { stamina: Stamina::Stamina, ..Default::default() },
                ..Default::default()
            },
            MatchRules { hazard_stages: vec![0], ..Default::default() },
            MatchRules { hazard_stages: vec![256], ..Default::default() },
            MatchRules { hazard_stages: vec![31, 31], ..Default::default() },
            MatchRules { hazard_stages: (1..=9).collect(), ..Default::default() },
        ];
        for r in bad {
            assert!(r.validate().is_err(), "{r:?}");
        }
        MatchRules { time_minutes: 0, ..Default::default() }.validate().unwrap();
        MatchRules { damage_ratio: 0.5, ..Default::default() }.validate().unwrap();
        MatchRules { damage_ratio: 2.0, style: Style::Coin, time_minutes: 2, ..Default::default() }.validate().unwrap();
        MatchRules { hazard_stages: (1..=8).collect(), ..Default::default() }.validate().unwrap();
        MatchRules { item_frequency: 6, ..Default::default() }.validate().unwrap();
        MatchRules {
            stamina_type: 5,
            special: SpecialRules { stamina: Stamina::Stamina, ..Default::default() },
            ..Default::default()
        }
        .validate()
        .unwrap();
    }

    #[test]
    fn special_rules_wire_shape() {
        // Off: not written at all (every ruleset from before it keeps its JSON and hash).
        let off = serde_json::to_value(MatchRules::default()).unwrap();
        assert!(off.get("special").is_none() && off.get("staminaType").is_none(), "{off}");
        // On: only the rows that are on, by name.
        let r = MatchRules {
            special: SpecialRules {
                stamina: Stamina::Stamina,
                status: Status::Turbo,
                other: Other::AllStar,
                ..Default::default()
            },
            stamina_type: 3,
            ..Default::default()
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["special"], serde_json::json!({"stamina": "stamina", "status": "turbo", "other": "all-star"}));
        assert_eq!(v["staminaType"], 3);
        assert_eq!(serde_json::from_value::<MatchRules>(v).unwrap(), r);
        assert_eq!(r.special.bytes(), [2, 0, 0, 0, 1, 0, 0, 2]);
        assert_eq!(SpecialRules::from_bytes(r.special.bytes()), Some(r.special));
        assert_eq!(SpecialRules::from_bytes([0, 0, 3, 0, 0, 0, 0, 0]), None);
        // Every value of every row, both ways; "off" is read too.
        let all: SpecialRules = serde_json::from_str(
            r#"{"stamina": "300", "size": "mega", "attack": "element", "body": "metal", "status": "bunny",
                "gravity": "heavy", "speed": "wild", "other": "meter"}"#,
        )
        .unwrap();
        assert_eq!(all.bytes(), [1, 1, 1, 1, 2, 2, 1, 1]);
        let two: SpecialRules = serde_json::from_str(
            r#"{"stamina": "stamina", "size": "mini", "attack": "regen", "body": "clear", "status": "turbo",
                "gravity": "light", "speed": "fast", "other": "all-star"}"#,
        )
        .unwrap();
        assert_eq!(two.bytes(), [2, 2, 2, 2, 1, 1, 2, 2]);
        assert!(serde_json::from_str::<SpecialRules>(r#"{"size": "off"}"#).unwrap().is_off());
        assert!(serde_json::from_str::<SpecialRules>(r#"{"size": "huge"}"#).is_err());
        assert!(serde_json::from_str::<SpecialRules>(r#"{"hat": "bunny"}"#).is_err());
        // The stamina type outside stamina matches is normalized away.
        let mut n = MatchRules { stamina_type: 4, ..Default::default() };
        n.normalize();
        assert_eq!(n.stamina_type, 1);
        // A ruleset with any of it hashes differently from one without.
        let plain = Ruleset { name: "x".into(), ..Default::default() };
        let turbo = Ruleset { rules: MatchRules { special: SpecialRules { status: Status::Turbo, ..Default::default() }, ..Default::default() }, ..plain.clone() };
        assert_ne!(plain.hash(), turbo.hash());
        let bombs = Ruleset { rules: MatchRules { item_frequency: 6, ..Default::default() }, ..plain.clone() };
        assert_ne!(plain.hash(), bombs.hash());
    }

    #[test]
    fn hazard_stages_flip_the_default() {
        let fod = MatchRules { hazard_stages: vec![0x1F], ..Default::default() };
        assert!(fod.hazards_on(0x1F) && !fod.hazards_on(0x01));
        let on = MatchRules { hazards: true, ..fod };
        assert!(!on.hazards_on(0x1F) && on.hazards_on(0x01));
        // A ruleset keeps them sorted, so the same stages hash the same.
        let mut r = Ruleset { name: "x".into(), ..Default::default() };
        r.rules.hazard_stages = vec![0x1F, 0x01, 0x1F];
        r.normalize();
        assert_eq!(r.rules.hazard_stages, [0x01, 0x1F]);
    }

    /// A Bo3 like a tournament's: 5 starters struck 1-2-1, 2 bans, DSR.
    fn weekly() -> Ruleset {
        Ruleset {
            name: "NorCal Weekly".into(),
            stages: StageLists {
                starters: vec![0x01, 0x02, 0x21, 0x2D, 0x2E],
                counterpicks: vec![0x03, 0x04, 0x05, 0x06, 0x09, 0x0C, 0x0D, 0x1C, 0x1F, 0x23],
            },
            best_of: 3,
            strikes: vec![1, 2, 1],
            bans: 2,
            dsr: true,
            ..Default::default()
        }
    }

    #[test]
    fn default_ruleset_is_pplus_rooms_and_valid() {
        let r = Ruleset::default();
        r.validate().unwrap();
        assert_eq!(r.rules, MatchRules::default());
        assert_eq!((r.best_of, r.stage_choice), (0, StageChoice::LoserPicks));
        assert_eq!(r.stages.starters, PPLUS_STARTERS);
        assert_eq!(r.stages.counterpicks, PPLUS_COUNTERPICKS);
        // Every one of them is a legal stage (the editor's first tiles).
        assert!(r.stages.all().all(|s| PPLUS_LEGAL_STAGES.contains(&s)));
        assert_eq!(serde_json::to_value(&r.stages).unwrap()["starters"], serde_json::json!([1, 4, 9, 33, 46]));
        assert_eq!(serde_json::to_value(&r.stages).unwrap()["counterpicks"], serde_json::json!([12, 31, 35, 45]));
        weekly().validate().unwrap();
    }

    #[test]
    fn ruleset_wire_shape() {
        let v = serde_json::to_value(weekly()).unwrap();
        for key in
            ["format", "name", "version", "by", "rules", "stages", "bestOf", "stageChoice", "strikes", "bans", "dsr"]
        {
            assert!(v.get(key).is_some(), "{key} in {v}");
        }
        assert!(v.get("players").is_none(), "{v}");
        assert_eq!(v["stageChoice"], "loser-picks");
        assert_eq!(v["stages"]["starters"], serde_json::json!([1, 2, 33, 45, 46]));
        let back: Ruleset = serde_json::from_value(v).unwrap();
        assert_eq!(back, weekly());
        // Missing fields are the defaults; unknown ones are refused (in the rules too).
        let r: Ruleset = serde_json::from_str(r#"{"name": "x", "stageChoice": "random"}"#).unwrap();
        assert_eq!((r.stage_choice, r.format, r.best_of), (StageChoice::Random, 1, 0));
        r.validate().unwrap();
        // Loser picks from the list: held to the stages without a set; a set normalizes it away.
        let mut r: Ruleset = serde_json::from_str(r#"{"name": "x", "stageChoice": "loser-picks-list"}"#).unwrap();
        assert_eq!((r.stage_choice, r.pick_from_stages()), (StageChoice::LoserPicksList, true));
        r.validate().unwrap();
        assert!(!Ruleset::default().pick_from_stages());
        r.best_of = 3;
        r.strikes = vec![1, 2, 1];
        r.normalize();
        assert_eq!((r.stage_choice, r.pick_from_stages()), (StageChoice::LoserPicks, false));
        // Alternate stages: off by default and not written then (earlier hashes stay); on with a
        // pick; normalized away where nobody picks (strike, random without a set).
        assert!(!Ruleset::default().alternate_stages);
        assert!(serde_json::to_value(Ruleset::default()).unwrap().get("alternateStages").is_none());
        let mut a: Ruleset = serde_json::from_str(r#"{"name": "x", "alternateStages": true}"#).unwrap();
        a.normalize();
        a.validate().unwrap();
        assert_eq!(serde_json::to_value(&a).unwrap()["alternateStages"], true);
        assert_ne!(a.hash(), Ruleset { name: "x".into(), ..Default::default() }.hash());
        a.stage_choice = StageChoice::LoserPicksList;
        a.validate().unwrap();
        a.best_of = 3;
        a.strikes = vec![1, 2, 1];
        a.normalize();
        assert!(a.alternate_stages);
        a.validate().unwrap();
        // Anyone picks: a pick too (alternate stages kept); a set normalizes it to the loser's.
        let mut c: Ruleset =
            serde_json::from_str(r#"{"name": "x", "stageChoice": "anyone-picks", "alternateStages": true}"#).unwrap();
        c.normalize();
        c.validate().unwrap();
        assert!(c.anyone_picks() && c.alternate_stages && !c.pick_from_stages());
        assert_eq!(serde_json::to_value(&c).unwrap()["stageChoice"], "anyone-picks");
        c.best_of = 3;
        c.strikes = vec![1, 2, 1];
        c.normalize();
        assert_eq!((c.stage_choice, c.anyone_picks()), (StageChoice::LoserPicks, false));
        for choice in [StageChoice::Strike, StageChoice::Random] {
            let mut b = Ruleset { name: "x".into(), stage_choice: choice, alternate_stages: true, ..Default::default() };
            if choice == StageChoice::Strike {
                b.strikes = vec![1, 2, 1];
            }
            assert!(b.validate().unwrap_err().contains("Alternate stages"));
            b.normalize();
            assert!(!b.alternate_stages);
            b.validate().unwrap();
        }
        // The old `players` key (any value) is read and dropped: older drafts, files and published
        // rulesets still load, and play the same as without it.
        for old in [r#""1v1""#, r#""ffa""#, r#""3v3""#, "7"] {
            let text = format!(r#"{{"name": "x", "players": {old}, "bestOf": 3, "strikes": [1, 2, 1]}}"#);
            let o: Ruleset = serde_json::from_str(&text).unwrap();
            assert_eq!(o, Ruleset { name: "x".into(), best_of: 3, strikes: vec![1, 2, 1], ..Default::default() });
            assert!(!serde_json::to_string(&o).unwrap().contains("players"));
        }
        assert!(serde_json::from_str::<Ruleset>(r#"{"bestof": 3}"#).is_err());
        assert!(serde_json::from_str::<Ruleset>(r#"{"rules": {"stonks": 3}}"#).is_err());
        assert!(serde_json::from_str::<Ruleset>(r#"{"stages": {"starters": [1], "extra": []}}"#).is_err());
        assert!(serde_json::from_str::<Ruleset>(r#"{"stageChoice": "rps"}"#).is_err());
    }

    #[test]
    fn hash_is_of_the_canonical_json() {
        let r = weekly();
        let c = r.canonical_json();
        assert!(!c.contains("\"by\""), "{c}");
        assert_eq!(
            c,
            r#"{"bans":2,"bestOf":3,"dsr":true,"format":1,"name":"NorCal Weekly","rules":{"autoLCancel":false,"damageRatio":1.0,"hazards":false,"inputAssist":false,"itemFrequency":0,"itemSwitch":[0,4,0,0,0,0,0,0],"pause":"normal","stocks":4,"style":"stock","teamAttack":true,"timeMinutes":8},"stageChoice":"loser-picks","stages":{"counterpicks":[3,4,5,6,9,12,13,28,31,35],"starters":[1,2,33,45,46]},"strikes":[1,2,1],"version":0}"#
        );
        // Pinned, so a change to the canonical form shows up here (the hash is in matches,
        // results and replays).
        assert_eq!(r.hash(), "1e778cce399b34eb7efaa0b9b5773d2246998660e3b1af6f8c8f76085d1bdf23");
        // `by` is left out; every other field counts, even stage order.
        assert_eq!(Ruleset { by: "sarah".into(), ..r.clone() }.hash(), r.hash());
        assert_ne!(Ruleset { version: 2, ..r.clone() }.hash(), r.hash());
        assert_ne!(Ruleset { name: "NorCal Weekly ".into(), ..r.clone() }.hash(), r.hash());
        let mut swapped = r.clone();
        swapped.stages.starters.swap(0, 1);
        assert_ne!(swapped.hash(), r.hash());
        let mut alc = r.clone();
        alc.rules.auto_l_cancel = true;
        assert_ne!(alc.hash(), r.hash());
        // A JSON round trip (any key order, an old `players` key) gives the same hash.
        let text = r#"{"version":0,"strikes":[1,2,1],"stages":{"starters":[1,2,33,45,46],"counterpicks":[3,4,5,6,9,12,13,28,31,35]},"stageChoice":"loser-picks","rules":{},"players":"1v1","name":"NorCal Weekly","format":1,"dsr":true,"bestOf":3,"bans":2,"by":"x"}"#;
        assert_eq!(serde_json::from_str::<Ruleset>(text).unwrap().hash(), r.hash());
        assert!(Ruleset { version: 3, by: "x".into(), ..r.clone() }.same_content(&r));
        assert!(!alc.same_content(&r));
    }

    #[test]
    fn normalize_clears_what_the_format_leaves_unused() {
        let mut r = Ruleset {
            name: "  Bo1 strikes ".into(),
            stage_choice: StageChoice::Strike,
            strikes: vec![1, 2, 1],
            bans: 2,
            dsr: true,
            ..Default::default()
        };
        r.normalize();
        assert_eq!((r.name.as_str(), r.bans, r.dsr, r.strikes.clone()), ("Bo1 strikes", 0, false, vec![1, 2, 1]));
        r.validate().unwrap();
        // Loser picks: no pattern.
        r.stage_choice = StageChoice::LoserPicks;
        r.normalize();
        assert!(r.strikes.is_empty());
        r.validate().unwrap();
        // With a set the stage choice is unused.
        let mut s = Ruleset { stage_choice: StageChoice::Random, ..weekly() };
        assert!(s.validate().is_err());
        s.normalize();
        assert_eq!(s.stage_choice, StageChoice::LoserPicks);
        s.validate().unwrap();
        // No set and no striking: no strike pattern.
        let mut f = Ruleset { strikes: vec![4], ..Default::default() };
        f.normalize();
        assert!(f.strikes.is_empty());
        f.validate().unwrap();
        // Normalizing twice changes nothing.
        let mut w = weekly();
        w.normalize();
        assert_eq!(w, weekly());
    }

    #[test]
    fn bad_rulesets_are_refused() {
        let three = StageLists { starters: vec![1, 2, 33], counterpicks: vec![] };
        let bad: Vec<(Ruleset, &str)> = vec![
            (Ruleset { format: 2, ..weekly() }, "newer"),
            (Ruleset { format: 0, ..weekly() }, "format"),
            (Ruleset { name: "".into(), ..weekly() }, "empty"),
            (Ruleset { name: " x".into(), ..weekly() }, "space"),
            (Ruleset { name: "x".repeat(33), ..weekly() }, "longer"),
            (Ruleset { name: "tab\there".into(), ..weekly() }, "letters"),
            (Ruleset { name: "emoji 🎮".into(), ..weekly() }, "letters"),
            (Ruleset { rules: MatchRules { stocks: 0, ..Default::default() }, ..weekly() }, "stocks"),
            (Ruleset { stages: StageLists { starters: vec![], counterpicks: vec![1] }, ..weekly() }, "starter"),
            (Ruleset { stages: StageLists { starters: vec![0], counterpicks: vec![] }, ..Default::default() }, "range"),
            (
                Ruleset { stages: StageLists { starters: vec![256], counterpicks: vec![] }, ..Default::default() },
                "range",
            ),
            (
                Ruleset { stages: StageLists { starters: vec![1, 1], counterpicks: vec![] }, ..Default::default() },
                "twice",
            ),
            (
                Ruleset { stages: StageLists { starters: vec![1], counterpicks: vec![1] }, ..Default::default() },
                "twice",
            ),
            (Ruleset { best_of: 1, ..weekly() }, "bestOf"),
            (Ruleset { best_of: 2, ..weekly() }, "bestOf"),
            (Ruleset { strikes: vec![1, 2], ..weekly() }, "leave exactly one"),
            (Ruleset { strikes: vec![2, 2, 1], ..weekly() }, "leave exactly one"),
            (Ruleset { strikes: vec![], ..weekly() }, "leave exactly one"),
            (Ruleset { strikes: vec![0, 1, 2, 1], ..weekly() }, "at least one"),
            (Ruleset { stages: three.clone(), ..weekly() }, "leave exactly one"),
            (Ruleset { strikes: vec![1, 2, 1], ..Default::default() }, "doesn't strike"),
            (Ruleset { bans: 4, ..weekly() }, "bans"),
            (Ruleset { bans: 1, ..Default::default() }, "for sets"),
            (Ruleset { dsr: true, ..Default::default() }, "for sets"),
            (
                Ruleset {
                    stages: StageLists { starters: vec![1, 2, 3], counterpicks: vec![] },
                    strikes: vec![1, 1],
                    bans: 3,
                    ..weekly()
                },
                "no stage",
            ),
        ];
        for (r, why) in bad {
            let err = r.validate().expect_err(&format!("{r:?}"));
            assert!(err.contains(why), "{why:?} not in {err:?}");
        }
        // Good edge cases: 3 starters struck 1-1, one starter and nothing to strike, 7 starters
        // 1-2-2-1, Japanese names, 32 characters.
        Ruleset { stages: three, strikes: vec![1, 1], ..weekly() }.validate().unwrap();
        Ruleset {
            stages: StageLists { starters: vec![2], counterpicks: vec![1] },
            stage_choice: StageChoice::Strike,
            ..Default::default()
        }
        .validate()
        .unwrap();
        Ruleset {
            stages: StageLists { starters: vec![1, 2, 3, 4, 5, 6, 9], counterpicks: vec![] },
            strikes: vec![1, 2, 2, 1],
            ..weekly()
        }
        .validate()
        .unwrap();
        Ruleset { name: "スマブラ カップ".into(), ..weekly() }.validate().unwrap();
        Ruleset { name: "x".repeat(32), ..weekly() }.validate().unwrap();
    }

    #[test]
    fn ruleset_codes() {
        assert_eq!(parse_ruleset_code("bcdfgh").as_deref(), Some("BCDFGH"));
        assert_eq!(parse_ruleset_code(" BCDFGH\n").as_deref(), Some("BCDFGH"));
        assert_eq!(parse_ruleset_code("ＢＣＤＦＧＨ").as_deref(), Some("BCDFGH"));
        for bad in ["", "BCDF", "BCDFG", "BCDFGHJ", "ABCDFG", "BCDFGY", "BCD FG", "123456"] {
            assert_eq!(parse_ruleset_code(bad), None, "{bad:?}");
        }
        let mut rng = rand::thread_rng();
        for _ in 0..200 {
            assert!(parse_ruleset_code(&random_ruleset_code(&mut rng)).is_some());
        }
    }
}
