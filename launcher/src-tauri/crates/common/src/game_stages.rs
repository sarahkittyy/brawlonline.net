//! Each plugin game's stage select (docs/design/games-review.md sections 1 and 5): its stage ids (the `srStageKind`s
//! a replay, a spectated game and a ruleset of that game hold), their names and their icons in the build's own
//! `menu2/sc_selmap.pac`. A mod puts its own stages in P+'s numbers (Cobalt's 0x07 is Dive to the Heart, P+'s Kongo
//! Jungle), so a stage id means nothing without its game.
//!
//! Read off each build's card (2026-12-07, card 1298), in stage select order:
//! - Cobalt 1.34 (P+ v3.2's design): the netplay preset `pf/stage/switch/SwitchFF.rss` has P+'s 61 slots, ids and
//!   icons; the names are its `MenSelmapFrontStname.<icon>` images.
//! - REX 0.5 and REX Raturdays TE 1.2.0 (P+'s older design): `Source/Project+/StageTable.asm`'s TABLE_STAGES (each
//!   entry the stage id, then the icon) in TABLE_1..3's order; the names are the name images (the file's comments
//!   are off for some).
//! - vBrawl V4 (P+ v3.2's design over vanilla Brawl): its SwitchFF.rss (41 slots), the icon from the slot's cosmetic
//!   as P+'s stage select maps it (35-49 are icons 80-94, 61-64 are 95-98); the names are its name images, with
//!   "(Melee)" added to Melee's Yoshi's Island, which the game names like Brawl's.
//! - Project+ Ex 1.8: not read (no card here); P+'s own until it is.
//! - Combo Mode 1.2.1 (P+ v3.2's design over vanilla Brawl, 2026-12-12): its SwitchFF.rss, as COMBO says.
//! - Brawl Minus 5.1.5 (P+'s older design, 2026-12-24): its `StageTable.asm`, as MINUS says.

use crate::games_catalog::{self, CatalogGame};
use crate::online_games::{build_name, PPLUS_ONLINE_GAME};
use crate::stages::{StageInfo, StageRow, PPLUS_STAGES};
use serde::Serialize;
use std::sync::OnceLock;

const COBALT: &[StageRow] = &[
    // Page 1
    (0x2a, "Midair Stadium", 51),
    (0x06, "Bowser's Castle", 6),
    (0x19, "Castle Siege", 21),
    (0x43, "Sky Sanctuary Zone", 83),
    (0x47, "Last Corridor", 87),
    (0x49, "Phendrana", 89),
    (0x1d, "Distant Planet", 23),
    (0x0d, "Yoshi's Island", 13),
    (0x1c, "Wario Land", 22),
    (0x1f, "Sectonia's Gem", 25),
    (0x02, "Final Destination", 2),
    (0x05, "Metal Cavern", 5),
    (0x2d, "Dream Land", 54),
    (0x0c, "Frigate Husk", 12),
    (0x09, "Temple of Time", 9),
    (0x23, "Green Hill Zone", 29),
    (0x21, "Smashville", 27),
    (0x01, "Battlefield", 1),
    (0x2e, "Pokémon Stadium 2", 59),
    (0x03, "Delfino's Secret", 3),
    (0x04, "Luigi's Mansion", 4),
    // Page 2
    (0x2f, "Peach's Castle", 55),
    (0x07, "Dive to the Heart", 7),
    (0x08, "Rumble Falls", 8),
    (0x33, "Twilight Castle", 10),
    (0x29, "Mementos", 50),
    (0x0e, "Halberd", 14),
    (0x32, "Planet Zebes", 58),
    (0x14, "Saffron City", 16),
    (0x15, "Kalos Pokémon League", 17),
    (0x30, "Hakurei Shrine", 56),
    (0x13, "Zoness", 15),
    (0x2c, "King of Fighters Stadium", 53),
    (0x20, "New Pork City", 26),
    (0x17, "Infinite Glacier", 19),
    (0x31, "Aeropolis", 57),
    (0x16, "Death Race", 18),
    (0x18, "Xenoblade Chronicles", 20),
    (0x1e, "Skyworld", 24),
    (0x22, "Shadow Moses Island", 28),
    (0x24, "Suzaku Castle", 30),
    (0x37, "Training Room", 60),
    // Page 3
    (0x45, "Planet's Core", 85),
    (0x41, "Luigi Circuit", 81),
    (0x4c, "High Entia Tomb", 92),
    (0x4f, "Old School Building", 95),
    (0x46, "Arena Ferox", 86),
    (0x2b, "Jungle Japes", 52),
    (0x4a, "Radical Highway", 90),
    (0x42, "Clock Town", 82),
    (0x51, "Pirate Ship", 97),
    (0x4d, "Lethal League", 93),
    (0x50, "Remix", 96),
    (0x48, "Bell Tower", 88),
    (0x0b, "Norfair Depths", 11),
    (0x52, "Venom", 98),
    (0x25, "Central Highway", 31),
    (0x4b, "Venus Lighthouse", 91),
    (0x40, "Dracula's Throne", 80),
    (0x44, "Dead Line", 84),
    (0x4e, "Subspace", 94),
];

