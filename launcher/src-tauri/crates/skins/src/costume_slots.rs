//! Project+'s costume files (docs/design/skins.md §2): which file each CSS costume of a fighter loads.
//!
//! A costume is `pf/fighter/<folder>/Fit<Name><NN>.pac`. Masquerade's lists
//! (`pf/info/costumeslots/<cosmetic id>.masq`, 102 bytes, read into RAM at boot) give each CSS slot its
//! file: pairs of (team colour, file number), the first slot first, up to the pair whose colour is
//! 0x0C. File numbers are written in decimal ("FitMario15.pac" for 0x0F). Game & Watch has one model
//! file per range of numbers (P+'s LoadFlags.asm), his colours being in the file's animations.

/// gmCharacterKind, Masquerade's cosmetic id, fighter folder, file name. P+'s playable fighters, in kind order.
const FIGHTERS: [(u8, u8, &str, &str); 42] = [
    (0x00, 0, "mario", "Mario"),
    (0x01, 1, "donkey", "Donkey"),
    (0x02, 2, "link", "Link"),
    (0x03, 3, "samus", "Samus"),
    (0x04, 4, "szerosuit", "SZerosuit"),
    (0x05, 5, "yoshi", "Yoshi"),
    (0x06, 6, "kirby", "Kirby"),
    (0x07, 7, "fox", "Fox"),
    (0x08, 8, "pikachu", "Pikachu"),
    (0x09, 9, "luigi", "Luigi"),
    (0x0a, 10, "captain", "Captain"),
    (0x0b, 11, "ness", "Ness"),
    (0x0c, 12, "koopa", "Koopa"),
    (0x0d, 13, "peach", "Peach"),
    (0x0e, 14, "zelda", "Zelda"),
    (0x0f, 15, "sheik", "Sheik"),
    (0x10, 16, "popo", "Popo"),
    (0x13, 17, "marth", "Marth"),
    (0x14, 18, "gamewatch", "GameWatch"),
    (0x15, 19, "falco", "Falco"),
    (0x16, 20, "ganon", "Ganon"),
    (0x17, 21, "wario", "Wario"),
    (0x18, 22, "metaknight", "MetaKnight"),
    (0x19, 23, "pit", "Pit"),
    (0x1a, 24, "pikmin", "Pikmin"),
    (0x1b, 25, "lucas", "Lucas"),
    (0x1c, 26, "diddy", "Diddy"),
    (0x1e, 28, "pokelizardon", "PokeLizardon"),
    (0x20, 29, "pokezenigame", "PokeZenigame"),
    (0x22, 30, "pokefushigisou", "PokeFushigisou"),
    (0x23, 31, "dedede", "Dedede"),
    (0x24, 32, "lucario", "Lucario"),
    (0x25, 33, "ike", "Ike"),
    (0x26, 34, "robot", "Robot"),
    (0x27, 35, "purin", "Purin"),
    (0x28, 36, "toonlink", "ToonLink"),
    (0x29, 37, "wolf", "Wolf"),
    (0x2a, 38, "snake", "Snake"),
    (0x2b, 39, "sonic", "Sonic"),
    (0x32, 41, "roy", "Roy"),
    (0x33, 40, "mewtwo", "Mewtwo"),
    (0x35, 42, "knuckles", "Knuckles"),
];

const MASQ_END: u8 = 0x0c;
/// Masquerade's most costumes a fighter (Masquerade.asm: 50).
pub const MAX_SLOTS: usize = 50;
const GAME_WATCH: u8 = 0x14;
const KNUCKLES: u8 = 0x35;

/// The most costumes the fighter's list may have. Knuckles' is the last in the game's memory (`0x805480BC`), and data
/// of Project+'s codes lies from its byte 52 on (`0x805480F0`): with a pair there the list has no end any more, and
/// the character select goes on into costumes that don't exist (bug report #1152).
pub fn max_slots(kind: u32) -> usize {
    if kind == u32::from(KNUCKLES) { 25 } else { MAX_SLOTS }
}

fn fighter(kind: u32) -> Option<&'static (u8, u8, &'static str, &'static str)> {
    FIGHTERS.iter().find(|f| u32::from(f.0) == kind)
}

