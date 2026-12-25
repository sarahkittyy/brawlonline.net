import { catalogGames, tablesOf } from "./games_table";
import { buildName, PPLUS_ONLINE_GAME } from "./online_games";
import type { StageInfo } from "./stages";
import { PPLUS_STAGES } from "./stages";

/**
 * Each plugin game's stage select (docs/design/games-review.md sections 1 and 5): its stage ids (the `srStageKind`s
 * a replay, a spectated game and a ruleset of that game hold), their names and their icons in the build's own
 * `menu2/sc_selmap.pac`. A mod puts its own stages in P+'s numbers (Cobalt's 0x07 is Dive to the Heart, P+'s Kongo
 * Jungle), so a stage id means nothing without its game.
 *
 * Read off each build's card (2026-12-07, card 1298), in stage select order:
 * - Cobalt 1.34 (P+ v3.2's design): the netplay preset `pf/stage/switch/SwitchFF.rss` has P+'s 61 slots, ids and
 *   icons; the names are its `MenSelmapFrontStname.<icon>` images.
 * - REX 0.5 and REX Raturdays TE 1.2.0 (P+'s older design): `Source/Project+/StageTable.asm`'s TABLE_STAGES (each
 *   entry the stage id, then the icon) in TABLE_1..3's order; the names are the name images (the file's comments
 *   are off for some).
 * - vBrawl V4 (P+ v3.2's design over vanilla Brawl): its SwitchFF.rss (41 slots), the icon from the slot's cosmetic
 *   as P+'s stage select maps it (35-49 are icons 80-94, 61-64 are 95-98); the names are its name images, with
 *   "(Melee)" added to Melee's Yoshi's Island, which the game names like Brawl's.
 * - Project+ Ex 1.8: not read (no card here); P+'s own until it is.
 * - Combo Mode 1.2.1 (P+ v3.2's design over vanilla Brawl, 2026-12-12): its SwitchFF.rss, as COMBO says.
 * - Brawl Minus 5.1.5 (P+'s older design, 2026-12-24): its `StageTable.asm`, as MINUS says.
 */

/** [stage id, name, icon]. */
type StageRow = [number, string, number];

const COBALT: StageRow[] = [
  // Page 1
  [0x2a, "Midair Stadium", 51],
  [0x06, "Bowser's Castle", 6],
  [0x19, "Castle Siege", 21],
  [0x43, "Sky Sanctuary Zone", 83],
  [0x47, "Last Corridor", 87],
  [0x49, "Phendrana", 89],
  [0x1d, "Distant Planet", 23],
  [0x0d, "Yoshi's Island", 13],
  [0x1c, "Wario Land", 22],
  [0x1f, "Sectonia's Gem", 25],
  [0x02, "Final Destination", 2],
  [0x05, "Metal Cavern", 5],
  [0x2d, "Dream Land", 54],
  [0x0c, "Frigate Husk", 12],
  [0x09, "Temple of Time", 9],
  [0x23, "Green Hill Zone", 29],
  [0x21, "Smashville", 27],
  [0x01, "Battlefield", 1],
  [0x2e, "Pokémon Stadium 2", 59],
  [0x03, "Delfino's Secret", 3],
  [0x04, "Luigi's Mansion", 4],
  // Page 2
  [0x2f, "Peach's Castle", 55],
  [0x07, "Dive to the Heart", 7],
  [0x08, "Rumble Falls", 8],
  [0x33, "Twilight Castle", 10],
  [0x29, "Mementos", 50],
  [0x0e, "Halberd", 14],
  [0x32, "Planet Zebes", 58],
  [0x14, "Saffron City", 16],
  [0x15, "Kalos Pokémon League", 17],
  [0x30, "Hakurei Shrine", 56],
  [0x13, "Zoness", 15],
  [0x2c, "King of Fighters Stadium", 53],
  [0x20, "New Pork City", 26],
  [0x17, "Infinite Glacier", 19],
  [0x31, "Aeropolis", 57],
  [0x16, "Death Race", 18],
  [0x18, "Xenoblade Chronicles", 20],
  [0x1e, "Skyworld", 24],
  [0x22, "Shadow Moses Island", 28],
  [0x24, "Suzaku Castle", 30],
  [0x37, "Training Room", 60],
  // Page 3
  [0x45, "Planet's Core", 85],
  [0x41, "Luigi Circuit", 81],
  [0x4c, "High Entia Tomb", 92],
  [0x4f, "Old School Building", 95],
  [0x46, "Arena Ferox", 86],
  [0x2b, "Jungle Japes", 52],
  [0x4a, "Radical Highway", 90],
  [0x42, "Clock Town", 82],
  [0x51, "Pirate Ship", 97],
  [0x4d, "Lethal League", 93],
  [0x50, "Remix", 96],
  [0x48, "Bell Tower", 88],
  [0x0b, "Norfair Depths", 11],
  [0x52, "Venom", 98],
  [0x25, "Central Highway", 31],
  [0x4b, "Venus Lighthouse", 91],
  [0x40, "Dracula's Throne", 80],
  [0x44, "Dead Line", 84],
  [0x4e, "Subspace", 94],
];

