//! Finds the Melee costumes among the files of an import. They are known by what is in them: modders name the files as
//! they like, while the game finds the model by the fighter's name and the colour (`PlyFox5KRe_Share_joint`).

use super::dat::Dat;
use super::fighters::{by_code, of_file, MeleeFighter};
use super::props::Things;
use super::{convert_to_fit, Source};
use crate::fighters::{Fighter, FIGHTERS};
use crate::import::ArchiveFile;
use crate::pack::packed_costume;
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashSet;
use std::io::{Read, Write};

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

/// Melee's own colours of Mr. Game & Watch, which are in his file and not in the costumes', and of the line around him.
pub(super) const FLAT: [[u8; 4]; 4] = [[0, 0, 0, 255], [0x6E, 0, 0, 255], [0, 0, 0x6E, 255], [0, 0x6E, 0, 255]];
pub(super) const FLAT_LINE: [u8; 4] = [255, 255, 255, 0x80];

/// Whether `file` can be a file of Melee's: it begins with how long it is.
pub fn is_costume(file: &[u8]) -> bool {
    let whole = file.get(..4).is_some_and(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize == file.len());
    whole && (who(file, "").is_some() || of_fighter(file).and_then(by_code).is_some_and(|f| !alone(file, &f).is_empty()))
}

/// The fighter whose own file (`PlGw.dat`) it is.
fn of_fighter(file: &[u8]) -> Option<&'static str> {
    let dat = Dat::open(file).ok()?;
    let code = dat.roots.iter().find_map(|(root, _)| NAMES.iter().find(|n| root.strip_prefix("ftData") == Some(n.0)))?.1;
    Some(code)
}

/// The fighter of ours whose own file is called so (`PlGw.dat`, `UziPlFc.dat`), if one without a costume can be a skin.
pub fn whose(path: &str) -> Option<&'static str> {
    let name = path.rsplit('/').next()?;
    let (_, rest) = name.split_once("Pl").filter(|_| name.to_lowercase().ends_with(".dat"))?;
    let (code, after) = (rest.get(..2)?, rest.get(2..)?);
    // (With a colour after it, it is a costume's: `PlFxGr.dat`.)
    let coloured = after.starts_with(|c: char| c.is_ascii_uppercase()) && after[1..].starts_with(|c: char| c.is_ascii_lowercase());
    by_code(code).filter(|f| !coloured && f.props.iter().any(|p| p.model != "-")).map(|f| f.name)
}

/// What a fighter's own file without a costume is: Project+'s own one in the colours it gives Mr. Game & Watch (many skins
/// of his are that alone), or with what it has for the fighter to hold.
fn alone(file: &[u8], fighter: &MeleeFighter) -> Vec<&'static str> {
    let Ok(dat) = Dat::open(file) else { return Vec::new() };
    let (figures, line) = dat.flat_colours().ok().flatten().unwrap_or((FLAT, FLAT_LINE));
    let changed = |i: &usize| line != FLAT_LINE || figures[*i] != FLAT[*i];
    // (Of several that come out the same, one.)
    let first = |i: &usize| !(0..*i).any(|j| changed(&j) && figures[j][..3] == figures[*i][..3]);
    let colours: Vec<&str> = (0..4).filter(|i| changed(i) && first(i)).map(|i| ["Nr", "Re", "Bu", "Gr"][i]).collect();
    let holds = || Things::read(fighter, Some(&dat)).is_ok_and(|t| t.changed.iter().any(|(p, _)| p.model != "-"));
    if colours.is_empty() && holds() { vec!["Nr"] } else { colours }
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
    /// The fighter's own file, which came with it.
    props: Option<Vec<u8>>,
}

impl Costume {
    #[cfg(test)]
    pub fn with_nana(&self) -> bool {
        self.nana.is_some()
    }
    #[cfg(test)]
    pub fn props(&self) -> Option<&[u8]> {
        self.props.as_deref()
    }

