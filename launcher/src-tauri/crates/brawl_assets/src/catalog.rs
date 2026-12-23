//! Declarative list of the Brawl / Project+ assets the launcher theme uses.
//!
//! Every entry names real game data: the archive (disc path and/or P+ SD path), the nested archive entry and the
//! texture name, with candidates tried in order (P+ SD first, then the disc). Paths and names were found by surveying
//! the NTSC-U Rev 1 disc and the Project+ SD card (`cli survey` lists an archive's textures and fonts).
//!
//! Menu textures in Brawl are mostly greyscale (I4/IA4) masks that the game tints through material colours, so the
//! PNGs are white/grey with alpha. The theme is expected to tint them in CSS (e.g. mask-image + background-color, or
//! filters) rather than redraw them.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::LazyLock;

/// Where a file is from: the disc (`"disc"`) or the Project+ SD card (`"sd"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Origin {
    Disc,
    Sd,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Disc => "disc",
            Origin::Sd => "sd",
        }
    }
}

impl std::fmt::Display for Origin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slice {
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
    pub left: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureCandidate {
    pub origin: Origin,
    /// Path relative to the disc's DATA/files (origin "disc") or to /Project+/pf/ (origin "sd").
    pub file: &'static str,
    /// Slash-separated path of the BRRES inside the archive ("" for a bare .brres).
    pub entry: &'static str,
    pub texture: &'static str,
    /// Expected size; used to disambiguate textures that share a name.
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureRole {
    pub role: &'static str,
    pub description: &'static str,
    pub optional: bool,
    pub candidates: Vec<TextureCandidate>,
    /// Nine-slice insets in source pixels, for CSS border-image.
    pub slice: Option<Slice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontCandidate {
    pub origin: Origin,
    pub file: &'static str,
    pub entry: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontRole {
    pub role: &'static str,
    pub description: &'static str,
    pub family: &'static str,
    pub weight_class: Option<u32>,
    pub optional: bool,
    pub candidates: Vec<FontCandidate>,
}

const MENUMAIN_DISC: &str = "menu2/mu_menumain_en.pac";
const MENUMAIN_SD: &str = "menu2/mu_menumain.pac";
const SELCHAR_DISC: &str = "menu2/sc_selcharacter_en.pac";
const SELCHAR_SD: &str = "menu2/sc_selcharacter.pac";

struct Both {
    disc: &'static str,
    sd: &'static str,
}

fn both(file: &Both, entry: &'static str, texture: &'static str, width: u32, height: u32) -> Vec<TextureCandidate> {
    let (width, height) = (Some(width), Some(height));
    vec![
        TextureCandidate { origin: Origin::Sd, file: file.sd, entry, texture, width, height },
        TextureCandidate { origin: Origin::Disc, file: file.disc, entry, texture, width, height },
    ]
}

const MENUMAIN: Both = Both { disc: MENUMAIN_DISC, sd: MENUMAIN_SD };
const SELCHAR: Both = Both { disc: SELCHAR_DISC, sd: SELCHAR_SD };

static TEXTURE_ROLES: LazyLock<Vec<TextureRole>> = LazyLock::new(|| {
    let sd_only = |entry, texture, width| {
        vec![TextureCandidate {
            origin: Origin::Sd,
            file: "menu2/sc_selmap.pac",
            entry,
            texture,
            width: Some(width),
            height: None,
        }]
    };
    let all = |s: u32| Some(Slice { top: s, right: s, bottom: s, left: s });
    vec![
        TextureRole {
            role: "background",
            description: concat!(
                "Project+ menu background gradient (stage select backdrop, RGBA8 4x1024, teal to dark to blue); stretch to cover. ",
                "Brawl's own menu backdrop is a 3D scene with no single texture, so there is no disc fallback.",
            ),
            optional: true,
            candidates: sd_only("MiscData[20]", "bg_gradient", 4),
            slice: None,
        },
        TextureRole {
            role: "backgroundTile",
            description: "Project+ stage-select grid tile (I4 32x32), repeatable overlay for the background.",
            optional: true,
            candidates: sd_only("MiscData[20]", "bg_grid", 32),
            slice: None,
        },
        TextureRole {
            role: "button",
            description: "Common menu key/button plate: rounded square, black rim, bevelled grey face (MenCmn00, IA4 48x48).",
            optional: false,
            candidates: [
                both(&MENUMAIN, "MiscData[4]", "MenCmn00", 48, 48),
                both(&SELCHAR, "MiscData[60]", "MenCmn00", 48, 48),
            ]
            .concat(),
            slice: all(16),
        },
        TextureRole {
            role: "buttonSelected",
            description: "Highlighted name-entry key: white outer rim, black ring, light grey fill (MenSelchrEntryW01b, IA4 40x32).",
            optional: false,
            candidates: both(&MENUMAIN, "MiscData[13]/TextureData[9]", "MenSelchrEntryW01b", 40, 32),
            slice: all(7),
        },
        TextureRole {
            role: "panel",
            description: "Name-entry key panel: white outer rim, black ring, dark grey fill (MenSelchrEntryW01, IA4 32x24).",
            optional: false,
            candidates: [
                both(&MENUMAIN, "MiscData[2]", "MenSelchrEntryW01", 32, 24),
                both(&SELCHAR, "MiscData[30]", "MenSelchrEntryW01", 32, 24),
            ]
            .concat(),
            slice: all(7),
        },
        TextureRole {
            role: "cursor",
            description: "Player selection marker \"P1\" tag from the stage/character select (MenSelmapCursorPly.1, IA4 32x24).",
            optional: true,
            candidates: both(&MENUMAIN, "MiscData[0]", "MenSelmapCursorPly.1", 32, 24),
            slice: None,
        },
    ]
});

/// `TEXTURE_ROLES`.
pub fn texture_roles() -> &'static [TextureRole] {
    &TEXTURE_ROLES
}

static FONT_ROLES: LazyLock<Vec<FontRole>> = LazyLock::new(|| {
    let font = |origin, file, entry| FontCandidate { origin, file, entry };
    vec![
        FontRole {
            role: "menuFont",
            description: "Brawl's main UI font (latin, 34x40 cells, 996 characters), used for menu text and descriptions.",
            family: "BrawlMenu",
            weight_class: None,
            optional: false,
            candidates: vec![
                font(Origin::Sd, "system/common3.pac", "MiscData[9]"),
                font(Origin::Disc, "system/font/font_latin1.arc", ""),
                font(Origin::Disc, "system/common3_en.pac", "MiscData[9]"),
            ],
        },
        FontRole {
            role: "titleFont",
            description: "Brawl's heavy display font (32x32 cells, latin + kana, 427 characters).",
            family: "BrawlTitle",
            weight_class: Some(700),
            optional: true,
            candidates: vec![
                font(Origin::Sd, "system/common2.pac", "MiscData[9]"),
                font(Origin::Disc, "system/font/font_hira.brfnt", ""),
                font(Origin::Disc, "system/common2_en.pac", "MiscData[9]"),
            ],
        },
        FontRole {
            role: "smallFont",
            description: "Brawl's compact UI font (20x24 cells, 739 characters).",
            family: "BrawlSmall",
            weight_class: None,
            optional: true,
            candidates: vec![
                font(Origin::Sd, "system/common2.pac", "MiscData[10]"),
                font(Origin::Disc, "system/font/font_melee.brfnt", ""),
                font(Origin::Disc, "system/common2_en.pac", "MiscData[10]"),
            ],
        },
    ]
});

/// `FONT_ROLES`.
pub fn font_roles() -> &'static [FontRole] {
    &FONT_ROLES
}

// ---------------------------------------------------------------------------------------------------------------
// Sound effects.
//
// Taken from the disc's sound archive (sound/smashbros_sound.brsar), by the archive's own symbol names. Project+
// replaces whole sound groups with /Project+/pf/sfx/<group>.sawnd files on the SD card; an "sd" candidate reads the
// sound out of that replacement and is skipped when P+ does not replace the sound's group. (P+ 3.x replaces group 0,
// which holds the star KO sound, with identical audio, and does not replace Fox's group.) Entries were identified
// with `cli sounds` and the fighter's action scripts. Brawl's FitFox.pac plays snd_se_fox_Special_L01 at the start
// of the down special, but that wave is byte-identical to snd_se_Wolf_Special_L01 (Brawl's shared Reflector sound,
// what P+ players know as Wolf's shine). P+'s FitFox.pac instead plays snd_se_item_Item_Get (sound 8109) from the
// main subactions of SpecialLwStart and SpecialAirLwStart: the short Melee-style shine that P+'s Fox makes in game.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundCandidate {
    pub origin: Origin,
    /// BRSAR symbol name of a wave sound.
    pub sound: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundRole {
    pub role: &'static str,
    pub description: &'static str,
    pub optional: bool,
    pub candidates: [SoundCandidate; 2],
}

/// The sound archive, relative to the disc's DATA/files (P+ keeps using the disc's).
pub const BRSAR_FILE: &str = "sound/smashbros_sound.brsar";

const fn sound_both(sound: &'static str) -> [SoundCandidate; 2] {
    [SoundCandidate { origin: Origin::Sd, sound }, SoundCandidate { origin: Origin::Disc, sound }]
}

pub const SOUND_ROLES: [SoundRole; 4] = [
    SoundRole {
        role: "chat-message",
        description: concat!(
            "Fox's shine as P+ plays it, snd_se_item_Item_Get in snd_group_item (ADPCM 16000 Hz, about 0.12 s; not ",
            "snd_se_fox_Special_L01, Brawl's 2 s Reflector sound that Wolf shares). Played for a new chat message.",
        ),
        optional: false,
        candidates: sound_both("snd_se_item_Item_Get"),
    },
    SoundRole {
        role: "invite",
        description: concat!(
            "Star KO twinkle (\"hoshikie\", star vanish), snd_se_common_Damage_hoshikie in snd_group_joucyu (ADPCM 22050 Hz, ",
            "about 1.1 s): the sparkle when a fighter flies into the background, not the voice. Played for an invite.",
        ),
        optional: false,
        candidates: sound_both("snd_se_common_Damage_hoshikie"),
    },
    SoundRole {
        role: "match-found",
        description: concat!(
            "The siren under Brawl's \"Challenger Approaching\" screen, snd_se_Dispay_challenger_siren in snd_group_menu ",
            "(ADPCM 16000 Hz, about 4.4 s; P+ keeps it as it is). Played when a search finds a match while the game ",
            "isn't focused (bug report #950).",
        ),
        optional: false,
        candidates: sound_both("snd_se_Dispay_challenger_siren"),
    },
    SoundRole {
        role: "room-joined",
        description: concat!(
            "Brawl's Wi-Fi \"connected\" jingle, snd_se_menu_wifi_connect_success in snd_group_menu (ADPCM 24000 Hz, about ",
            "0.8 s; P+ keeps it as it is). Played when a player joins the player's room while the game isn't focused.",
        ),
        optional: false,
        candidates: sound_both("snd_se_menu_wifi_connect_success"),
    },
];

// ---------------------------------------------------------------------------------------------------------------
// Stock icons.
//
// StockFaceTex.brres holds one TEX0 per character costume. The character number ("stock id") is the same on the disc
// and in P+, but the naming differs:
//   disc (StockFaceTex_en.brres): "InfStc.<id*10 + costume>" padded to 3 digits, costumes 1..9 (C4 + PLT0)
//   P+   (StockFaceTex.brres):    "InfStc.<id*50 + costume>" padded to 4 digits (BrawlEx style, C8 + PLT0)
// The id -> character table below was established by viewing every icon.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StockCharacter {
    pub key: &'static str,
    pub name: &'static str,
    pub id: u32,
    pub pplus_only: bool,
    pub disc_only: bool,
}

const fn stock(key: &'static str, name: &'static str, id: u32, pplus_only: bool, disc_only: bool) -> StockCharacter {
    StockCharacter { key, name, id, pplus_only, disc_only }
}

pub const STOCK_CHARACTERS: [StockCharacter; 45] = [
    stock("mario", "Mario", 0, false, false),
    stock("donkey_kong", "Donkey Kong", 1, false, false),
    stock("link", "Link", 2, false, false),
    stock("samus", "Samus", 3, false, false),
    stock("yoshi", "Yoshi", 4, false, false),
    stock("kirby", "Kirby", 5, false, false),
    stock("fox", "Fox", 6, false, false),
    stock("pikachu", "Pikachu", 7, false, false),
    stock("luigi", "Luigi", 8, false, false),
    stock("captain_falcon", "Captain Falcon", 9, false, false),
    stock("ness", "Ness", 10, false, false),
    stock("bowser", "Bowser", 11, false, false),
    stock("peach", "Peach", 12, false, false),
    stock("zelda", "Zelda", 13, false, false),
    stock("sheik", "Sheik", 14, false, false),
    stock("ice_climbers", "Ice Climbers", 15, false, false),
    stock("marth", "Marth", 16, false, false),
    stock("mr_game_and_watch", "Mr. Game & Watch", 17, false, false),
    stock("falco", "Falco", 18, false, false),
    stock("ganondorf", "Ganondorf", 19, false, false),
    stock("meta_knight", "Meta Knight", 21, false, false),
    stock("pit", "Pit", 22, false, false),
    stock("zero_suit_samus", "Zero Suit Samus", 23, false, false),
    stock("olimar", "Olimar", 24, false, false),
    stock("lucas", "Lucas", 25, false, false),
    stock("diddy_kong", "Diddy Kong", 26, false, false),
    // Slot 27 is Pokemon Trainer on the disc and Mewtwo in Project+.
    stock("pokemon_trainer", "Pokemon Trainer", 27, false, true),
    stock("mewtwo", "Mewtwo", 27, true, false),
    stock("charizard", "Charizard", 28, false, false),
    stock("squirtle", "Squirtle", 29, false, false),
    stock("ivysaur", "Ivysaur", 30, false, false),
    stock("king_dedede", "King Dedede", 31, false, false),
    stock("lucario", "Lucario", 32, false, false),
    stock("ike", "Ike", 33, false, false),
    stock("rob", "R.O.B.", 34, false, false),
    stock("jigglypuff", "Jigglypuff", 36, false, false),
    stock("wario", "Wario", 37, false, false),
    stock("roy", "Roy", 39, true, false),
    stock("toon_link", "Toon Link", 40, false, false),
    stock("knuckles", "Knuckles", 42, true, false),
    stock("wolf", "Wolf", 43, false, false),
    stock("giga_bowser", "Giga Bowser", 44, true, false),
    stock("snake", "Snake", 45, false, false),
    stock("sonic", "Sonic", 46, false, false),
    stock("wario_man", "Wario-Man", 66, true, false),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StockFile {
    pub file: &'static str,
    pub entry: &'static str,
}

/// `STOCK_FILES[origin]`.
pub const fn stock_file(origin: Origin) -> StockFile {
    match origin {
        Origin::Sd => StockFile { file: "menu/common/StockFaceTex.brres", entry: "" },
        Origin::Disc => StockFile { file: "menu/common/StockFaceTex_en.brres", entry: "" },
    }
}

/// `stockTextureName(origin, id, costume)` (the costume is 1 where a caller has none).
pub fn stock_texture_name(origin: Origin, id: u32, costume: u32) -> String {
    match origin {
        Origin::Sd => format!("InfStc.{:04}", id * 50 + costume),
        Origin::Disc => format!("InfStc.{:03}", id * 10 + costume),
    }
}

/// Parses a stock texture name back to (id, costume) for the given naming scheme.
pub fn parse_stock_texture_name(origin: Origin, name: &str) -> Option<(u32, u32)> {
    // /^InfStc\.(\d+)$/
    let digits = name.strip_prefix("InfStc.")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (length, per) = match origin {
        Origin::Sd => (4, 50),
        Origin::Disc => (3, 10),
    };
    if digits.len() != length {
        return None;
    }
    let n: u32 = digits.parse().ok()?;
    if n % per == 0 {
        return None;
    }
    Some((n / per, n % per))
}