const REX: StageRow[] = [
  // Page 1
  [0x0d, "Flower Garden", 13],
  [0x2a, "Yoshi's Story", 51],
  [0x86, "Woolly World", 122],
  [0x79, "Metal Cavern", 109],
  [0x40, "Doctor's Office", 32],
  [0x01, "Battlefield", 1],
  [0x77, "Golden Temple", 107],
  [0x29, "Temple of Time", 50],
  [0x33, "Skyloft", 10],
  [0x2e, "Pokémon Stadium 2", 59],
  [0x6c, "Kalos League", 93],
  [0x2d, "Dream Land", 54],
  [0x07, "Fountain of Dreams", 7],
  [0x69, "Great Cave Offensive", 90],
  [0x0b, "Ceres Space Colony", 11],
  [0x0c, "Frigate Husk", 12],
  [0x5e, "REX", 73],
  [0x13, "Lylat Cruise", 15],
  [0x21, "Smashville", 27],
  [0x19, "Castle Siege", 21],
  [0x1d, "Distant Planet", 23],
  [0x44, "Gaur Plains", 36],
  [0x22, "Shadow Moses Island", 28],
  [0x23, "Green Hill Zone", 29],
  [0x6a, "Crazy Gadget", 91],
  [0x4b, "Mementos", 43],
  [0x48, "Dr. Wily's Castle", 40],
  [0x02, "Final Destination", 2],
  [0x45, "Suzaku Castle", 37],
  [0x4a, "Dracula's Castle", 42],
  [0x41, "Midgar", 33],
  [0x4f, "Dive to the Heart", 47],
  [0x75, "High Charity", 105],
  [0x1c, "Wario Land", 22],
  [0x04, "Luigi's Mansion", 4],
  [0x03, "Delfino's Secret", 3],
  [0x6b, "Bowser's Castle", 92],
  // Page 2
  [0x06, "Mario Circuit", 6],
  [0x7b, "Dinosaur Land", 111],
  [0x53, "Mario Galaxy", 62],
  [0x2b, "Kongo Jungle", 52],
  [0x08, "Rumble Falls", 8],
  [0x24, "PictoChat", 30],
  [0x63, "WarioWare, Inc.", 78],
  [0x30, "Corneria", 56],
  [0x09, "Pirate Ship", 9],
  [0x74, "Great Bay", 104],
  [0x0e, "Halberd", 14],
  [0x15, "Spear Pillar", 17],
  [0x80, "Poké Floats", 116],
  [0x32, "Planet Zebes", 58],
  [0x16, "Port Town Aero Dive", 18],
  [0x31, "Big Blue", 57],
  [0x25, "Hanenbow", 31],
  [0x88, "Magicant", 124],
  [0x2c, "Onett", 53],
  [0x50, "Fourside", 48],
  [0x20, "New Pork City", 26],
  [0x46, "Arena Ferox", 38],
  [0x1e, "Skyworld", 24],
  [0x78, "Reset Bomb Forest", 108],
  [0x17, "Infinite Glacier", 19],
  [0x18, "Flat Zone 2", 20],
  [0x47, "Boxing Ring", 39],
  [0x42, "Wuhu Island", 34],
  [0x55, "Wii Fit Studio", 64],
  [0x87, "Windy Hill Zone", 123],
  [0x1f, "Pac-Maze", 25],
  [0x6e, "King of Fighters Stadium", 95],
  [0x72, "Mishima Dojo", 99],
  [0x5c, "Mushroom Kingdom U", 71],
  [0x05, "Mushroom Kingdom II", 5],
  [0x7a, "Rainbow Cruise", 110],
  [0x2f, "Princess Peach's Castle", 55],
  // Page 3
  [0x70, "Super Star Fox", 97],
  [0x6f, "Gyromite", 96],
  [0x7d, "Balloon Fight", 113],
  [0x71, "Stadium Arena", 98],
  [0x49, "Venus Lighthouse", 41],
  [0x14, "Midair Stadium", 16],
  [0x5d, "Ribbon Ring", 72],
  [0x61, "Living Room", 76],
  [0x51, "Emerald Coast", 49],
  [0x7f, "Eggmanland", 115],
  [0x65, "Planet Wisp", 86],
  [0x82, "Central Highway", 118],
  [0x4d, "Kamiki Village", 45],
  [0x67, "Deserted Island", 88],
  [0x54, "Daigo Temple", 63],
  [0x81, "Snag the Trophies", 117],
  [0x57, "Subspace", 66],
  [0x7e, "Dragon King", 114],
  [0x60, "Tetris", 75],
  [0x58, "Adventus", 67],
  [0x66, "High-Rise Building", 87],
  [0x4e, "Shibuya Terminal", 46],
  [0x52, "The Pit", 61],
  [0x43, "Battle Blast", 35],
  [0x59, "Hammer Express", 68],
  [0x5b, "Tower of Heaven", 70],
  [0x62, "Heavenly Host Elementary", 77],
  [0x37, "Training Room", 60],
  [0x56, "Spiral Mountain", 65],
  [0x73, "Minecraft World", 103],
  [0x4c, "Snowdin", 44],
  [0x8a, "Pridemoor Keep", 126],
  [0x68, "World Tournament", 89],
  [0x84, "Cookie Country", 120],
  [0x6d, "Sprout Tower", 94],
  [0x5a, "Minecart Madness", 69],
  [0x5f, "Battle Theater", 74],
];