const REX: &[StageRow] = &[
    // Page 1
    (0x0d, "Flower Garden", 13),
    (0x2a, "Yoshi's Story", 51),
    (0x86, "Woolly World", 122),
    (0x79, "Metal Cavern", 109),
    (0x40, "Doctor's Office", 32),
    (0x01, "Battlefield", 1),
    (0x77, "Golden Temple", 107),
    (0x29, "Temple of Time", 50),
    (0x33, "Skyloft", 10),
    (0x2e, "Pokémon Stadium 2", 59),
    (0x6c, "Kalos League", 93),
    (0x2d, "Dream Land", 54),
    (0x07, "Fountain of Dreams", 7),
    (0x69, "Great Cave Offensive", 90),
    (0x0b, "Ceres Space Colony", 11),
    (0x0c, "Frigate Husk", 12),
    (0x5e, "REX", 73),
    (0x13, "Lylat Cruise", 15),
    (0x21, "Smashville", 27),
    (0x19, "Castle Siege", 21),
    (0x1d, "Distant Planet", 23),
    (0x44, "Gaur Plains", 36),
    (0x22, "Shadow Moses Island", 28),
    (0x23, "Green Hill Zone", 29),
    (0x6a, "Crazy Gadget", 91),
    (0x4b, "Mementos", 43),
    (0x48, "Dr. Wily's Castle", 40),
    (0x02, "Final Destination", 2),
    (0x45, "Suzaku Castle", 37),
    (0x4a, "Dracula's Castle", 42),
    (0x41, "Midgar", 33),
    (0x4f, "Dive to the Heart", 47),
    (0x75, "High Charity", 105),
    (0x1c, "Wario Land", 22),
    (0x04, "Luigi's Mansion", 4),
    (0x03, "Delfino's Secret", 3),
    (0x6b, "Bowser's Castle", 92),
    // Page 2
    (0x06, "Mario Circuit", 6),
    (0x7b, "Dinosaur Land", 111),
    (0x53, "Mario Galaxy", 62),
    (0x2b, "Kongo Jungle", 52),
    (0x08, "Rumble Falls", 8),
    (0x24, "PictoChat", 30),
    (0x63, "WarioWare, Inc.", 78),
    (0x30, "Corneria", 56),
    (0x09, "Pirate Ship", 9),
    (0x74, "Great Bay", 104),
    (0x0e, "Halberd", 14),
    (0x15, "Spear Pillar", 17),
    (0x80, "Poké Floats", 116),
    (0x32, "Planet Zebes", 58),
    (0x16, "Port Town Aero Dive", 18),
    (0x31, "Big Blue", 57),
    (0x25, "Hanenbow", 31),
    (0x88, "Magicant", 124),
    (0x2c, "Onett", 53),
    (0x50, "Fourside", 48),
    (0x20, "New Pork City", 26),
    (0x46, "Arena Ferox", 38),
    (0x1e, "Skyworld", 24),
    (0x78, "Reset Bomb Forest", 108),
    (0x17, "Infinite Glacier", 19),
    (0x18, "Flat Zone 2", 20),
    (0x47, "Boxing Ring", 39),
    (0x42, "Wuhu Island", 34),
    (0x55, "Wii Fit Studio", 64),
    (0x87, "Windy Hill Zone", 123),
    (0x1f, "Pac-Maze", 25),
    (0x6e, "King of Fighters Stadium", 95),
    (0x72, "Mishima Dojo", 99),
    (0x5c, "Mushroom Kingdom U", 71),
    (0x05, "Mushroom Kingdom II", 5),
    (0x7a, "Rainbow Cruise", 110),
    (0x2f, "Princess Peach's Castle", 55),
    // Page 3
    (0x70, "Super Star Fox", 97),
    (0x6f, "Gyromite", 96),
    (0x7d, "Balloon Fight", 113),
    (0x71, "Stadium Arena", 98),
    (0x49, "Venus Lighthouse", 41),
    (0x14, "Midair Stadium", 16),
    (0x5d, "Ribbon Ring", 72),
    (0x61, "Living Room", 76),
    (0x51, "Emerald Coast", 49),
    (0x7f, "Eggmanland", 115),
    (0x65, "Planet Wisp", 86),
    (0x82, "Central Highway", 118),
    (0x4d, "Kamiki Village", 45),
    (0x67, "Deserted Island", 88),
    (0x54, "Daigo Temple", 63),
    (0x81, "Snag the Trophies", 117),
    (0x57, "Subspace", 66),
    (0x7e, "Dragon King", 114),
    (0x60, "Tetris", 75),
    (0x58, "Adventus", 67),
    (0x66, "High-Rise Building", 87),
    (0x4e, "Shibuya Terminal", 46),
    (0x52, "The Pit", 61),
    (0x43, "Battle Blast", 35),
    (0x59, "Hammer Express", 68),
    (0x5b, "Tower of Heaven", 70),
    (0x62, "Heavenly Host Elementary", 77),
    (0x37, "Training Room", 60),
    (0x56, "Spiral Mountain", 65),
    (0x73, "Minecraft World", 103),
    (0x4c, "Snowdin", 44),
    (0x8a, "Pridemoor Keep", 126),
    (0x68, "World Tournament", 89),
    (0x84, "Cookie Country", 120),
    (0x6d, "Sprout Tower", 94),
    (0x5a, "Minecart Madness", 69),
    (0x5f, "Battle Theater", 74),
];

const RATURDAYS: &[StageRow] = &[
    // Page 1
    (0x75, "High Charity", 105),
    (0x23, "Green Hill Zone", 29),
    (0x72, "Ratura", 99),
    (0x76, "Fancy Ruins", 106),
    (0x4f, "Dive to the Heart", 47),
    (0x0c, "Lumine Hall", 12),
    (0x5e, "REX", 73),
    (0x01, "Battlefield", 1),
    (0x2e, "Pokémon Stadium 2", 59),
    (0x4d, "Malt Shop", 45),
    // Page 2
    (0x79, "Metal Cavern", 109),
    (0x2a, "Yoshi's Story", 51),
    (0x2d, "Dream Land", 54),
    (0x07, "Q*bert", 7),
    (0x77, "Golden Temple", 107),
    (0x80, "Rocket Balloon", 116),
    (0x02, "No Destination", 2),
    (0x1f, "Brinstar", 25),
    (0x68, "Rival Arena", 89),
    (0x59, "Hammer Express", 68),
];

