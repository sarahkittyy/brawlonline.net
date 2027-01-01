//! The checks of a stage skin (docs/design/stages.md §3): which stages it can be on, and whether online too.

use crate::art::{is_picture, MAX_INCLUDED};
use crate::fit::{compare, fitted, Finding, Match, Read, MAX_STAGE};
use crate::layouts::{runs, Layout, Stock};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_skins::import::ArchiveFile;
use serde::{Deserialize, Serialize};

/// Bumped when the checks change: skins checked under older rules are checked again, and so are the published lists.
pub const CHECK_RULES: u32 = 8;

/// The largest file of a mod that is downloaded or imported, and all a mod's stages may be, unpacked.
pub const MAX_DOWNLOAD: u64 = 192 << 20;
pub const MAX_UNPACKED: u64 = 512 << 20;

/// What a check found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checks {
    /// The layouts it can take the looks of, the one it was made for first: online too.
    pub fits: Vec<String>,
    /// The layout its file can stand in for offline, when it plays another way than every stock one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offline: Option<String>,
    /// Why not, when it is neither.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<Finding>,
}

impl Checks {
    pub fn online(&self) -> bool {
        !self.fits.is_empty()
    }

    pub fn usable(&self) -> bool {
        self.online() || self.offline.is_some()
    }

    /// Whether it can be on the layout `id`.
    pub fn on(&self, id: &str) -> bool {
        self.fits.iter().chain(&self.offline).any(|l| l == id)
    }
}

/// Brawl's and Project M's names of stages, with the id each has on Project+'s stage select too.
const OLD_NAMES: [(&str, u32); 41] = [
    ("FINAL", 0x02),
    ("DOLPIC", 0x03),
    ("MANSION", 0x04),
    ("MARIOPAST", 0x05),
    ("KART", 0x06),
    ("DONKEY", 0x07),
    ("JUNGLE", 0x08),
    ("PIRATES", 0x09),
    ("NORFAIR", 0x0B),
    ("ORPHEON", 0x0C),
    ("CRAYON", 0x0D),
    ("HALBERD", 0x0E),
    ("STARFOX", 0x13),
    ("STADIUM", 0x14),
    ("TENGAN", 0x15),
    ("FZERO", 0x16),
    ("ICE", 0x17),
    ("GW", 0x18),
    ("EMBLEM", 0x19),
    ("MADEIN", 0x1C),
    ("EARTH", 0x1D),
    ("PALUTENA", 0x1E),
    ("FAMICOM", 0x1F),
    ("NEWPORK", 0x20),
    ("VILLAGE", 0x21),
    ("METALGEAR", 0x22),
    ("GREENHILL", 0x23),
    ("PICTCHAT", 0x24),
    ("PLANKTON", 0x25),
    ("DXSHRINE", 0x29),
    ("DXYORSTER", 0x2A),
    ("DXGARDEN", 0x2B),
    ("DXONETT", 0x2C),
    ("DXGREENS", 0x2D),
    ("DXPSTADIUM", 0x2E),
    ("DXRCRUISE", 0x2F),
    ("DXCORNERIA", 0x30),
    ("DXBIGBLUE", 0x31),
    ("DXZEBES", 0x32),
    ("OLDIN", 0x33),
    ("DXFINAL", 0x02),
];

/// `path`'s file name ("STGBATTLEFIELD.pac") in upper case, without "STG" and the ending.
pub fn stage_name(path: &str) -> Option<String> {
    let up = path.rsplit('/').next()?.to_uppercase();
    let name = up.strip_suffix(".PAC")?;
    Some(name.strip_prefix("STG").unwrap_or(name).to_owned())
}

/// The files of an archive a stage skin can be in, and pictures small enough for the stage select's: `want` of
/// ppo-mod-pack. (Many call theirs by what it shows, "GRIMA.pac": which are stages is seen by what is in them.)
pub fn wanted(path: &str, size: u64) -> bool {
    (is_picture(path) && size <= MAX_INCLUDED) || is_stage_file(path)
}

fn is_stage_file(path: &str) -> bool {
    path.len() > 4 && path.is_char_boundary(path.len() - 4) && path[path.len() - 4..].eq_ignore_ascii_case(".pac")
}

/// How alike two names are: the letters they start with together.
fn alike(a: &str, b: &str) -> usize {
    let plain = |s: &str| s.bytes().filter(u8::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect::<Vec<u8>>();
    plain(a).iter().zip(&plain(b)).take_while(|(a, b)| a == b).count()
}

/// The layout the file `name` ([`stage_name`]) is for by what it is called.
pub fn named_layout<'a>(stock: &'a Stock, name: &str) -> Option<&'a Layout> {
    // (Some makers write more after the name: "STGBATTLEFIELD (Wifi Safe).pac".)
    let name = name.split([' ', '(', '-']).next().unwrap_or(name);
    if let Some(l) = stock.layouts.iter().find(|l| l.id.eq_ignore_ascii_case(name)) {
        return Some(l);
    }
    let old = OLD_NAMES.iter().filter(|(n, _)| name.strip_prefix(n).is_some_and(|r| r.is_empty() || r.starts_with('_'))).max_by_key(|(n, _)| n.len());
    if let Some((_, id)) = old {
        return stock.layouts.iter().find(|l| l.stage == *id);
    }
    // (Its stage's, for a layout this version of the build doesn't have.)
    stock.layouts.iter().filter(|l| l.keys.iter().any(String::is_empty)).filter(|l| alike(&l.id, name) == l.id.len()).max_by_key(|l| l.id.len())
}