const RATURDAYS: StageRow[] = [
  // Page 1
  [0x75, "High Charity", 105],
  [0x23, "Green Hill Zone", 29],
  [0x72, "Ratura", 99],
  [0x76, "Fancy Ruins", 106],
  [0x4f, "Dive to the Heart", 47],
  [0x0c, "Lumine Hall", 12],
  [0x5e, "REX", 73],
  [0x01, "Battlefield", 1],
  [0x2e, "Pokémon Stadium 2", 59],
  [0x4d, "Malt Shop", 45],
  // Page 2
  [0x79, "Metal Cavern", 109],
  [0x2a, "Yoshi's Story", 51],
  [0x2d, "Dream Land", 54],
  [0x07, "Q*bert", 7],
  [0x77, "Golden Temple", 107],
  [0x80, "Rocket Balloon", 116],
  [0x02, "No Destination", 2],
  [0x1f, "Brinstar", 25],
  [0x68, "Rival Arena", 89],
  [0x59, "Hammer Express", 68],
];

const VBRAWL: StageRow[] = [
  // Page 1
  [0x21, "Smashville", 27],
  [0x01, "Battlefield", 1],
  [0x02, "Final Destination", 2],
  [0x0d, "Yoshi's Island", 13],
  [0x13, "Lylat Cruise", 15],
  [0x2e, "Pokémon Stadium", 59],
  [0x03, "Delfino Plaza", 3],
  [0x0c, "Frigate Orpheon", 12],
  [0x19, "Castle Siege", 21],
  [0x0e, "Halberd", 14],
  [0x14, "Pokémon Stadium 2", 16],
  [0x2f, "Rainbow Cruise", 55],
  [0x04, "Luigi's Mansion", 4],
  [0x31, "Big Blue", 57],
  [0x09, "Pirate Ship", 9],
  // Page 2
  [0x05, "Mushroomy Kingdom", 5],
  [0x06, "Mario Circuit", 6],
  [0x08, "Rumble Falls", 8],
  [0x33, "Bridge of Eldin", 10],
  [0x0b, "Norfair", 11],
  [0x15, "Spear Pillar", 17],
  [0x16, "Port Town Aero Dive", 18],
  [0x1c, "WarioWare, Inc.", 22],
  [0x1d, "Distant Planet", 23],
  [0x20, "New Pork City", 26],
  [0x17, "Summit", 19],
  [0x1e, "Skyworld", 24],
  [0x07, "75 m", 7],
  [0x1f, "Mario Bros.", 25],
  [0x18, "Flat Zone 2", 20],
  [0x24, "PictoChat", 30],
  [0x25, "Hanenbow", 31],
  [0x22, "Shadow Moses Island", 28],
  [0x23, "Green Hill Zone", 29],
  // Page 3
  [0x29, "Temple", 50],
  [0x2a, "Yoshi's Island (Melee)", 51],
  [0x2b, "Jungle Japes", 52],
  [0x2c, "Onett", 53],
  [0x30, "Corneria", 56],
  [0x2d, "Green Greens", 54],
  [0x32, "Brinstar", 58],
];