const VBRAWL: &[StageRow] = &[
    // Page 1
    (0x21, "Smashville", 27),
    (0x01, "Battlefield", 1),
    (0x02, "Final Destination", 2),
    (0x0d, "Yoshi's Island", 13),
    (0x13, "Lylat Cruise", 15),
    (0x2e, "Pokémon Stadium", 59),
    (0x03, "Delfino Plaza", 3),
    (0x0c, "Frigate Orpheon", 12),
    (0x19, "Castle Siege", 21),
    (0x0e, "Halberd", 14),
    (0x14, "Pokémon Stadium 2", 16),
    (0x2f, "Rainbow Cruise", 55),
    (0x04, "Luigi's Mansion", 4),
    (0x31, "Big Blue", 57),
    (0x09, "Pirate Ship", 9),
    // Page 2
    (0x05, "Mushroomy Kingdom", 5),
    (0x06, "Mario Circuit", 6),
    (0x08, "Rumble Falls", 8),
    (0x33, "Bridge of Eldin", 10),
    (0x0b, "Norfair", 11),
    (0x15, "Spear Pillar", 17),
    (0x16, "Port Town Aero Dive", 18),
    (0x1c, "WarioWare, Inc.", 22),
    (0x1d, "Distant Planet", 23),
    (0x20, "New Pork City", 26),
    (0x17, "Summit", 19),
    (0x1e, "Skyworld", 24),
    (0x07, "75 m", 7),
    (0x1f, "Mario Bros.", 25),
    (0x18, "Flat Zone 2", 20),
    (0x24, "PictoChat", 30),
    (0x25, "Hanenbow", 31),
    (0x22, "Shadow Moses Island", 28),
    (0x23, "Green Hill Zone", 29),
    // Page 3
    (0x29, "Temple", 50),
    (0x2a, "Yoshi's Island (Melee)", 51),
    (0x2b, "Jungle Japes", 52),
    (0x2c, "Onett", 53),
    (0x30, "Corneria", 56),
    (0x2d, "Green Greens", 54),
    (0x32, "Brinstar", 58),
];

/// Brawl Minus 5.1.5 (P+'s older design with Project M's striking, 2026-12-24): its `Source/Project+/StageTable.asm`,
/// each stage once (its pages name Lavender Town twice, and King of the Hill's slot also under Lavaville's icon). Left out:
/// Princess Peach's Castle 0x5D, whose stage list `stageslot/5D.asl` is not on the card. No page sizes: its pages have empty
/// places, and its random switch goes by slot, not by a place on a page.
const MINUS: &[StageRow] = &[
    // Page 1
    (0x29, "Temple", 50),
    (0x19, "Castle Siege", 21),
    (0x32, "Brinstar", 58),
    (0x07, "75 m", 7),
    (0x03, "Delfino Plaza", 3),
    (0x0c, "Frigate Orpheon", 12),
    (0x0b, "Norfair", 11),
    (0x08, "Rumble Falls", 8),
    (0x04, "Luigi's Mansion", 4),
    (0x53, "Peach's Castle 64", 62),
    (0x1e, "Skyworld", 24),
    (0x0d, "Yoshi's Island", 13),
    (0x4f, "Hyrule Castle 64", 47),
    (0x20, "New Pork City", 26),
    (0x50, "Another Dimension", 48),
    (0x2d, "Dream Land 64", 54),
    (0x2a, "Yoshi's Story", 51),
    (0x13, "Lylat Cruise", 15),
    (0x2e, "Pokémon Stadium", 59),
    (0x15, "Spear Pillar", 17),
    (0x1c, "WarioWare, Inc.", 22),
    (0x21, "Smashville", 27),
    (0x23, "Green Hill Zone", 29),
    (0x62, "Fountain of Dreams", 77),
    (0x01, "Battlefield", 1),
    (0x02, "Final Destination", 2),
    (0x61, "Brawl Minus Arena", 76),
    // Page 2
    (0x48, "Venus Lighthouse", 40),
    (0x1f, "Mario Bros.", 25),
    (0x2c, "Onett", 53),
    (0x4b, "Mushroom Kingdom", 43),
    (0x30, "Corneria", 56),
    (0x16, "Port Town Aero Dive", 18),
    (0x2f, "Rainbow Cruise", 55),
    (0x4c, "Kongo Jungle 64", 44),
    (0x31, "Big Blue", 57),
    (0x49, "Trophy Room", 41),
    (0x05, "Mushroomy Kingdom", 5),
    (0x1d, "Distant Planet", 23),
    (0x0e, "Halberd", 14),
    (0x51, "Meta-Crystal 64", 49),
    (0x56, "Yoshi's Island (Melee)", 65),
    (0x18, "Lavender Town", 20),
    (0x63, "Gyromite", 74),
    (0x09, "Pirate Ship", 9),
    (0x33, "Bridge of Eldin", 10),
    (0x06, "Mario Circuit", 6),
    (0x22, "Shadow Moses Island", 28),
    (0x17, "Summit", 19),
    (0x57, "Flat Zone 2", 66),
    (0x25, "Hanenbow", 31),
    (0x24, "PictoChat", 30),
    (0x2b, "Jungle Japes", 52),
    (0x14, "Pokémon Stadium 2", 16),
    // Page 3
    (0x37, "Training Room", 60),
    (0x42, "Green Greens", 63),
    (0x43, "King of the Hill", 64),
    (0x44, "Hammer Express", 61),
    (0x45, "Subspace", 68),
    (0x47, "Fawful's Lair", 67),
];

