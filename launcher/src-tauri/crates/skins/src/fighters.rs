//! What the extra CSS slots need to know of Project+'s fighters beyond costume_slots.rs: the CSS
//! portrait file's number, the fighters whose files follow a costume's number (Zelda and Sheik
//! transform into each other with it, Samus and Zero Suit Samus, Wario and Wario-Man, Bowser and
//! Giga Bowser through their Final Smash), and which file numbers a skin may take.

/// gmCharacterKind, Masquerade cosmetic id, folder, file name, CharNo (the CSS portrait file
/// `MenSelchrFaceB<CharNo>0.brres`, textures `MenSelchrFaceB.<CharNo*10+1+slot>`; read off P+
/// 3.2.1's card), partners (folder, file name).
pub struct Fighter {
    pub kind: u8,
    pub cosmetic: u8,
    pub folder: &'static str,
    pub name: &'static str,
    pub char_no: u16,
    pub partners: &'static [(&'static str, &'static str)],
}

const fn f(
    kind: u8,
    cosmetic: u8,
    folder: &'static str,
    name: &'static str,
    char_no: u16,
) -> Fighter {
    Fighter {
        kind,
        cosmetic,
        folder,
        name,
        char_no,
        partners: &[],
    }
}

const fn fp(
    kind: u8,
    cosmetic: u8,
    folder: &'static str,
    name: &'static str,
    char_no: u16,
    partners: &'static [(&'static str, &'static str)],
) -> Fighter {
    Fighter {
        kind,
        cosmetic,
        folder,
        name,
        char_no,
        partners,
    }
}

impl Fighter {
    /// The number of CSS slot `slot`'s battle portrait (`info/portrite/InfFace<n>.brres`) and stock icon
    /// (`InfStc.<n>`): they go by CharNo as the CSS portraits do, fifty to a fighter, and not by the
    /// cosmetic id, which for most from Zero Suit Samus on is another fighter's number.
    pub fn picture(&self, slot: u32) -> u32 {
        u32::from(self.char_no) * 50 + slot + 1
    }
}

pub const FIGHTERS: [Fighter; 42] = [
    f(0x00, 0, "mario", "Mario", 0),
    f(0x01, 1, "donkey", "Donkey", 1),
    f(0x02, 2, "link", "Link", 2),
    fp(0x03, 3, "samus", "Samus", 3, &[("szerosuit", "SZerosuit")]),
    fp(0x04, 4, "szerosuit", "SZerosuit", 23, &[("samus", "Samus")]),
    f(0x05, 5, "yoshi", "Yoshi", 4),
    f(0x06, 6, "kirby", "Kirby", 5),
    f(0x07, 7, "fox", "Fox", 6),
    f(0x08, 8, "pikachu", "Pikachu", 7),
    f(0x09, 9, "luigi", "Luigi", 8),
    f(0x0a, 10, "captain", "Captain", 9),
    f(0x0b, 11, "ness", "Ness", 10),
    fp(0x0c, 12, "koopa", "Koopa", 11, &[("gkoopa", "GKoopa")]),
    f(0x0d, 13, "peach", "Peach", 12),
    fp(0x0e, 14, "zelda", "Zelda", 13, &[("sheik", "Sheik")]),
    fp(0x0f, 15, "sheik", "Sheik", 14, &[("zelda", "Zelda")]),
    f(0x10, 16, "popo", "Popo", 15),
    f(0x13, 17, "marth", "Marth", 16),
    f(0x14, 18, "gamewatch", "GameWatch", 17),
    f(0x15, 19, "falco", "Falco", 18),
    f(0x16, 20, "ganon", "Ganon", 19),
    fp(0x17, 21, "wario", "Wario", 37, &[("warioman", "WarioMan")]),
    f(0x18, 22, "metaknight", "MetaKnight", 21),
    f(0x19, 23, "pit", "Pit", 22),
    f(0x1a, 24, "pikmin", "Pikmin", 24),
    f(0x1b, 25, "lucas", "Lucas", 25),
    f(0x1c, 26, "diddy", "Diddy", 26),
    f(0x1e, 28, "pokelizardon", "PokeLizardon", 28),
    f(0x20, 29, "pokezenigame", "PokeZenigame", 29),
    f(0x22, 30, "pokefushigisou", "PokeFushigisou", 30),
    f(0x23, 31, "dedede", "Dedede", 31),
    f(0x24, 32, "lucario", "Lucario", 32),
    f(0x25, 33, "ike", "Ike", 33),
    f(0x26, 34, "robot", "Robot", 34),
    f(0x27, 35, "purin", "Purin", 36),
    f(0x28, 36, "toonlink", "ToonLink", 40),
    f(0x29, 37, "wolf", "Wolf", 43),
    f(0x2a, 38, "snake", "Snake", 45),
    f(0x2b, 39, "sonic", "Sonic", 46),
    f(0x32, 41, "roy", "Roy", 39),
    f(0x33, 40, "mewtwo", "Mewtwo", 27),
    f(0x35, 42, "knuckles", "Knuckles", 42),
];