/**
 * Brawl Minus 5.1.5 (P+'s older design with Project M's striking, 2026-12-24): its `Source/Project+/StageTable.asm`,
 * each stage once (its pages name Lavender Town twice, and King of the Hill's slot also under Lavaville's icon). Left out:
 * Princess Peach's Castle 0x5D, whose stage list `stageslot/5D.asl` is not on the card. No page sizes: its pages have empty
 * places, and its random switch goes by slot, not by a place on a page.
 */
const MINUS: StageRow[] = [
  // Page 1
  [0x29, "Temple", 50],
  [0x19, "Castle Siege", 21],
  [0x32, "Brinstar", 58],
  [0x07, "75 m", 7],
  [0x03, "Delfino Plaza", 3],
  [0x0c, "Frigate Orpheon", 12],
  [0x0b, "Norfair", 11],
  [0x08, "Rumble Falls", 8],
  [0x04, "Luigi's Mansion", 4],
  [0x53, "Peach's Castle 64", 62],
  [0x1e, "Skyworld", 24],
  [0x0d, "Yoshi's Island", 13],
  [0x4f, "Hyrule Castle 64", 47],
  [0x20, "New Pork City", 26],
  [0x50, "Another Dimension", 48],
  [0x2d, "Dream Land 64", 54],
  [0x2a, "Yoshi's Story", 51],
  [0x13, "Lylat Cruise", 15],
  [0x2e, "Pokémon Stadium", 59],
  [0x15, "Spear Pillar", 17],
  [0x1c, "WarioWare, Inc.", 22],
  [0x21, "Smashville", 27],
  [0x23, "Green Hill Zone", 29],
  [0x62, "Fountain of Dreams", 77],
  [0x01, "Battlefield", 1],
  [0x02, "Final Destination", 2],
  [0x61, "Brawl Minus Arena", 76],
  // Page 2
  [0x48, "Venus Lighthouse", 40],
  [0x1f, "Mario Bros.", 25],
  [0x2c, "Onett", 53],
  [0x4b, "Mushroom Kingdom", 43],
  [0x30, "Corneria", 56],
  [0x16, "Port Town Aero Dive", 18],
  [0x2f, "Rainbow Cruise", 55],
  [0x4c, "Kongo Jungle 64", 44],
  [0x31, "Big Blue", 57],
  [0x49, "Trophy Room", 41],
  [0x05, "Mushroomy Kingdom", 5],
  [0x1d, "Distant Planet", 23],
  [0x0e, "Halberd", 14],
  [0x51, "Meta-Crystal 64", 49],
  [0x56, "Yoshi's Island (Melee)", 65],
  [0x18, "Lavender Town", 20],
  [0x63, "Gyromite", 74],
  [0x09, "Pirate Ship", 9],
  [0x33, "Bridge of Eldin", 10],
  [0x06, "Mario Circuit", 6],
  [0x22, "Shadow Moses Island", 28],
  [0x17, "Summit", 19],
  [0x57, "Flat Zone 2", 66],
  [0x25, "Hanenbow", 31],
  [0x24, "PictoChat", 30],
  [0x2b, "Jungle Japes", 52],
  [0x14, "Pokémon Stadium 2", 16],
  // Page 3
  [0x37, "Training Room", 60],
  [0x42, "Green Greens", 63],
  [0x43, "King of the Hill", 64],
  [0x44, "Hammer Express", 61],
  [0x45, "Subspace", 68],
  [0x47, "Fawful's Lair", 67],
];

/**
 * Combo Mode 1.2.1 (P+ v3.2's design over vanilla Brawl, 2026-12-12): its SwitchFF.rss (49 slots on pages of 14, 14
 * and 21; Switch00..02 have the same pages), the icon its slot's cosmetic (the card's sc_selmap.pac names its icons by
 * cosmetic, 32 and 35-41 for its own stages); the names are its name images. Two are "GREEN HILL ZONE" there: 0x43 is
 * P+'s (GreenHillZone_PPlus.param), named "(P+)" here as Melee's Yoshi's Island is "(Melee)" on vBrawl's.
 */