/// Combo Mode 1.2.1 (P+ v3.2's design over vanilla Brawl, 2026-12-12): its SwitchFF.rss (49 slots on pages of 14, 14
/// and 21; Switch00..02 have the same pages), the icon its slot's cosmetic (the card's sc_selmap.pac names its icons by
/// cosmetic, 32 and 35-41 for its own stages); the names are its name images. Two are "GREEN HILL ZONE" there: 0x43 is
/// P+'s (GreenHillZone_PPlus.param), named "(P+)" here as Melee's Yoshi's Island is "(Melee)" on vBrawl's.
const COMBO: &[StageRow] = &[
    // Page 1
    (0x01, "Battlefield", 1),
    (0x02, "Final Destination (Melee)", 2),
    (0x14, "Pokémon Stadium 3", 16),
    (0x21, "Smashville", 27),
    (0x0d, "Yoshi's Island", 13),
    (0x40, "Snowman's Land", 35),
    (0x41, "Wario Land", 36),
    (0x43, "Green Hill Zone (P+)", 38),
    (0x03, "Delfino Plaza", 3),
    (0x42, "Frigate Husk", 37),
    (0x44, "Metal Cavern", 39),
    (0x45, "The Pit", 40),
    (0x46, "Edo Town", 41),
    (0x47, "Bugaria Outskirts", 32),
    // Page 2
    (0x33, "Bridge of Eldin", 10),
    (0x0b, "Norfair", 11),
    (0x0c, "Frigate Orpheon", 12),
    (0x0e, "Halberd", 14),
    (0x13, "Lylat Cruise", 15),
    (0x19, "Castle Siege", 21),
    (0x1c, "WarioWare, Inc.", 22),
    (0x1e, "Skyworld", 24),
    (0x24, "PictoChat", 30),
    (0x2a, "Yoshi's Story", 51),
    (0x2b, "Jungle Japes", 52),
    (0x30, "Corneria", 56),
    (0x2d, "Green Greens", 54),
    (0x2e, "Pokémon Stadium", 59),
    // Page 3
    (0x04, "Luigi's Mansion", 4),
    (0x05, "Mushroomy Kingdom", 5),
    (0x06, "Mario Circuit", 6),
    (0x08, "Rumble Falls", 8),
    (0x09, "Pirate Ship", 9),
    (0x15, "Spear Pillar", 17),
    (0x16, "Port Town Aero Dive", 18),
    (0x1d, "Distant Planet", 23),
    (0x20, "New Pork City", 26),
    (0x17, "Summit", 19),
    (0x07, "75 m", 7),
    (0x1f, "Mario Bros.", 25),
    (0x18, "Flat Zone 2", 20),
    (0x25, "Hanenbow", 31),
    (0x22, "Shadow Moses Island", 28),
    (0x23, "Green Hill Zone", 29),
    (0x29, "Temple", 50),
    (0x2c, "Onett", 53),
    (0x2f, "Rainbow Cruise", 55),
    (0x31, "Big Blue", 57),
    (0x32, "Brinstar", 58),
];

fn rows(list: impl IntoIterator<Item = StageRow>) -> Vec<StageInfo> {
    list.into_iter().map(|(id, name, icon)| StageInfo { id, name, icon }).collect()
}

/// Stages a game's card has on its stage select that are not played online, by mm's id: our copy of the card takes them
/// off its stage select's pages (ppo-dolphin-mods' netplay_stages), so they can be neither seen nor picked in the netplay boot
/// (online, and offline play there), mm's games table leaves them out of `stageSelect` (no ruleset of it may name
/// them), and the Rulesets page doesn't offer them. Combo Mode's The Pit 0x45, a smaller Final Destination
/// (2026-12-13): its first page shows 13, which Combo's stage select lays out as rows of 3, 4, 4 and 2 (its
/// MenSelmapPos_TopN CHR0). Names and icons are kept (OFF_SELECT) for a recording from before.
const HIDDEN: &[(&str, &[u32])] = &[("combo-1.2.1", &[0x45])];

fn hidden_of(game: &str) -> &'static [u32] {
    HIDDEN.iter().find(|(id, _)| *id == game).map_or(&[], |(_, ids)| *ids)
}

/// The stages our copy of a game's card takes off its stage select's pages (HIDDEN); none for most games.
pub fn game_hidden_stages<'a>(game: impl Into<GameRef<'a>>) -> &'static [u32] {
    table_of(game.into()).map_or(&[], hidden_of)
}

/// Cobalt 1.35 (2026-12-08): 1.34's stages with two renamed in their name images: 0x29 Mementos is "Entrance" (new
/// icon, the same stage files), and 0x52 Venom is "Velvet Room" (a new stage in that slot: stageslot/52.asl names
/// Velvet where it named Venom and Venom_R).
fn cobalt_1_35_named() -> Vec<StageRow> {
    COBALT
        .iter()
        .map(|&(id, name, icon)| match id {
            0x29 => (id, "Entrance", icon),
            0x52 => (id, "Velvet Room", icon),
            _ => (id, name, icon),
        })
        .collect()
}

/// Cobalt 1.35's stage select is its own default preset, `pf/stage/switch/Switch00.rss` (bug report #606, 2026-12-11):
/// two pages of 27 and 33, the order Cobalt's offline boot shows. Its netplay preset SwitchFF.rss is P+'s file (P+'s
/// three pages in P+'s order), so our card writes Switch00's into it (ppo-dolphin-mods' netplay_stages) and the online stage select
/// and offline play in the netplay boot show Cobalt's own. Same slot table, so the same stages but 0x41 Luigi Circuit,
/// which is on Cobalt's other presets only (Switch02..06): kept for names and icons (COBALT_1_35_OFF), not on the pages.
const COBALT_1_35_PAGES: [&[u32]; 2] = [
    &[
        0x2a, 0x19, 0x47, 0x49, 0x13, 0x15, 0x46, 0x04, 0x18, 0x07, 0x17, 0x52, 0x23, 0x02, 0x0c, 0x1e, 0x4c, 0x40, 0x29,
        0x25, 0x09, 0x21, 0x01, 0x2e, 0x4a, 0x1f, 0x33,
    ],
    &[
        0x08, 0x0e, 0x32, 0x14, 0x05, 0x03, 0x1d, 0x2c, 0x20, 0x31, 0x16, 0x22, 0x2d, 0x06, 0x1c, 0x4f, 0x2b, 0x45, 0x44,
        0x42, 0x51, 0x50, 0x4d, 0x48, 0x0b, 0x4b, 0x4e, 0x2f, 0x43, 0x0d, 0x30, 0x24, 0x37,
    ],
];

struct Game {
    /// mm's id (server/config/games.json).
    id: &'static str,
    /// TABLES: its stage select, in order.
    stages: Vec<StageInfo>,
    /// PAGE_SIZES.
    page_sizes: Option<Vec<usize>>,
    /// OFF_SELECT: its stages that are not on its stage select's pages: names and icons only (a recording, a ruleset).
    off_select: Vec<StageInfo>,
}

