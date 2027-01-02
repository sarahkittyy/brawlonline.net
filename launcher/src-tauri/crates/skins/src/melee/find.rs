//! Finds the Melee costumes among the files of an import. They are known by what is in them: modders name the files as
//! they like, while the game finds the model by the fighter's name and the colour (`PlyFox5KRe_Share_joint`).

use super::dat::Dat;
use super::fighters::{by_code, of_file, MeleeFighter};
use super::{convert_to_fit, Source};
use crate::fighters::{Fighter, FIGHTERS};
use crate::import::ArchiveFile;
use crate::pack::packed_costume;
use std::cell::RefCell;

/// The largest costume file read (the largest on SSBM Nucleus is 4 MB).
pub const MAX_FILE: u64 = 8 << 20;

/// Melee's names of its fighters in its costumes, with those of its files.
const NAMES: [(&str, &str); 26] = [
    ("Captain", "Ca"),
    ("Clink", "Cl"),
    ("Donkey", "Dk"),
    ("Drmario", "Dr"),
    ("Falco", "Fc"),
    ("Emblem", "Fe"),
    ("Fox", "Fx"),
    ("Ganon", "Gn"),
    ("Gamewatch", "Gw"),
    ("Kirby", "Kb"),
    ("Koopa", "Kp"),
    ("Luigi", "Lg"),
    ("Link", "Lk"),
    ("Mario", "Mr"),
    ("Mars", "Ms"),
    ("Mewtwo", "Mt"),
    ("Nana", "Nn"),
    ("Ness", "Ns"),
    ("Peach", "Pe"),
    ("Pikachu", "Pk"),
    ("Popo", "Pp"),
    ("Purin", "Pr"),
    ("Seak", "Sk"),
    ("Samus", "Ss"),
    ("Yoshi", "Ys"),
    ("Zelda", "Zd"),
];

const COLOURS: [(&str, &str); 13] = [
    ("Nr", "Neutral"),
    ("Re", "Red"),
    ("Bu", "Blue"),
    ("Gr", "Green"),
    ("Ye", "Yellow"),
    ("Or", "Orange"),
    ("La", "Lavender"),
    ("Pi", "Pink"),
    ("Aq", "Aqua"),
    ("Bk", "Black"),
    ("Wh", "White"),
    ("Gy", "Gray"),
    ("Br", "Brown"),
];

/// The Ice Climbers' costumes: Popo's colour, and Nana's in the same one.
const CLIMBERS: [(&str, &str); 4] = [("Nr", "Nr"), ("Gr", "Ye"), ("Or", "Aq"), ("Re", "Wh")];

/// Whether `file` can be a file of Melee's: it begins with how long it is.
pub fn is_costume(file: &[u8]) -> bool {
    file.get(..4).is_some_and(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize == file.len()) && who(file, "").is_some()
}

/// What is in the file but for the names at its end.
fn inside(file: &[u8]) -> &[u8] {
    let size = file.get(4..8).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    file.get(32..32usize.saturating_add(size)).unwrap_or(file)
}

/// The fighter a costume file is of, and its colour, by the model's name; `name`: the file's, for a model named otherwise.
pub fn who(file: &[u8], name: &str) -> Option<(MeleeFighter, String)> {
    let dat = Dat::open(file).ok()?;
    let by_model = dat.roots.iter().find_map(|(root, _)| {
        let (fighter, colour) = root.strip_prefix("Ply")?.strip_suffix("_Share_joint")?.split_once("5K")?;
        let code = NAMES.iter().find(|n| n.0 == fighter)?.1;
        Some((by_code(code)?, if colour.is_empty() { "Nr".to_owned() } else { colour.to_owned() }))
    });
    by_model.or_else(|| of_file(name).filter(|_| dat.roots.iter().any(|(root, _)| root.ends_with("_Share_joint"))))
}

/// A Melee costume, to be made into one of Project+'s.
pub struct Costume {
    fighter: MeleeFighter,
    colour: String,
    /// Nana's file and its colour, with Popo's.
    nana: Option<(Vec<u8>, String)>,
}

impl Costume {
    #[cfg(test)]
    pub fn with_nana(&self) -> bool {
        self.nana.is_some()
    }

    /// The costume as Project+ has them, packed, made of `file` on the unpacked `stock`.
    pub fn convert(&self, file: &[u8], stock: &[u8], cosmetic: u8) -> Result<Vec<u8>, String> {
        let popos = by_code("Nn").ok_or("")?;
        let mut sources = vec![Source { file, fighter: &self.fighter, colour: &self.colour }];
        sources.extend(self.nana.as_ref().map(|(file, colour)| Source { file, fighter: &popos, colour }));
        // (Packing takes the longest: what was packed to see whether it fits is kept.)
        let packed = RefCell::new(None);
        let fits = |arc: &[u8]| {
            let small = skin_check::check_unpacked(arc).is_ok_and(|c| skin_check::max_memory(cosmetic).is_some_and(|max| c.memory() <= max));
            *packed.borrow_mut() = small.then(|| packed_costume(arc));
            packed.borrow().as_ref().is_some_and(|p| p.len() <= skin_check::MAX_STORED)
        };
        let made = convert_to_fit(&sources, stock, fits)?;
        Ok(packed.take().unwrap_or_else(|| packed_costume(&made.arc)))
    }
}