const COMBO: StageRow[] = [
  // Page 1
  [0x01, "Battlefield", 1],
  [0x02, "Final Destination (Melee)", 2],
  [0x14, "Pokémon Stadium 3", 16],
  [0x21, "Smashville", 27],
  [0x0d, "Yoshi's Island", 13],
  [0x40, "Snowman's Land", 35],
  [0x41, "Wario Land", 36],
  [0x43, "Green Hill Zone (P+)", 38],
  [0x03, "Delfino Plaza", 3],
  [0x42, "Frigate Husk", 37],
  [0x44, "Metal Cavern", 39],
  [0x45, "The Pit", 40],
  [0x46, "Edo Town", 41],
  [0x47, "Bugaria Outskirts", 32],
  // Page 2
  [0x33, "Bridge of Eldin", 10],
  [0x0b, "Norfair", 11],
  [0x0c, "Frigate Orpheon", 12],
  [0x0e, "Halberd", 14],
  [0x13, "Lylat Cruise", 15],
  [0x19, "Castle Siege", 21],
  [0x1c, "WarioWare, Inc.", 22],
  [0x1e, "Skyworld", 24],
  [0x24, "PictoChat", 30],
  [0x2a, "Yoshi's Story", 51],
  [0x2b, "Jungle Japes", 52],
  [0x30, "Corneria", 56],
  [0x2d, "Green Greens", 54],
  [0x2e, "Pokémon Stadium", 59],
  // Page 3
  [0x04, "Luigi's Mansion", 4],
  [0x05, "Mushroomy Kingdom", 5],
  [0x06, "Mario Circuit", 6],
  [0x08, "Rumble Falls", 8],
  [0x09, "Pirate Ship", 9],
  [0x15, "Spear Pillar", 17],
  [0x16, "Port Town Aero Dive", 18],
  [0x1d, "Distant Planet", 23],
  [0x20, "New Pork City", 26],
  [0x17, "Summit", 19],
  [0x07, "75 m", 7],
  [0x1f, "Mario Bros.", 25],
  [0x18, "Flat Zone 2", 20],
  [0x25, "Hanenbow", 31],
  [0x22, "Shadow Moses Island", 28],
  [0x23, "Green Hill Zone", 29],
  [0x29, "Temple", 50],
  [0x2c, "Onett", 53],
  [0x2f, "Rainbow Cruise", 55],
  [0x31, "Big Blue", 57],
  [0x32, "Brinstar", 58],
];

const rows = (list: StageRow[]): readonly StageInfo[] => list.map(([id, name, icon]) => ({ id, name, icon }));

/**
 * Stages a game's card has on its stage select that are not played online, by mm's id: our copy of the card takes them
 * off its stage select's pages (dolphin_mods' netplay_stages.rs), so they can be neither seen nor picked in the netplay boot
 * (online, and offline play there), mm's games table leaves them out of `stageSelect` (no ruleset of it may name
 * them), and the Rulesets page doesn't offer them. Combo Mode's The Pit 0x45, a smaller Final Destination (the user's,
 * 2026-12-13): its first page shows 13, which Combo's stage select lays out as rows of 3, 4, 4 and 2 (its
 * MenSelmapPos_TopN CHR0). Names and icons are kept (OFF_SELECT) for a recording from before.
 */
const HIDDEN: Record<string, readonly number[]> = {
  "combo-1.2.1": [0x45],
};
const shown = (game: string, list: StageRow[]) => list.filter(([id]) => !HIDDEN[game]?.includes(id));
const hidden = (game: string, list: StageRow[]) => list.filter(([id]) => HIDDEN[game]?.includes(id));

/** The stages our copy of a game's card takes off its stage select's pages (HIDDEN); none for most games. */
export function gameHiddenStages(game: GameRef): readonly number[] {
  const key = tableOf(game);
  return (key && HIDDEN[key]) || [];
}

/**
 * Cobalt 1.35 (2026-12-08): 1.34's stages with two renamed in their name images: 0x29 Mementos is "Entrance" (new
 * icon, the same stage files), and 0x52 Venom is "Velvet Room" (a new stage in that slot: stageslot/52.asl names
 * Velvet where it named Venom and Venom_R).
 */