/// The games whose stage select is known, by mm's id (TABLES, PAGE_SIZES and OFF_SELECT, in TABLES' order).
///
/// PAGE_SIZES: how many stages each page of a mod's stage select has, in TABLES' order (the "Page" comments above): a
/// page's position n is its n-th stage on the stage select and the n-th bit of its random switch. Cobalt 1.34's and
/// vBrawl's match their SwitchFF.rss page tables (checked 2026-12-09), Cobalt 1.35's its Switch00.rss (2026-12-11);
/// REX's and Raturdays' are their StageTable.asm TABLE_1..3.
fn tables() -> &'static [Game] {
    static TABLES: OnceLock<Vec<Game>> = OnceLock::new();
    TABLES.get_or_init(|| {
        let named = cobalt_1_35_named();
        let of = |id: u32| *named.iter().find(|row| row.0 == id).expect("a Cobalt stage");
        let cobalt_1_35 = rows(COBALT_1_35_PAGES.iter().flat_map(|page| page.iter()).map(|id| of(*id)));
        let cobalt_1_35_off = rows(named.iter().copied().filter(|(id, _, _)| !COBALT_1_35_PAGES.iter().any(|page| page.contains(id))));
        let combo = hidden_of("combo-1.2.1");
        let game = |id, stages, page_sizes: Option<&[usize]>, off_select| Game { id, stages, page_sizes: page_sizes.map(<[usize]>::to_vec), off_select };
        vec![
            game(PPLUS_ONLINE_GAME, PPLUS_STAGES.to_vec(), None, vec![]),
            game("pex-1.8", PPLUS_STAGES.to_vec(), None, vec![]),
            game("cobalt-1.34", rows(COBALT.iter().copied()), Some(&[21, 21, 19]), vec![]),
            // (Cobalt 1.35.2 and later releases that kept them: `tables` in mm's table)
            game("cobalt-1.35", cobalt_1_35, Some(&COBALT_1_35_PAGES.map(<[u32]>::len)), cobalt_1_35_off),
            game("rex-0.5", rows(REX.iter().copied()), Some(&[37, 37, 37]), vec![]),
            game("rex-raturdays-1.2.0", rows(RATURDAYS.iter().copied()), Some(&[10, 10]), vec![]),
            // R+ (2026-12-10): Raturdays renamed, its stage table and SwitchFF.rss unchanged.
            game("rplus", rows(RATURDAYS.iter().copied()), Some(&[10, 10]), vec![]),
            game("vbrawl-v4", rows(VBRAWL.iter().copied()), Some(&[15, 19, 7]), vec![]),
            // The card's pages are 14, 14 and 21; The Pit (HIDDEN) is off our copy's first.
            game(
                "combo-1.2.1",
                rows(COMBO.iter().copied().filter(|(id, _, _)| !combo.contains(id))),
                Some(&[13, 14, 21]),
                rows(COMBO.iter().copied().filter(|(id, _, _)| combo.contains(id))),
            ),
            game("minus-5.1.5", rows(MINUS.iter().copied()), None, vec![]),
        ]
    })
}

fn table(key: &str) -> Option<&'static Game> {
    tables().iter().find(|game| game.id == key)
}

/// A game, as these take it: mm's id; `Absent` (undefined on the page) or "" for Project+ (a stream or ruleset
/// from before games, which has no `game`); `Unknown` (null) for a game the launcher doesn't know
/// ([`game_of_build`]'s unknown build), which has no stages here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameRef<'a> {
    Absent,
    Unknown,
    Id(&'a str),
}

impl<'a> From<&'a str> for GameRef<'a> {
    fn from(id: &'a str) -> Self {
        GameRef::Id(id)
    }
}

impl<'a> From<&'a String> for GameRef<'a> {
    fn from(id: &'a String) -> Self {
        GameRef::Id(id)
    }
}

impl<'a> GameRef<'a> {
    /// What [`game_of_build`] gave: `None` is a game the launcher doesn't know.
    pub fn of_build(game: Option<&'a str>) -> Self {
        game.map_or(GameRef::Unknown, GameRef::Id)
    }

    /// A value that may be missing (a ruleset's `game`, a setting): `None` is Project+.
    pub fn or_pplus(game: Option<&'a str>) -> Self {
        game.map_or(GameRef::Absent, GameRef::Id)
    }

    /// `!game`: undefined, null or "".
    pub(crate) fn is_empty(self) -> bool {
        matches!(self, GameRef::Absent | GameRef::Unknown | GameRef::Id(""))
    }
}

fn table_of(game: GameRef<'_>) -> Option<&str> {
    match game {
        GameRef::Unknown => None,
        GameRef::Absent | GameRef::Id("") => Some(PPLUS_ONLINE_GAME),
        // (a release that takes another's tables: its entry's `tables`)
        GameRef::Id(id) => Some(games_catalog::tables_of(id)),
    }
}

/// A mod's stage select page by page (its stage ids) as our copy of its card has it (without its hidden stages); None for
/// Project+ and a game whose pages are not known.
pub fn game_stage_pages<'a>(game: impl Into<GameRef<'a>>) -> Option<Vec<Vec<u32>>> {
    let game = table(table_of(game.into())?)?;
    let sizes = game.page_sizes.as_ref()?;
    let ids: Vec<u32> = game.stages.iter().map(|s| s.id).collect();
    let mut at = 0;
    Some(
        sizes
            .iter()
            .map(|n| {
                let from = at.min(ids.len());
                at += n;
                ids[from..at.min(ids.len())].to_vec()
            })
            .collect(),
    )
}

/// A game's stages in its stage select's order; none for a game whose stage select is not known.
pub fn game_stages<'a>(game: impl Into<GameRef<'a>>) -> &'static [StageInfo] {
    table_of(game.into()).and_then(table).map_or(&[], |game| &game.stages)
}

/// Every stage the launcher knows of a game (game_stages and those off its stage select's pages), for their icons.
pub fn game_known_stages<'a>(game: impl Into<GameRef<'a>>) -> Vec<StageInfo> {
    match table_of(game.into()).and_then(table) {
        Some(game) => game.stages.iter().chain(&game.off_select).copied().collect(),
        None => Vec::new(),
    }
}

/// Whether the launcher knows the game's stages (names and icons).
pub fn knows_game_stages<'a>(game: impl Into<GameRef<'a>>) -> bool {
    table_of(game.into()).and_then(table).is_some()
}

/// Whether it is Project+ (mm's id, none or "").
pub fn is_pplus<'a>(game: impl Into<GameRef<'a>>) -> bool {
    table_of(game.into()) == Some(PPLUS_ONLINE_GAME)
}

