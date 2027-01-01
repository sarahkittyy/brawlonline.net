//! Our characters and stages as the platforms name them, for a game reported to one
//! (`docs/design/tournaments.md` §7: "each adapter has its own table from our ids, and a game it
//! cannot name is reported without the detail").
//!
//! Ours: a character is Brawl's `gmCharacterKind` (as the set's room and the replays carry it,
//! the launcher's `characterStockKeys`); a stage is P+'s stage id (a ruleset's, the launcher's
//! `common/stages.ts`).

/// Our characters: (`gmCharacterKind`, the launcher's stock icon key, start.gg's id in Project+).
/// start.gg's ids: `videogame(id: 33602) { characters { id name } }`, read 2026-11-19 (44 of
/// them: ours, "Sheik/Zelda" and "Random Character").
const CHARACTERS: &[(u8, &str, u32)] = &[
    (0x00, "mario", 1583),
    (0x01, "donkey_kong", 1588),
    (0x02, "link", 1590),
    (0x03, "samus", 1595),
    (0x04, "zero_suit_samus", 1596),
    (0x05, "yoshi", 1587),
    (0x06, "kirby", 1597),
    (0x07, "fox", 1600),
    (0x08, "pikachu", 1603),
    (0x09, "luigi", 1584),
    (0x0a, "captain_falcon", 1610),
    (0x0b, "ness", 1611),
    (0x0c, "bowser", 1586),
    (0x0d, "peach", 1585),
    (0x0e, "zelda", 1591),
    (0x0f, "sheik", 1592),
    (0x10, "ice_climbers", 1613),
    (0x11, "ice_climbers", 1613),
    (0x13, "marth", 1614),
    (0x14, "mr_game_and_watch", 1617),
    (0x15, "falco", 1601),
    (0x16, "ganondorf", 1593),
    (0x17, "wario", 1619),
    (0x18, "meta_knight", 1598),
    (0x19, "pit", 1618),
    (0x1a, "olimar", 1620),
    (0x1b, "lucas", 1612),
    (0x1c, "diddy_kong", 1589),
    (0x1e, "charizard", 1608),
    (0x20, "squirtle", 1606),
    (0x22, "ivysaur", 1607),
    (0x23, "king_dedede", 1599),
    (0x24, "lucario", 1609),
    (0x25, "ike", 1616),
    (0x26, "rob", 1621),
    (0x27, "jigglypuff", 1604),
    (0x28, "toon_link", 1594),
    (0x29, "wolf", 1602),
    (0x2a, "snake", 1622),
    (0x2b, "sonic", 1623),
    (0x32, "roy", 1615),
    (0x33, "mewtwo", 1605),
    (0x35, "knuckles", 1627),
];

/// P+'s stages that start.gg's Project+ has: (P+ stage id, start.gg's id), by name, read
/// 2026-11-19 (`videogame(id: 33602) { stages { id name } }`: 57). Not there: Temple of Time,
/// Ceres Space Colony, Rainbow Cruise, Minecart Madness, Poké Floats, Venom.
const STARTGG_STAGES: &[(u16, u32)] = &[
    (0x01, 418), // Battlefield
    (0x31, 419), // Big Blue
    (0x19, 421), // Castle Siege
    (0x30, 422), // Corneria
    (0x25, 423), // Hanenbow
    (0x2d, 424), // Dream Land ("Dreamland HD")
    (0x1d, 425), // Distant Planet
    (0x02, 426), // Final Destination
    (0x18, 427), // Flat Zone 2
    (0x1f, 428), // Fountain of Dreams
    (0x20, 429), // Fourside
    (0x0c, 430), // Frigate Husk ("Frigate Orpheon")
    (0x23, 431), // Green Hill Zone
    (0x0e, 432), // Halberd
    (0x33, 433), // Hyrule Castle ("Hyrule Castle HD")
    (0x07, 434), // Kongo Jungle
    (0x2f, 435), // Peach's Castle ("Peach's Castle HD")
    (0x13, 436), // Lylat Cruise
    (0x05, 437), // Metal Cavern ("Metal Cavern HD")
    (0x0b, 438), // Norfair
    (0x2c, 439), // Onett
    (0x24, 440), // PictoChat
    (0x51, 441), // Pirate Ship
    (0x2e, 442), // Pokémon Stadium 2
    (0x08, 443), // Rumble Falls
    (0x14, 444), // Saffron City ("Saffron City HD")
    (0x22, 445), // Shadow Moses Island
    (0x1e, 446), // Skyworld
    (0x21, 447), // Smashville
    (0x17, 448), // Infinite Glacier
    (0x29, 449), // Hyrule Temple ("Temple")
    (0x37, 450), // Training Room
    (0x1c, 451), // Wario Land
    (0x0d, 452), // Yoshi's Island
    (0x2a, 453), // Yoshi's Story
    (0x16, 454), // Port Town Aero Dive
    (0x04, 455), // Luigi's Mansion
    (0x03, 456), // Delfino's Secret
    (0x2b, 457), // Jungle Japes
    (0x15, 458), // Spear Pillar
    (0x06, 459), // Bowser's Castle
    (0x48, 462), // Bell Tower
    (0x42, 463), // Clock Town
    (0x4a, 464), // Cookie Country
    (0x44, 465), // Dead Line
    (0x45, 466), // Dinosaur Land
    (0x40, 467), // Dracula's Castle
    (0x47, 468), // Golden Temple
    (0x41, 469), // Mario Circuit
    (0x4c, 471), // Mushroom Kingdom
    (0x43, 473), // Sky Sanctuary Zone
    (0x4e, 474), // Subspace
    (0x4b, 475), // Venus Lighthouse
    (0x4d, 476), // WarioWare
];

/// start.gg's id of one of our characters.
pub fn startgg_character(kind: u8) -> Option<u32> {
    CHARACTERS.iter().find(|(k, _, _)| *k == kind).map(|(_, _, id)| *id)
}

/// start.gg's id of one of P+'s stages.
pub fn startgg_stage(stage: u16) -> Option<u32> {
    STARTGG_STAGES.iter().find(|(s, _)| *s == stage).map(|(_, id)| *id)
}

/// parry.gg's name of one of our characters ([`super::parry::character_slug`]).
pub fn parry_character(kind: u8) -> Option<String> {
    let key = CHARACTERS.iter().find(|(k, _, _)| *k == kind).map(|(_, key, _)| *key)?;
    super::parry::character_slug(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_character_of_ours_is_named_on_both() {
        for (kind, key, _) in CHARACTERS {
            assert!(common::profile::character_name(key).is_some(), "{key}");
            assert!(startgg_character(*kind).is_some(), "{key}");
            assert!(parry_character(*kind).is_some(), "{key}");
        }
        // Every main a profile can have but Random is a character of a game.
        for (key, _) in common::profile::CHARACTERS.iter().filter(|(key, _)| *key != "random") {
            assert!(CHARACTERS.iter().any(|(_, k, _)| k == key), "{key}");
        }
        assert_eq!(startgg_character(0x28), Some(1594));
        assert_eq!(parry_character(0x26).as_deref(), Some("r-o-b"));
        assert_eq!(startgg_character(0x2c), None, "Giga Bowser");
        assert_eq!((startgg_stage(0x01), startgg_stage(0x21), startgg_stage(0x52)), (Some(418), Some(447), None));
        let mut ids: Vec<u32> = STARTGG_STAGES.iter().map(|(_, id)| *id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), STARTGG_STAGES.len(), "one start.gg stage each");
    }
}