const COBALT_1_35_NAMED = new Map(
  COBALT.map(([id, name, icon]): [number, StageRow] => {
    if (id === 0x29) {
      return [id, [id, "Entrance", icon]];
    }
    return [id, id === 0x52 ? [id, "Velvet Room", icon] : [id, name, icon]];
  }),
);

/**
 * Cobalt 1.35's stage select is its own default preset, `pf/stage/switch/Switch00.rss` (bug report #606, 2026-12-11):
 * two pages of 27 and 33, the order Cobalt's offline boot shows. Its netplay preset SwitchFF.rss is P+'s file (P+'s
 * three pages in P+'s order), so our card writes Switch00's into it (dolphin_mods' netplay_stages.rs) and the online stage select
 * and offline play in the netplay boot show Cobalt's own. Same slot table, so the same stages but 0x41 Luigi Circuit,
 * which is on Cobalt's other presets only (Switch02..06): kept for names and icons (COBALT_1_35_OFF), not on the pages.
 */
const COBALT_1_35_PAGES: readonly (readonly number[])[] = [
  [
    0x2a, 0x19, 0x47, 0x49, 0x13, 0x15, 0x46, 0x04, 0x18, 0x07, 0x17, 0x52, 0x23, 0x02, 0x0c, 0x1e, 0x4c, 0x40, 0x29,
    0x25, 0x09, 0x21, 0x01, 0x2e, 0x4a, 0x1f, 0x33,
  ],
  [
    0x08, 0x0e, 0x32, 0x14, 0x05, 0x03, 0x1d, 0x2c, 0x20, 0x31, 0x16, 0x22, 0x2d, 0x06, 0x1c, 0x4f, 0x2b, 0x45, 0x44,
    0x42, 0x51, 0x50, 0x4d, 0x48, 0x0b, 0x4b, 0x4e, 0x2f, 0x43, 0x0d, 0x30, 0x24, 0x37,
  ],
];
const COBALT_1_35: StageRow[] = COBALT_1_35_PAGES.flat().map((id) => COBALT_1_35_NAMED.get(id)!);
const COBALT_1_35_OFF: StageRow[] = [...COBALT_1_35_NAMED.values()].filter(
  ([id]) => !COBALT_1_35_PAGES.some((page) => page.includes(id)),
);

/** The games whose stage select is known, by mm's id (server/config/games.json). */
const TABLES: Record<string, readonly StageInfo[]> = {
  [PPLUS_ONLINE_GAME]: PPLUS_STAGES,
  "pex-1.8": PPLUS_STAGES,
  "cobalt-1.34": rows(COBALT),
  // (Cobalt 1.35.2 and later releases that kept them: `tables` in mm's table)
  "cobalt-1.35": rows(COBALT_1_35),
  "rex-0.5": rows(REX),
  "rex-raturdays-1.2.0": rows(RATURDAYS),
  // R+ (2026-12-10): Raturdays renamed, its stage table and SwitchFF.rss unchanged.
  rplus: rows(RATURDAYS),
  "vbrawl-v4": rows(VBRAWL),
  "combo-1.2.1": rows(shown("combo-1.2.1", COMBO)),
  "minus-5.1.5": rows(MINUS),
};

/**
 * How many stages each page of a mod's stage select has, in TABLES' order (the "Page" comments above): a page's
 * position n is its n-th stage on the stage select and the n-th bit of its random switch. Cobalt 1.34's and vBrawl's
 * match their SwitchFF.rss page tables (checked 2026-12-09), Cobalt 1.35's its Switch00.rss (2026-12-11); REX's and
 * Raturdays' are their StageTable.asm TABLE_1..3.
 */
const PAGE_SIZES: Record<string, readonly number[]> = {
  "cobalt-1.34": [21, 21, 19],
  "cobalt-1.35": COBALT_1_35_PAGES.map((page) => page.length),
  "rex-0.5": [37, 37, 37],
  "rex-raturdays-1.2.0": [10, 10],
  rplus: [10, 10],
  "vbrawl-v4": [15, 19, 7],
  // The card's pages are 14, 14 and 21; The Pit (HIDDEN) is off our copy's first.
  "combo-1.2.1": [13, 14, 21],
};

/** A game's stages that are not on its stage select's pages: names and icons only (a recording, a ruleset). */
const OFF_SELECT: Record<string, readonly StageInfo[]> = {
  "cobalt-1.35": rows(COBALT_1_35_OFF),
  "combo-1.2.1": rows(hidden("combo-1.2.1", COMBO)),
};