pub const GAME_WATCH: u8 = 0x14;
pub const WARIO: u8 = 0x17;

pub fn by_kind(kind: u32) -> Option<&'static Fighter> {
    FIGHTERS.iter().find(|f| u32::from(f.kind) == kind)
}

pub fn by_cosmetic(cosmetic: u32) -> Option<&'static Fighter> {
    FIGHTERS.iter().find(|f| u32::from(f.cosmetic) == cosmetic)
}

/// The fighters above (gmCharacterKind) that another build, by its catalog id, has not as fighters of
/// their own: a skin of theirs has no place there. Brawl's Pokémon are the Pokémon Trainer's (their
/// costume files are on its disc all the same); every other build has them as Project+ does.
pub fn missing_from(build: &str) -> &'static [u8] {
    match build {
        "vbrawl" => &[0x1e, 0x20, 0x22, 0x32, 0x33, 0x35],
        "combo-mode" => &[0x32],
        // (its Roy and Mewtwo are fighters of its own, 0x40 and 0x41)
        "brawl-minus" => &[0x32, 0x33, 0x35],
        _ => &[],
    }
}

/// The numbers Project+ loads its hidden costumes by, whoever the fighter: 61 is `Fit<Name>AltR.pac` and 62
/// `AltZ.pac` (its AltCostume.asm), never a numbered file.
const HIDDEN_COSTUMES: [u32; 2] = [61, 62];

/// The file numbers a skin of `kind` may be loaded as, best first, given the number of the slot it
/// stands for (`base_no`). Numbers above 99 have three digits, which P+'s names don't (its
/// `_IDs and Info.txt`: "no later than 0x62-0x63").
/// - Wario's bones follow the number (P+'s _README_Adding_Wario_Costumes.txt: 0-5 and 12 on the
///   biker jacket, 6-11 classic), and 15, 31, 47 and 63 crash with Wario-Man: a skin takes a number
///   of its base's set.
/// - Game & Watch has one model per range of numbers (costume_slots.rs): a skin is the model of a
///   range the card has no file for, 30-39 (file 02) or 40 on (file 03), so two at most.
/// - The rest from 50: P+ and the disc use 0-41.
/// - Never one of [`HIDDEN_COSTUMES`]: the skin's slot would show that costume.
pub fn candidate_numbers(kind: u32, base_no: u32) -> Vec<u32> {
    match kind as u8 {
        WARIO if (6..=11).contains(&base_no) => (6..=11).collect(),
        WARIO => (48..=99).filter(|n| n % 16 != 15 && !HIDDEN_COSTUMES.contains(n)).collect(),
        GAME_WATCH => vec![30, 40],
        _ => (50..=99).filter(|n| !HIDDEN_COSTUMES.contains(n)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::costume_slots::preview_kinds;

    #[test]
    fn same_fighters_as_the_costume_table() {
        let kinds: Vec<u8> = FIGHTERS.iter().map(|f| f.kind).collect();
        assert_eq!(kinds, preview_kinds());
        let mut chars: Vec<u16> = FIGHTERS.iter().map(|f| f.char_no).collect();
        chars.sort();
        chars.dedup();
        assert_eq!(chars.len(), 42);
    }

    #[test]
    fn wario_keeps_his_bone_set() {
        assert!(candidate_numbers(0x17, 7)
            .iter()
            .all(|n| (6..=11).contains(n)));
        let biker = candidate_numbers(0x17, 0);
        assert!(!biker.contains(&63) && !biker.contains(&47) && biker.contains(&48));
        assert_eq!(candidate_numbers(0, 0).first(), Some(&50));
    }

    #[test]
    fn no_skin_has_the_number_of_a_hidden_costume() {
        for kind in preview_kinds() {
            let numbers = candidate_numbers(u32::from(kind), 0);
            assert!(!numbers.contains(&61) && !numbers.contains(&62), "{kind:#x}");
        }
        // The 12th and 13th skins of a fighter go past them.
        assert_eq!(candidate_numbers(1, 0)[10..13], [60, 63, 64]);
    }
}