/// The time of day a file of Brawl's or Project M's is for ("STGVILLAGE_01.pac"), where the stage has a layout for each.
pub fn time_of_day<'a>(stock: &'a Stock, path: &str) -> Option<&'a Layout> {
    let name = stage_name(path)?;
    let (old, time) = name.split_at_checked(name.len().checked_sub(3)?)?;
    let (_, id) = OLD_NAMES.iter().find(|(n, _)| *n == old)?;
    let of = |l: &&Layout| l.stage == *id && l.keys.is_empty() && l.id.contains(&format!("{time}_"));
    stock.layouts.iter().find(of).filter(|_| time.starts_with('_') && time[1..].bytes().all(|c| c.is_ascii_digit()))
}

/// How the skin lies over every file of `layout`, or nothing when it doesn't fit one of them.
fn over(skin: &Read, stock: &Stock, layout: &Layout) -> Result<Match, Vec<Finding>> {
    let mut first = None;
    for file in &layout.files {
        let Some(outline) = stock.outline(file) else { return Err(vec![Finding::OtherLayout]) };
        let m = compare(&skin.outline, outline, layout.place);
        if !m.fits() {
            return Err(m.findings);
        }
        first.get_or_insert(m);
    }
    first.ok_or_else(Vec::new)
}

/// Checks the stage file `bytes`, called `path` in its mod. `None`: it is no stage's.
pub fn check(stock: &Stock, path: &str, bytes: &[u8]) -> Option<Checks> {
    let name = stage_name(path).unwrap_or_default();
    // (The results screen is a stage to the game.)
    if name.starts_with("RESULT") {
        return None;
    }
    let skin = Read::new(bytes)?;
    if !skin.outline.is_stage() {
        return None;
    }
    if skin.outline.broken {
        return Some(Checks { findings: vec![Finding::Broken], ..Default::default() });
    }
    let named = named_layout(stock, &name);
    let mut out = Checks::default();
    let mut near: Vec<(&Layout, f32, bool)> = Vec::new();
    // (On code that isn't proven a skin is as its maker made it: offline.)
    for l in stock.layouts.iter().filter(|l| l.proven) {
        match over(&skin, stock, l) {
            Ok(m) => near.push((l, m.distance, m.unseen)),
            // (Why it doesn't fit where it is meant to, or where it nearly does.)
            Err(f) if !f.contains(&Finding::OtherLayout) || (named == Some(l) && out.findings.is_empty()) => out.findings = f,
            Err(_) => {}
        }
    }
    let rank = |l: &Layout, d: f32, unseen: bool| {
        let same = named.is_some_and(|n| n == l);
        let stage = named.is_some_and(|n| n.stage == l.stage);
        // (A stage's plain layout before those behind a button: Smashville, not Big Blue's R.)
        let plain = l.keys.iter().any(String::is_empty);
        // (And before all, one that shows all of it.)
        (unseen, !same, !stage, !plain, (d * 4.0) as u32, std::cmp::Reverse(alike(&l.id, &name)))
    };
    near.sort_by_key(|(l, d, unseen)| rank(l, *d, *unseen));
    out.fits = near.into_iter().map(|(l, ..)| l.id.clone()).collect();
    if out.online() {
        out.findings.clear();
    } else if named.map_or(skin.size() > MAX_STAGE, |l| skin.size() > l.place.room || skin.outline.built() > l.place.shown) {
        out.findings = vec![Finding::TooLarge];
    } else {
        out.offline = named.filter(|l| runs(&l.module, &skin)).map(|l| l.id.clone());
    }
    Some(out)
}

/// Where a stage's file is on the card of the build whose files are in `root`.
pub fn card_path(root: &str, file: &str) -> String {
    format!("{root}/stage/melee/{file}")
}

/// The files that put a skin that only plays offline in the place of `layout`: its own (mended where it has to be).
pub fn instead(layout: &Layout, bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let own = Read::new(bytes).map_or_else(|| bytes.to_vec(), |read| read.whole(bytes));
    layout.files.iter().map(|f| (f.clone(), own.clone())).collect()
}

/// The files (by their names in `stage/melee`) that put the skin on `layout`: each of the layout's own with the skin's
/// looks. `vol`: the card.
pub fn dressed(root: &str, vol: &Fat32Volume, layout: &Layout, bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let skin = Read::new(bytes).ok_or("This stage can't be read.")?;
    layout
        .files
        .iter()
        .map(|file| {
            let own = Read::new(&vol.read_file(&card_path(root, file)).map_err(|e| e.to_string())?).ok_or("The game's own stage can't be read.")?;
            let m = compare(&skin.outline, &own.outline, layout.place);
            if !m.fits() {
                return Err("This stage doesn't fit there.".into());
            }
            let (out, size) = fitted(&skin, &own, &m);
            if size > layout.place.room {
                return Err("The file is too large.".into());
            }
            Ok((file.clone(), out))
        })
        .collect()
}

/// The stage files of a downloaded file (an archive, or one bare), and its pictures.
pub fn stages_in(name: &str, bytes: &[u8]) -> Result<Vec<ArchiveFile>, String> {
    let limits = ppo_mod_pack::archive::Limits { max_total: MAX_UNPACKED, ..Default::default() };
    let read = ppo_mod_pack::archive::read(bytes, name, &wanted, limits)?;
    Ok(read.entries.into_iter().map(|e| ArchiveFile { path: e.path, data: e.data }).collect())
}