const BY_ID = new Map(
  Object.entries(TABLES).map(([game, list]) => [
    game,
    new Map([...list, ...(OFF_SELECT[game] ?? [])].map((s) => [s.id, s])),
  ]),
);

/**
 * A mod's stage select page by page (its stage ids) as our copy of its card has it (without its hidden stages); null for
 * Project+ and a game whose pages are not known.
 */
export function gameStagePages(game: GameRef): number[][] | null {
  const key = tableOf(game);
  const sizes = key ? PAGE_SIZES[key] : undefined;
  if (!key || !sizes) {
    return null;
  }
  const ids = TABLES[key].map((s) => s.id);
  let at = 0;
  return sizes.map((n) => ids.slice(at, (at += n)));
}

/**
 * A game, as these take it: mm's id; undefined or "" for Project+ (a stream or ruleset from before games, which has
 * no `game`); null for a game the launcher doesn't know (gameOfBuild's unknown build), which has no stages here.
 */
export type GameRef = string | null | undefined;

// (a release that takes another's tables: its entry's `tables` in mm's table)
const tableOf = (game: GameRef) => (game === null ? undefined : game ? tablesOf(game) : PPLUS_ONLINE_GAME);

/** A game's stages in its stage select's order; none for a game whose stage select is not known. */
export function gameStages(game: GameRef): readonly StageInfo[] {
  const key = tableOf(game);
  return (key && TABLES[key]) || [];
}

/** Every stage the launcher knows of a game (gameStages and those off its stage select's pages), for their icons. */
export function gameKnownStages(game: GameRef): readonly StageInfo[] {
  const key = tableOf(game);
  return key ? [...gameStages(game), ...(OFF_SELECT[key] ?? [])] : [];
}

/** Whether the launcher knows the game's stages (names and icons). */
export function knowsGameStages(game: GameRef): boolean {
  const key = tableOf(game);
  return key != null && key in TABLES;
}

/** Whether it is Project+ (mm's id, none or ""). */
export function isPPlus(game: GameRef): boolean {
  return tableOf(game) === PPLUS_ONLINE_GAME;
}

/** A stage of a game, or undefined for a stage or a game the launcher doesn't know. */
export function gameStageInfo(game: GameRef, id: number): StageInfo | undefined {
  const key = tableOf(game);
  return key ? BY_ID.get(key)?.get(id) : undefined;
}

type CatalogGame = {
  id: string;
  folder: string;
  codes?: string[];
  starters?: number[];
  counterpicks?: number[];
  rulesets?: Record<
    string,
    { stages?: number[]; starters?: number[]; rules?: { hazardStages?: number[]; autoLCancel?: boolean } }
  >;
  layout?: { hazards?: number[] };
};

/** mm's games table `layout.hazards` (common::rooms::Layout::hazards): what a game's stages do with hazards. */
export const HAZARDS_PER_STAGE = 0;
export const HAZARDS_NONE = 1;

/**
 * What a game's stages can do with hazards: P+'s per-stage switch, or none (REX, Raturdays and vBrawl: their stages
 * always play their hazards, seen in matches 2026-12-08). Its rulesets show only what works there; mm plays the rules
 * the same way.
 */
export function gameHazards(game: GameRef): number {
  if (!game || isPPlus(game)) {
    return HAZARDS_PER_STAGE;
  }
  const g = catalogGames<CatalogGame>().find((x) => x.id === game);
  return g?.layout?.hazards?.[0] ?? HAZARDS_PER_STAGE;
}

/**
 * Whether a game plays with auto L-cancel by default: its Ranked rules in mm's games table (Cobalt's are on, board
 * card 2026-12-09), for a new ruleset of it. Project+ and a game without them: off, as P+ default.
 */
export function gameAutoLCancel(game: GameRef): boolean {
  if (!game || isPPlus(game)) {
    return false;
  }
  const g = catalogGames<CatalogGame>().find((x) => x.id === game);
  return (g?.rulesets?.ranked ?? g?.rulesets?.direct)?.rules?.autoLCancel ?? false;
}

/**
 * The game a recording names by its build (the replays crate's replay_format.rs `gameBuild`, "<folder>:<hash>"), by mm's id: Project+
 * for no build or P+'s folder; a listed build's id; for another release of a listed mod, the one game of its folder
 * (its stages most likely the same, for names; it plays only on its own release); else null (an unknown mod, or a
 * folder two games share: REX and Raturdays).
 */