/// A costume file among others.
struct One {
    path: String,
    data: Vec<u8>,
    fighter: MeleeFighter,
    colour: String,
}

impl One {
    fn stem(&self) -> &str {
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        name.split(".dat").next().unwrap_or(name).trim()
    }

    /// What its author calls it, beside its fighter and colour: "Jessie Peach" of `PlPeNr Jessie Peach.dat`.
    fn own_words(&self) -> String {
        let stem = self.stem();
        let code = format!("Pl{}", self.fighter.code);
        let rest = match stem.find(&code) {
            Some(at) => format!("{} {}", &stem[..at], stem.get(at + code.len() + 2..).unwrap_or_default()),
            None => stem.to_owned(),
        };
        rest.split(|c: char| c == '_' || c == '-' || c.is_whitespace()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").trim_matches(['(', ')', '[', ']']).to_owned()
    }

    fn colour_word(&self) -> String {
        COLOURS.iter().find(|c| c.0 == self.colour).map_or_else(|| self.colour.clone(), |c| c.1.to_owned())
    }

    fn folder(&self) -> &str {
        self.path.rsplit('/').nth(1).unwrap_or_default()
    }
}

/// The Melee costumes of `files`: each one's fighter here, what tells it from the others (empty: there are none), its
/// path, its file, and the rest. Nana's go with Popo's: in the same colour, or the only ones of each.
pub fn costumes(files: Vec<ArchiveFile>) -> Vec<(&'static Fighter, String, String, Vec<u8>, Costume)> {
    let mut all: Vec<One> = Vec::new();
    for ArchiveFile { path, data } in files {
        if data.len() as u64 > MAX_FILE {
            continue;
        }
        if let Some((fighter, colour)) = who(&data, &path) {
            // (Many come once for each colour of Melee's that they can take the place of.)
            if all.iter().any(|o| o.fighter.code == fighter.code && inside(&o.data) == inside(&data)) {
                continue;
            }
            all.push(One { path, data, fighter, colour });
        }
    }
    let (mut nanas, others): (Vec<One>, Vec<One>) = all.into_iter().partition(|o| o.fighter.code == "Nn");
    let popos = others.iter().filter(|o| o.fighter.code == "Pp").count();
    let mut with: Vec<(One, Option<One>)> = Vec::new();
    for one in others {
        let pair = |n: &One| CLIMBERS.iter().any(|c| c.0 == one.colour && c.1 == n.colour);
        let at = match one.fighter.code {
            // (Of two sets of the same colours, each in its own folder.)
            "Pp" => nanas.iter().position(|n| pair(n) && n.folder() == one.folder()).or_else(|| nanas.iter().position(pair)).or((popos == 1 && nanas.len() == 1).then_some(0)),
            _ => None,
        };
        let nana = at.map(|i| nanas.remove(i));
        with.push((one, nana));
    }
    with.extend(nanas.into_iter().map(|n| (n, None)));

    // What tells them apart: the colours, else the names their author gave the files, else the folders.
    let same_fighter = |a: &One, b: &One| a.fighter.code == b.fighter.code;
    let tells = |say: &dyn Fn(&One) -> String, one: &One| {
        let own = say(one);
        !own.is_empty() && with.iter().filter(|(o, _)| same_fighter(o, one) && say(o) == own).count() == 1
    };
    let names: Vec<String> = with
        .iter()
        .map(|(one, _)| {
            let ways: [&dyn Fn(&One) -> String; 5] = [
                &One::colour_word,
                &One::own_words,
                &|o: &One| format!("{} {}", o.own_words(), o.colour_word()).trim().to_owned(),
                &|o: &One| o.folder().to_owned(),
                &|o: &One| format!("{} {}", o.folder(), o.stem()).trim().to_owned(),
            ];
            match with.len() {
                1 => String::new(),
                _ => ways.iter().find(|say| tells(say, one)).map_or_else(|| one.stem().to_owned(), |say| say(one)),
            }
        })
        .collect();
    with.into_iter()
        .zip(names)
        .filter_map(|((one, nana), name)| {
            let fighter = FIGHTERS.iter().find(|f| f.name == one.fighter.name)?;
            let costume = Costume { fighter: one.fighter, colour: one.colour, nana: nana.map(|n| (n.data, n.colour)) };
            Some((fighter, name, one.path, one.data, costume))
        })
        .collect()
}