/// A stage of a game, or None for a stage or a game the launcher doesn't know.
pub fn game_stage_info<'a>(game: impl Into<GameRef<'a>>, id: u32) -> Option<&'static StageInfo> {
    let game = table(table_of(game.into())?)?;
    // (the last of two entries with one id is taken; no table has two)
    game.off_select.iter().rev().chain(game.stages.iter().rev()).find(|s| s.id == id)
}

/// mm's games table `layout.hazards` (common::rooms::Layout::hazards): what a game's stages do with hazards.
pub const HAZARDS_PER_STAGE: i32 = 0;
pub const HAZARDS_NONE: i32 = 1;

/// The mod of mm's table these functions read (`!game || isPPlus(game)` is none).
fn catalog_mod(game: GameRef<'_>) -> Option<&'static CatalogGame> {
    match game {
        GameRef::Id(id) if !game.is_empty() && !is_pplus(game) => games_catalog::game(id),
        _ => None,
    }
}

/// What a game's stages can do with hazards: P+'s per-stage switch, or none (REX, Raturdays and vBrawl: their stages
/// always play their hazards, seen in matches 2026-12-08). Its rulesets show only what works there; mm plays the rules
/// the same way.
pub fn game_hazards<'a>(game: impl Into<GameRef<'a>>) -> i32 {
    let hazards = catalog_mod(game.into()).and_then(|g| g.layout.as_ref()?.hazards.as_ref()?.first().copied());
    hazards.unwrap_or(HAZARDS_PER_STAGE)
}

/// Whether a game plays with auto L-cancel by default: its Ranked rules in mm's games table (Cobalt's are on, board
/// card 2026-12-09), for a new ruleset of it. Project+ and a game without them: off, as P+ default.
pub fn game_auto_l_cancel<'a>(game: impl Into<GameRef<'a>>) -> bool {
    let Some(g) = catalog_mod(game.into()) else {
        return false;
    };
    let mode = g.ruleset("ranked").or_else(|| g.ruleset("direct"));
    mode.and_then(|mode| mode.rules?.auto_l_cancel).unwrap_or(false)
}

/// `gameBuild.indexOf(":")` when it is above 0, with the folder before it.
fn folder_of(game_build: Option<&str>) -> Option<(&str, &str)> {
    let game_build = game_build?;
    let at = game_build.find(':').filter(|at| *at > 0)?;
    Some((&game_build[..at], &game_build[at + 1..]))
}

/// The game a recording names by its build (ppo-replays' replay_format `gameBuild`, "<folder>:<hash>"), by mm's id: Project+
/// for no build or P+'s folder; a listed build's id; for another release of a listed mod, the one game of its folder
/// (its stages most likely the same, for names; it plays only on its own release); else None (an unknown mod, or a
/// folder two games share: REX and Raturdays).
pub fn game_of_build(game_build: Option<&str>) -> Option<&'static str> {
    let Some((folder, code)) = folder_of(game_build) else {
        return Some(PPLUS_ONLINE_GAME);
    };
    if folder == "Project+" {
        return Some(PPLUS_ONLINE_GAME);
    }
    let games: Vec<&CatalogGame> = games_catalog::games().iter().skip(1).filter(|g| g.folder == folder).collect();
    if let Some(listed) = games.iter().find(|g| g.codes.as_ref().is_some_and(|codes| codes.iter().any(|c| c == code))) {
        return Some(&listed.id);
    }
    if games.len() == 1 {
        Some(&games[0].id)
    } else {
        None
    }
}

/// What [`game_of_recording`] gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecordingGame {
    pub id: Option<String>,
    pub name: Option<String>,
}

/// A recording's game, for the launcher to show: its id (game_of_build) and, when it is not Project+, its name: mm's
/// table's ("Cobalt 1.34"), else the build's folder on the card.
pub fn game_of_recording(game_build: Option<&str>) -> RecordingGame {
    let id = game_of_build(game_build);
    if id == Some(PPLUS_ONLINE_GAME) {
        return RecordingGame { id: id.map(str::to_owned), name: None };
    }
    let name = id.and_then(build_name).filter(|name| !name.is_empty());
    let name = name.or_else(|| folder_of(game_build).map(|(folder, _)| folder));
    RecordingGame { id: id.map(str::to_owned), name: name.map(str::to_owned) }
}

/// database/filters/types.ts GameFilter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GameFilter {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub pplus: bool,
    pub builds: Vec<String>,
    pub folders: Vec<String>,
}

/// The replay filter (database/filters/types.ts GameFilter) for these games (mm's ids): the recordings game_of_build
/// says are theirs.
pub fn game_filter_of<S: AsRef<str>>(games: &[S]) -> GameFilter {
    let wanted = |id: &str| games.iter().any(|game| game.as_ref() == id);
    let all = &games_catalog::games()[1..];
    let mods: Vec<&CatalogGame> = all.iter().filter(|g| wanted(&g.id)).collect();
    GameFilter {
        kind: "game",
        pplus: wanted(PPLUS_ONLINE_GAME),
        builds: mods.iter().flat_map(|g| g.codes.iter().flatten().map(move |code| format!("{}:{code}", g.folder))).collect(),
        // (another release of a mod whose folder is its own)
        folders: mods.iter().filter(|g| all.iter().filter(|o| o.folder == g.folder).count() == 1).map(|g| g.folder.clone()).collect(),
    }
}

/// A mod's casual list in mm's games table: its Unranked stages (Direct's and a room's random draws are the same list),
/// else its Direct ones, else its entry's starters and counterpicks; None for Project+ and a game without them.
pub fn game_casual_stages<'a>(game: impl Into<GameRef<'a>>) -> Option<Vec<u32>> {
    let game = game.into();
    if game.is_empty() || is_pplus(game) {
        return None;
    }
    let g = catalog_mod(game);
    let stages_of = |mode: &str| g.and_then(|g| g.ruleset(mode)?.stages);
    let list = stages_of("unranked").or_else(|| stages_of("direct")).unwrap_or_else(|| {
        let starters = g.and_then(|g| g.starters.clone()).unwrap_or_default();
        let counterpicks = g.and_then(|g| g.counterpicks.clone()).unwrap_or_default();
        [starters, counterpicks].concat()
    });
    if list.is_empty() {
        None
    } else {
        Some(list)
    }
}