    /// The costume as Project+ has them, packed, made of `file` on the unpacked `stock`.
    pub fn convert(&self, file: &[u8], stock: &[u8], cosmetic: u8) -> Result<Vec<u8>, String> {
        let popos = by_code("Nn").ok_or("")?;
        let mut sources = vec![Source { file, fighter: &self.fighter, colour: &self.colour, props: self.props.as_deref() }];
        sources.extend(self.nana.as_ref().map(|(file, colour)| Source { file, fighter: &popos, colour, props: None }));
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

/// What [`Costume::to_bytes`] begins with.
#[derive(Serialize, Deserialize)]
struct Kept {
    path: String,
    fighter: String,
    colour: String,
    nana: Option<String>,
    /// How long the costume's file is, Nana's, and the fighter's own.
    sizes: [usize; 3],
    /// The fighter's own file is all there is.
    #[serde(default)]
    alone: bool,
}

impl Costume {
    /// All it is made of, to make it again: `path` and `file` as they came.
    pub fn to_bytes(&self, path: &str, file: &[u8]) -> Result<Vec<u8>, String> {
        let alone = self.props.as_deref() == Some(file);
        let nana = self.nana.as_ref().map_or(&[][..], |n| &n.0);
        let props = self.props.as_deref().filter(|_| !alone).unwrap_or_default();
        let kept = Kept {
            path: path.to_owned(),
            fighter: self.fighter.code.to_owned(),
            colour: self.colour.clone(),
            nana: self.nana.as_ref().map(|n| n.1.clone()),
            sizes: [file.len(), nana.len(), props.len()],
            alone,
        };
        let kept = serde_json::to_vec(&kept).map_err(|e| e.to_string())?;
        let mut out = ZlibEncoder::new(Vec::new(), Compression::default());
        [&(kept.len() as u32).to_be_bytes(), &kept[..], file, nana, props].iter().try_for_each(|part| out.write_all(part)).map_err(|e| e.to_string())?;
        out.finish().map_err(|e| e.to_string())
    }

    /// Of [`to_bytes`](Costume::to_bytes): its path, its file and the rest.
    pub fn from_bytes(bytes: &[u8]) -> Result<(String, Vec<u8>, Costume), String> {
        let bad = || "the file it was made from is damaged".to_owned();
        let mut all = Vec::new();
        ZlibDecoder::new(bytes).take(4 * MAX_FILE).read_to_end(&mut all).map_err(|_| bad())?;
        let mut at = 0_usize;
        let mut next = |size: usize| {
            let part = all.get(at..at.checked_add(size)?)?;
            at += size;
            Some(part)
        };
        let head = next(4).and_then(|b| b.try_into().ok()).map(u32::from_be_bytes).ok_or_else(bad)?;
        let kept: Kept = next(head as usize).and_then(|b| serde_json::from_slice(b).ok()).ok_or_else(bad)?;
        let [file, nana, props] = kept.sizes.map(|size| next(size).map(<[u8]>::to_vec));
        let (file, nana, props) = (file.ok_or_else(bad)?, nana.ok_or_else(bad)?, props.ok_or_else(bad)?);
        let props = if kept.alone { Some(file.clone()) } else { Some(props).filter(|p| !p.is_empty()) };
        let costume = Costume { fighter: by_code(&kept.fighter).ok_or_else(bad)?, colour: kept.colour, nana: kept.nana.map(|colour| (nana, colour)), props };
        Ok((kept.path, file, costume))
    }
}

/// A costume file among others.
struct One {
    path: String,
    data: Vec<u8>,
    fighter: MeleeFighter,
    colour: String,
    /// The fighter's own file; the same as `data` when it is all there is.
    props: Option<Vec<u8>>,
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
            Some(at) => {
                // (A fighter's own file has no colour there.)
                let after = &stem[at + code.len()..];
                let is_colour = after.chars().next().is_some_and(char::is_uppercase) && after.chars().nth(1).is_some_and(char::is_lowercase);
                format!("{} {}", &stem[..at], if is_colour { after.get(2..).unwrap_or_default() } else { after })
            }
            None => stem.to_owned(),
        };
        rest.split(|c: char| c == '_' || c == '-' || c.is_whitespace()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").trim_matches(['(', ')', '[', ']']).to_owned()
    }

    fn colour_word(&self) -> String {
        COLOURS.iter().find(|c| c.0 == self.colour).map_or_else(|| self.colour.clone(), |c| c.1.to_owned())
    }

    /// With all the folders it is in.
    fn place(&self) -> &str {
        self.path.rsplit_once('/').map_or("", |p| p.0)
    }

    fn folder(&self) -> &str {
        self.path.rsplit('/').nth(1).unwrap_or_default()
    }

    /// The folder's name, or that of the archive in the archive it is in ("Falco - The Sky King.zip").
    fn folder_word(&self) -> String {
        let folder = self.folder();
        let low = folder.to_ascii_lowercase();
        let end = [".zip", ".rar", ".7z"].iter().find(|e| low.ends_with(*e)).map_or(0, |e| e.len());
        folder[..folder.len() - end].trim().to_owned()
    }
}

/// The Melee costumes of `files`: each one's fighter here, what tells it from the others (empty: there are none), its
/// path, its file, and the rest. Nana's go with Popo's: in the same colour, or the only ones of each. A fighter's own file
/// goes with the costumes beside it, or is the only one of that fighter; one of Mr. Game & Watch's without a costume is a
/// costume for each colour it changes.
pub fn costumes(files: Vec<ArchiveFile>) -> Vec<(&'static Fighter, String, String, Vec<u8>, Costume)> {
    let mut all: Vec<One> = Vec::new();
    let mut own: Vec<One> = Vec::new();
    for ArchiveFile { path, data } in files {
        if data.len() as u64 > MAX_FILE {
            continue;
        }
        if let Some((fighter, colour)) = who(&data, &path) {
            // (Many come once for each colour of Melee's that they can take the place of.)
            if all.iter().any(|o| o.fighter.code == fighter.code && inside(&o.data) == inside(&data)) {
                continue;
            }
            all.push(One { path, data, fighter, colour, props: None });
        } else if let Some(fighter) = of_fighter(&data).and_then(by_code) {
            own.push(One { path, data, fighter, colour: String::new(), props: None });
        }
    }
    for one in &mut all {
        let of_it = || own.iter().filter(|o| o.fighter.code == one.fighter.code);
        let beside = of_it().find(|o| o.place() == one.place());
        one.props = beside.or_else(|| of_it().next().filter(|_| of_it().count() == 1)).map(|o| o.data.clone());
    }
    for (i, file) in own.iter().enumerate() {
        let again = own[..i].iter().any(|o| inside(&o.data) == inside(&file.data));
        if again || all.iter().any(|o| o.fighter.code == file.fighter.code && o.data != o.props.as_deref().unwrap_or_default()) {
            continue;
        }
        for colour in alone(&file.data, &file.fighter) {
            let Some(fighter) = by_code(file.fighter.code) else { continue };
            all.push(One { path: file.path.clone(), data: file.data.clone(), fighter, colour: colour.to_owned(), props: Some(file.data.clone()) });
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

    // What tells them apart: in a pack of a folder for each fighter, the folders (its files are all "Neutral"); the colours, else the names their author gave the files, else the folders.
    let same_fighter = |a: &One, b: &One| a.fighter.code == b.fighter.code;
    let tells = |say: &dyn Fn(&One) -> String, one: &One| {
        let own = say(one);
        !own.is_empty() && with.iter().filter(|(o, _)| same_fighter(o, one) && say(o) == own).count() == 1
    };
    let folders: HashSet<String> = with.iter().map(|(o, _)| o.folder_word()).filter(|f| !f.is_empty()).collect();
    let fighters: HashSet<&str> = with.iter().map(|(o, _)| o.fighter.code).collect();
    let by_folder = folders.len() == with.len() && fighters.len() == with.len();
    let names: Vec<String> = with
        .iter()
        .map(|(one, _)| {
            let ways: [&dyn Fn(&One) -> String; 5] = [
                &One::colour_word,
                &One::own_words,
                &|o: &One| format!("{} {}", o.own_words(), o.colour_word()).trim().to_owned(),
                &One::folder_word,
                &|o: &One| format!("{} {}", o.folder_word(), o.stem()).trim().to_owned(),
            ];
            match with.len() {
                1 => String::new(),
                _ if by_folder => one.folder_word(),
                _ => ways.iter().find(|say| tells(say, one)).map_or_else(|| one.stem().to_owned(), |say| say(one)),
            }
        })
        .collect();
    with.into_iter()
        .zip(names)
        .filter_map(|((one, nana), name)| {
            let fighter = FIGHTERS.iter().find(|f| f.name == one.fighter.name)?;
            let costume = Costume { fighter: one.fighter, colour: one.colour, nana: nana.map(|n| (n.data, n.colour)), props: one.props };
            Some((fighter, name, one.path, one.data, costume))
        })
        .collect()
}