/// The fighters a preview can show (gmCharacterKind), in kind order (the page's list:
/// launcher/src/skins/kinds.ts).
pub fn preview_kinds() -> Vec<u8> {
    FIGHTERS.iter().map(|f| f.0).collect()
}

/// The gmCharacterKind of Masquerade's cosmetic id `cosmetic` (the skin library's `fighter`).
pub fn kind_for_cosmetic(cosmetic: u8) -> Option<u32> {
    FIGHTERS.iter().find(|f| f.1 == cosmetic).map(|f| u32::from(f.0))
}

pub fn knows_fighter(kind: u32) -> bool {
    fighter(kind).is_some()
}

/// A fighter's Masquerade list on a card whose game folder is `root` ("/Project+").
pub fn masq_path(root: &str, kind: u32) -> Option<String> {
    fighter(kind).map(|f| format!("{root}/pf/info/costumeslots/{:02}.masq", f.1))
}

/// A Masquerade list, slot by slot: (team colour, file number).
pub fn masq_slots(data: &[u8]) -> Vec<(u8, u8)> {
    data.as_chunks::<2>().0.iter().take_while(|pair| pair[0] != MASQ_END).map(|pair| (pair[0], pair[1])).take(MAX_SLOTS).collect()
}

/// The file numbers of a Masquerade list, slot by slot.
pub fn parse_masq(data: &[u8]) -> Vec<u8> {
    masq_slots(data).into_iter().map(|s| s.1).collect()
}

/// The file Game & Watch's costume number `n` loads (LoadFlags.asm: 0-19, 20-29, 30-39, 40 on).
fn game_watch_file(n: u32) -> u32 {
    match n {
        0..=19 => 0,
        20..=29 => 1,
        30..=39 => 2,
        _ => 3,
    }
}

/// The number in the name of the file that a fighter's file number `n` loads.
pub fn costume_file_no(kind: u32, n: u32) -> u32 {
    if kind == u32::from(GAME_WATCH) { game_watch_file(n) } else { n }
}

/// The costume file of a fighter's file number `n` on a card whose game folder is `root`.
pub fn costume_file_path(root: &str, kind: u32, n: u32) -> Option<String> {
    let f = fighter(kind)?;
    if n > 99 {
        return None;
    }
    let file = costume_file_no(kind, n);
    Some(format!("{root}/pf/fighter/{}/Fit{}{file:02}.pac", f.2, f.3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_masquerade_list_to_its_end() {
        let mut data = vec![0u8; 102];
        data[..8].copy_from_slice(&[0, 0, 1, 3, 2, 15, MASQ_END, 7]);
        assert_eq!(parse_masq(&data), [0, 3, 15]);
        assert_eq!(parse_masq(&[1, 2, 3]), [2]);
    }

    #[test]
    fn file_numbers_are_decimal() {
        assert_eq!(costume_file_path("/Project+", 0, 15).unwrap(), "/Project+/pf/fighter/mario/FitMario15.pac");
        assert_eq!(masq_path("/Project+", 0x33).unwrap(), "/Project+/pf/info/costumeslots/40.masq");
        assert_eq!(masq_path("/Project+", 0x11), None);
        assert_eq!(kind_for_cosmetic(40), Some(0x33));
        assert_eq!(kind_for_cosmetic(17), Some(0x13));
        assert_eq!(kind_for_cosmetic(27), None);
    }

    #[test]
    fn game_and_watch_by_range() {
        let file = |n| costume_file_path("/P", 0x14, n).unwrap();
        assert_eq!(file(5), "/P/pf/fighter/gamewatch/FitGameWatch00.pac");
        assert_eq!(file(25), "/P/pf/fighter/gamewatch/FitGameWatch01.pac");
        assert_eq!(file(39), "/P/pf/fighter/gamewatch/FitGameWatch02.pac");
        assert_eq!(file(41), "/P/pf/fighter/gamewatch/FitGameWatch03.pac");
    }

    #[test]
    fn kinds_in_order() {
        let kinds = preview_kinds();
        assert_eq!(kinds.len(), 42);
        assert!(kinds.windows(2).all(|w| w[0] < w[1]));
    }
}