export function gameOfBuild(gameBuild: string | null | undefined): string | null {
  const at = gameBuild?.indexOf(":") ?? -1;
  if (!gameBuild || at <= 0) {
    return PPLUS_ONLINE_GAME;
  }
  const folder = gameBuild.slice(0, at);
  if (folder === "Project+") {
    return PPLUS_ONLINE_GAME;
  }
  const code = gameBuild.slice(at + 1);
  const games = catalogGames<CatalogGame>()
    .slice(1)
    .filter((g) => g.folder === folder);
  const listed = games.find((g) => g.codes?.includes(code));
  if (listed) {
    return listed.id;
  }
  return games.length === 1 ? games[0].id : null;
}

/**
 * A recording's game, for the launcher to show: its id (gameOfBuild) and, when it is not Project+, its name: mm's
 * table's ("Cobalt 1.34"), else the build's folder on the card.
 */
export function gameOfRecording(gameBuild: string | null | undefined): { id: string | null; name: string | null } {
  const id = gameOfBuild(gameBuild);
  if (id === PPLUS_ONLINE_GAME) {
    return { id, name: null };
  }
  return { id, name: (id && buildName(id)) || gameBuild!.slice(0, gameBuild!.indexOf(":")) };
}

/**
 * The replay filter (database/filters/types.ts GameFilter) for these games (mm's ids): the recordings gameOfBuild says
 * are theirs.
 */
export function gameFilterOf(games: readonly string[]): {
  type: "game";
  pplus: boolean;
  builds: string[];
  folders: string[];
} {
  const all = catalogGames<CatalogGame>().slice(1);
  const mods = all.filter((g) => games.includes(g.id));
  return {
    type: "game",
    pplus: games.includes(PPLUS_ONLINE_GAME),
    builds: mods.flatMap((g) => (g.codes ?? []).map((code) => `${g.folder}:${code}`)),
    // (another release of a mod whose folder is its own)
    folders: mods.filter((g) => all.filter((o) => o.folder === g.folder).length === 1).map((g) => g.folder),
  };
}

/**
 * A mod's casual list in mm's games table: its Unranked stages (Direct's and a room's random draws are the same list),
 * else its Direct ones, else its entry's starters and counterpicks; null for Project+ and a game without them.
 */
export function gameCasualStages(game: GameRef): number[] | null {
  if (!game || isPPlus(game)) {
    return null;
  }
  const g = catalogGames<CatalogGame>().find((x) => x.id === game);
  const list = g?.rulesets?.unranked?.stages ??
    g?.rulesets?.direct?.stages ?? [...(g?.starters ?? []), ...(g?.counterpicks ?? [])];
  return list.length ? [...list] : null;
}

/**
 * A mod's competitive lists in mm's games table (its Ranked starters and counterpicks, and the stages whose hazards
 * its modes play the other way), for a new ruleset of it and the Rulesets page's first tiles, as Project+'s new
 * ruleset starts from its Ranked nine; null for Project+ (common/rulesets.ts has P+'s) and for a game without them.
 * The entry's own `starters` / `counterpicks` are a room's default (its casual list), the lists when it has no
 * Ranked entry.
 */
export function gameCompetitiveLists(
  game: GameRef,
): { starters: number[]; counterpicks: number[]; hazardStages: number[] } | null {
  if (!game || isPPlus(game)) {
    return null;
  }
  const g = catalogGames<CatalogGame>().find((x) => x.id === game);
  if (!g?.starters?.length) {
    return null;
  }
  const modes = gameHazards(game) === HAZARDS_PER_STAGE ? Object.values(g.rulesets ?? {}) : [];
  const ranked = g.rulesets?.ranked;
  if (ranked?.starters?.length && ranked.stages?.length) {
    return {
      starters: [...ranked.starters],
      counterpicks: ranked.stages.filter((id) => !ranked.starters!.includes(id)),
      hazardStages: [...(modes.find((m) => m.rules?.hazardStages?.length)?.rules?.hazardStages ?? [])],
    };
  }
  return {
    starters: [...g.starters],
    counterpicks: [...(g.counterpicks ?? [])],
    hazardStages: [...(modes.find((m) => m.rules?.hazardStages?.length)?.rules?.hazardStages ?? [])],
  };
}