/// What [`game_competitive_lists`] gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompetitiveLists {
    pub starters: Vec<u32>,
    pub counterpicks: Vec<u32>,
    pub hazard_stages: Vec<u32>,
}

/// A mod's competitive lists in mm's games table (its Ranked starters and counterpicks, and the stages whose hazards
/// its modes play the other way), for a new ruleset of it and the Rulesets page's first tiles, as Project+'s new
/// ruleset starts from its Ranked nine; None for Project+ (`rulesets` has P+'s) and for a game without them.
/// The entry's own `starters` / `counterpicks` are a room's default (its casual list), the lists when it has no
/// Ranked entry.
pub fn game_competitive_lists<'a>(game: impl Into<GameRef<'a>>) -> Option<CompetitiveLists> {
    let game = game.into();
    let g = catalog_mod(game)?;
    let starters = g.starters.as_ref().filter(|starters| !starters.is_empty())?;
    let modes = if game_hazards(game) == HAZARDS_PER_STAGE { g.mode_rulesets() } else { Vec::new() };
    let hazard_stages = modes
        .into_iter()
        .find_map(|mode| mode.rules?.hazard_stages.filter(|stages| !stages.is_empty()))
        .unwrap_or_default();
    if let Some(ranked) = g.ruleset("ranked") {
        if let (Some(ranked_starters), Some(stages)) = (ranked.starters, ranked.stages) {
            if !ranked_starters.is_empty() && !stages.is_empty() {
                return Some(CompetitiveLists {
                    counterpicks: stages.into_iter().filter(|id| !ranked_starters.contains(id)).collect(),
                    starters: ranked_starters,
                    hazard_stages,
                });
            }
        }
    }
    Some(CompetitiveLists { starters: starters.clone(), counterpicks: g.counterpicks.clone().unwrap_or_default(), hazard_stages })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::collections::HashSet;

    fn name(game: impl Into<GameRef<'static>>, id: u32) -> Option<&'static str> {
        game_stage_info(game, id).map(|s| s.name)
    }

    #[test]
    fn has_p_pluss_table_for_project_plus_and_for_no_game() {
        assert_eq!(game_stages("pplus"), PPLUS_STAGES);
        assert_eq!(game_stages(""), PPLUS_STAGES);
        assert_eq!(name(GameRef::Absent, 0x07), Some("Kongo Jungle"));
        // An unknown build's game (game_of_build: None) is no game's.
        assert_eq!(game_stages(GameRef::Unknown), []);
        assert_eq!(name(GameRef::Unknown, 0x07), None);
    }

    #[test]
    fn names_a_mods_stage_by_its_own_stage_select_not_p_pluss() {
        assert_eq!(name("cobalt-1.34", 0x07), Some("Dive to the Heart"));
        assert_eq!(name("cobalt-1.34", 0x4a), Some("Radical Highway"));
        // A release's own names: Cobalt 1.35 renamed two (0x52 is a new stage in Venom's slot).
        assert_eq!(name("cobalt-1.34", 0x52), Some("Venom"));
        assert_eq!(name("cobalt-1.35", 0x52), Some("Velvet Room"));
        assert_eq!(name("cobalt-1.35", 0x29), Some("Entrance"));
        assert_eq!(name("cobalt-1.35", 0x07), Some("Dive to the Heart"));
        // Off Cobalt 1.35's own stage select (Switch00.rss), still one of its stages (its other presets have it).
        assert_eq!(name("cobalt-1.35", 0x41), Some("Luigi Circuit"));
        assert!(!game_stages("cobalt-1.35").iter().any(|s| s.id == 0x41));
        assert!(game_known_stages("cobalt-1.35").iter().any(|s| s.id == 0x41));
        assert_eq!(name("rex-0.5", 0x07), Some("Fountain of Dreams"));
        assert_eq!(name("rex-0.5", 0x79), Some("Metal Cavern"));
        assert_eq!(name("rex-raturdays-1.2.0", 0x07), Some("Q*bert"));
        assert_eq!(name("vbrawl-v4", 0x09), Some("Pirate Ship"));
        assert_eq!(name("vbrawl-v4", 0x05), Some("Mushroomy Kingdom"));
    }

    #[test]
    fn has_every_stage_once_with_an_icon_each_in_each_games_table() {
        let sizes = [("cobalt-1.34", 61), ("cobalt-1.35", 60), ("rex-0.5", 111), ("rex-raturdays-1.2.0", 20), ("vbrawl-v4", 41)];
        for (game, size) in sizes {
            let list = game_stages(game);
            assert_eq!(list.len(), size, "{game}");
            assert_eq!(list.iter().map(|s| s.id).collect::<HashSet<_>>().len(), size, "{game}");
            assert_eq!(list.iter().map(|s| s.icon).collect::<HashSet<_>>().len(), size, "{game}");
            assert_eq!(list.iter().map(|s| s.name).collect::<HashSet<_>>().len(), size, "{game}");
        }
    }

    #[test]
    fn knows_every_stage_of_every_games_lists_in_mms_games_table() {
        for g in games_catalog::games() {
            let mut ids: Vec<u32> = [g.starters.clone().unwrap_or_default(), g.counterpicks.clone().unwrap_or_default()].concat();
            ids.extend(g.mode_rulesets().into_iter().flat_map(|mode| mode.stages.expect("a mode's stages")));
            for id in ids {
                assert!(game_stage_info(g.id.as_str(), id).is_some(), "{} {id:#x}", g.id);
            }
        }
    }

    #[test]
    fn has_cobalt_1_35s_own_stage_select_its_switch00_rss_27_and_33_in_cobalts_order() {
        let pages = game_stage_pages("cobalt-1.35").unwrap();
        assert_eq!(pages.iter().map(Vec::len).collect::<Vec<_>>(), [27, 33]);
        assert_eq!(name("cobalt-1.35", pages[0][0]), Some("Midair Stadium"));
        assert_eq!(name("cobalt-1.35", pages[1][0]), Some("Rumble Falls"));
        assert_eq!(name("cobalt-1.35", pages[1][32]), Some("Training Room"));
        assert_eq!(game_stage_pages("cobalt-1.34").unwrap().iter().map(Vec::len).collect::<Vec<_>>(), [21, 21, 19]);
    }

    #[test]
    fn takes_combo_modes_the_pit_off_its_stage_select_keeping_its_name_and_icon() {
        assert_eq!(game_hidden_stages("combo-1.2.1"), [0x45]);
        assert_eq!(game_hidden_stages("pplus"), [] as [u32; 0]);
        assert_eq!(game_hidden_stages("cobalt-1.35"), [] as [u32; 0]);
        assert!(!game_stages("combo-1.2.1").iter().any(|s| s.id == 0x45));
        let pages = game_stage_pages("combo-1.2.1").unwrap();
        assert_eq!(pages.iter().map(Vec::len).collect::<Vec<_>>(), [13, 14, 21]);
        assert!(!pages.concat().contains(&0x45));
        assert_eq!(name("combo-1.2.1", 0x45), Some("The Pit"));
        assert!(game_known_stages("combo-1.2.1").iter().any(|s| s.id == 0x45));
        // mm's games table has the same stage select.
        let catalog: Value = serde_json::from_str(include_str!("../../../../../server/config/games.json")).unwrap();
        let combo = catalog["games"].as_array().unwrap().iter().find(|g| g["id"] == "combo-1.2.1").unwrap();
        let mut stage_select: Vec<u64> = combo["stageSelect"].as_array().unwrap().iter().map(|id| id.as_u64().unwrap()).collect();
        let mut ours: Vec<u64> = pages.concat().into_iter().map(u64::from).collect();
        stage_select.sort_unstable();
        ours.sort_unstable();
        assert_eq!(stage_select, ours);
    }

    #[test]
    fn knows_no_stages_of_a_game_it_has_no_table_for() {
        assert!(!knows_game_stages("some-new-mod"));
        assert_eq!(game_stages("some-new-mod"), []);
        assert_eq!(game_stage_info("some-new-mod", 0x01), None);
    }

    #[test]
    fn finds_a_recordings_game_by_its_build() {
        assert_eq!(game_of_build(None), Some("pplus"));
        assert_eq!(game_of_build(Some("")), Some("pplus"));
        assert_eq!(game_of_build(Some("Project+:0123")), Some("pplus"));
        for g in &games_catalog::games()[1..] {
            for code in g.codes.iter().flatten() {
                assert_eq!(game_of_build(Some(&format!("{}:{code}", g.folder))), Some(g.id.as_str()));
            }
        }
        // Another release of a mod whose folder is its own: P+ Ex's.
        assert_eq!(game_of_build(Some("P+Ex:00000000000000000000000000000000")), Some("pex-1.8"));
        // Cobalt's folder has two releases in the table (1.34 retired): an unlisted one is neither.
        assert_eq!(game_of_build(Some("Cobalt:00000000000000000000000000000000")), None);
        // REX and Raturdays share rex_: an unlisted release of either is neither.
        assert_eq!(game_of_build(Some("rex_:00000000000000000000000000000000")), None);
        assert_eq!(game_of_build(Some("SomeMod:00000000000000000000000000000000")), None);
    }

    pub(crate) fn game_ref(v: &Value) -> GameRef<'_> {
        match v {
            Value::Null => GameRef::Unknown,
            Value::String(id) if id == "(undefined)" => GameRef::Absent,
            other => GameRef::Id(other.as_str().unwrap()),
        }
    }

    /// tests/golden/game_stages.json: every function of the file for every game of mm's table, no game, an unknown
    /// game and ids it has not.
    #[test]
    fn golden_game_stages() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/game_stages.json")).unwrap();
        let games = golden["games"].as_array().unwrap();
        for case in games {
            let game = game_ref(&case["game"]);
            let who = &case["game"];
            crate::assert_json_eq!(json!(game_stages(game)), case["gameStages"], "{who}");
            crate::assert_json_eq!(json!(game_known_stages(game)), case["gameKnownStages"], "{who}");
            crate::assert_json_eq!(json!(game_stage_pages(game)), case["gameStagePages"], "{who}");
            crate::assert_json_eq!(json!(game_hidden_stages(game)), case["gameHiddenStages"], "{who}");
            crate::assert_json_eq!(json!(knows_game_stages(game)), case["knowsGameStages"], "{who}");
            crate::assert_json_eq!(json!(is_pplus(game)), case["isPPlus"], "{who}");
            crate::assert_json_eq!(json!(game_hazards(game)), case["gameHazards"], "{who}");
            crate::assert_json_eq!(json!(game_auto_l_cancel(game)), case["gameAutoLCancel"], "{who}");
            crate::assert_json_eq!(json!(game_casual_stages(game)), case["gameCasualStages"], "{who}");
            crate::assert_json_eq!(json!(game_competitive_lists(game)), case["gameCompetitiveLists"], "{who}");
            // Every id from 0 to 255: the stage, or none.
            let infos: Vec<Option<&StageInfo>> = (0..256).map(|id| game_stage_info(game, id)).collect();
            let known: Vec<&StageInfo> = infos.iter().flatten().copied().collect();
            crate::assert_json_eq!(json!(known), case["gameStageInfo"], "{who}");
        }
        let builds = golden["builds"].as_array().unwrap();
        for case in builds {
            let build = case["gameBuild"].as_str();
            crate::assert_json_eq!(json!(game_of_build(build)), case["gameOfBuild"], "{case}");
            assert_eq!(serde_json::to_string(&game_of_recording(build)).unwrap(), case["gameOfRecording"].to_string(), "{case}");
        }
        let filters = golden["filters"].as_array().unwrap();
        for case in filters {
            let ids: Vec<&str> = case["games"].as_array().unwrap().iter().map(|id| id.as_str().unwrap()).collect();
            assert_eq!(serde_json::to_string(&game_filter_of(&ids)).unwrap(), case["gameFilterOf"].to_string(), "{case}");
        }
        crate::assert_json_eq!(json!([HAZARDS_PER_STAGE, HAZARDS_NONE]), golden["constants"][0]["hazards"]);
        assert!(games.len() >= 14 && builds.len() >= 40 && filters.len() >= 30, "{} {} {}", games.len(), builds.len(), filters.len());
    }
}
