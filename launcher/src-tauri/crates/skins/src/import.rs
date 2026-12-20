//! Reading what a player imports (docs/design/skins-library.md §4): a costume file (`.pac`/`.pcs`)
//! or a `.zip` as skins are published (GameBanana's are mostly zips: a costume or several, often
//! one per game build, and their CSS portrait / battle portrait / stock icon PNGs).
//!
//! The archive is hostile data: sizes are checked before anything is unpacked, names are only
//! matched (never used as paths), and only stored and deflated entries are read.

use crate::extra_slots::Image;
use crate::fighters::{Fighter, FIGHTERS};
use ppo_dolphin_install::remote_zip::{crc32, parse_central_directory, ZipEntry};
use std::io::Read;

/// The largest archive read (a costume pack with HD portraits is tens of MB).
pub const MAX_ARCHIVE: u64 = 256 * 1024 * 1024;
/// The largest entry unpacked.
const MAX_ENTRY: u64 = 32 * 1024 * 1024;
/// The largest picture decoded (an HD portrait is 512x640).
const MAX_PIXELS: u64 = 2048 * 2048;

/// The files of an archive this cares about: costumes and pictures, unpacked.
pub struct ArchiveFile {
    pub path: String,
    pub data: Vec<u8>,
}

fn u16_at(b: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes([b[at], b[at + 1]]))
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// A zip's entries (central directory).
pub fn zip_entries(zip: &[u8]) -> Result<Vec<ZipEntry>, String> {
    let bad = || "The archive is damaged or not a zip.".to_string();
    if zip.len() < 22 || zip.len() as u64 > MAX_ARCHIVE {
        return Err(bad());
    }
    let from = zip.len().saturating_sub(22 + 65535);
    let eocd = (from..=zip.len() - 22)
        .rev()
        .find(|&i| u32_at(zip, i) == 0x0605_4b50)
        .ok_or_else(bad)?;
    let count = u16_at(zip, eocd + 10) as u64;
    let size = u32_at(zip, eocd + 12) as usize;
    let offset = u32_at(zip, eocd + 16) as usize;
    let dir = zip
        .get(offset..offset.checked_add(size).ok_or_else(bad)?)
        .ok_or_else(bad)?;
    parse_central_directory(dir, count).map_err(|e| e.message)
}

/// One entry's bytes, checked against its CRC.
pub fn zip_read(zip: &[u8], e: &ZipEntry) -> Result<Vec<u8>, String> {
    let bad = || format!("{} is damaged in the archive.", e.name);
    if e.size > MAX_ENTRY || e.compressed_size > MAX_ARCHIVE {
        return Err(format!("{} is too large.", e.name));
    }
    let at = usize::try_from(e.offset).map_err(|_| bad())?;
    if zip.len() < at + 30 || u32_at(zip, at) != 0x0403_4b50 {
        return Err(bad());
    }
    let start = at + 30 + u16_at(zip, at + 26) + u16_at(zip, at + 28);
    let end = start
        .checked_add(e.compressed_size as usize)
        .ok_or_else(bad)?;
    let raw = zip.get(start..end).ok_or_else(bad)?;
    let data = match e.method {
        0 => raw.to_vec(),
        8 => {
            let mut out = Vec::with_capacity(e.size as usize);
            flate2::read::DeflateDecoder::new(raw)
                .take(MAX_ENTRY + 1)
                .read_to_end(&mut out)
                .map_err(|_| bad())?;
            out
        }
        _ => {
            return Err(format!(
                "{} is packed in a way the launcher can't read.",
                e.name
            ))
        }
    };
    if data.len() as u64 != e.size || crc32(&data, 0) != e.crc32 {
        return Err(bad());
    }
    Ok(data)
}

/// The costume files and pictures of a zip (others skipped).
pub fn read_zip(zip: &[u8]) -> Result<Vec<ArchiveFile>, String> {
    let mut out = Vec::new();
    for e in zip_entries(zip)? {
        let low = e.name.to_lowercase();
        if e.name.ends_with('/')
            || !(low.ends_with(".pac") || low.ends_with(".pcs") || low.ends_with(".png"))
        {
            continue;
        }
        out.push(ArchiveFile {
            path: e.name.replace('\\', "/"),
            data: zip_read(zip, &e)?,
        });
    }
    Ok(out)
}

fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Stems of costume names that are not costumes (a fighter's moveset, motions, effects, alt models
/// for P+'s Hold Z / R, hats...).
const NOT_COSTUMES: [&str; 10] = [
    "",
    "motionetc",
    "motion",
    "etc",
    "spy",
    "dark",
    "fake",
    "entry",
    "result",
    "final",
];

/// The fighter a costume file name is of, and the rest of its name ("FitMarioGold.pac" -> Mario,
/// "Gold"). Kirby's hats ("FitKirbyDonkey06.pac") and a fighter's other files are not costumes.
pub fn costume_name(path: &str) -> Option<(&'static Fighter, String)> {
    let name = base_name(path);
    let low = name.to_lowercase();
    let stem = low
        .strip_suffix(".pac")
        .or_else(|| low.strip_suffix(".pcs"))?;
    let rest = stem.strip_prefix("fit")?;
    // The longest fighter name that starts it ("PokeLizardon", not "Poke...").
    let f = FIGHTERS
        .iter()
        .filter(|f| rest.starts_with(&f.name.to_lowercase()))
        .max_by_key(|f| f.name.len())?;
    let tail = &rest[f.name.len()..];
    if f.name == "Kirby"
        && FIGHTERS
            .iter()
            .any(|o| o.name != "Kirby" && tail.starts_with(&o.name.to_lowercase()))
    {
        return None;
    }
    if f.name == "Popo" && tail.starts_with("nana") {
        return None;
    }
    if NOT_COSTUMES.contains(&tail) || tail.starts_with("alt") || tail.starts_with("motion") {
        return None;
    }
    let original = &name[3 + f.name.len()..name.len() - 4];
    Some((f, original.to_string()))
}

/// The kind of picture a PNG of a skin pack is, by its name and folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureKind {
    Csp,
    Stock,
    Portrait,
}

fn picture_kind(path: &str) -> Option<PictureKind> {
    let low = path.to_lowercase();
    if !low.ends_with(".png") || low.contains("/hd/") || low.contains("_hd.") {
        return None;
    }
    let name = base_name(&low);
    let has = |words: &[&str]| {
        words.iter().any(|w| {
            name.contains(w) || low.contains(&format!("/{w}/")) || low.starts_with(&format!("{w}/"))
        })
    };
    if has(&["stc", "stock"]) {
        Some(PictureKind::Stock)
    } else if has(&["csp"]) {
        Some(PictureKind::Csp)
    } else if has(&["bp", "portrait", "battle"]) {
        Some(PictureKind::Portrait)
    } else {
        None
    }
}

/// A skin found in an import.
pub struct Found {
    pub fighter: &'static Fighter,
    /// The rest of the costume's file name ("Gold"); may be a number or empty.
    pub variant: String,
    /// The path in the archive (or the file's name).
    pub path: String,
    pub pac: Vec<u8>,
    pub csp: Option<Image>,
    pub stc: Option<Image>,
    pub bp: Option<Image>,
}

/// Decodes a PNG of any colour type to RGBA8.
pub fn decode_png(data: &[u8]) -> Result<Image, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let (w, h) = (reader.info().width, reader.info().height);
    if u64::from(w) * u64::from(h) > MAX_PIXELS || w == 0 || h == 0 {
        return Err("picture too large".into());
    }
    let mut buf = vec![0; reader.output_buffer_size().ok_or("picture too large")?];
    let frame = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let px = (w * h) as usize;
    let rgba = match frame.color_type {
        png::ColorType::Rgba => buf[..px * 4].to_vec(),
        png::ColorType::Rgb => buf[..px * 3]
            .chunks(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buf[..px * 2]
            .chunks(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Grayscale => buf[..px].iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err("palette picture not expanded".into()),
    };
    Ok(Image {
        width: w,
        height: h,
        rgba,
    })
}

/// Encodes RGBA8 as PNG.
pub fn encode_png(img: &Image) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, img.width, img.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(&img.rgba).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Words of a path that say which game build a costume is for: P+ first, then anything not
/// another build, then vBrawl / Brawl.
fn build_rank(path: &str) -> u8 {
    let low = path.to_lowercase();
    if low.contains("p+")
        || low.contains("project+")
        || low.contains("pplus")
        || low.contains("project plus")
        || low.contains("/pm")
        || low.starts_with("pm")
    {
        0
    } else if low.contains("vbrawl") || low.contains("brawl version") || low.contains("vanilla") {
        2
    } else {
        1
    }
}

fn words(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

/// The skins of an import: `files` (an archive's, or one file's), each costume once (the P+
/// version when the archive has one per build), with the pictures whose names match it (or the
/// only one of a kind when there is one costume).
pub fn find_skins(files: Vec<ArchiveFile>) -> Vec<Found> {
    let mut costumes: Vec<(&'static Fighter, String, ArchiveFile)> = Vec::new();
    let mut pictures: Vec<(PictureKind, ArchiveFile)> = Vec::new();
    for f in files {
        if let Some((fighter, variant)) = costume_name(&f.path) {
            costumes.push((fighter, variant, f));
        } else if let Some(kind) = picture_kind(&f.path) {
            pictures.push((kind, f));
        }
    }
    costumes.sort_by_key(|c| build_rank(&c.2.path));
    let mut found: Vec<Found> = Vec::new();
    for (fighter, variant, file) in costumes {
        if found
            .iter()
            .any(|f| std::ptr::eq(f.fighter, fighter) && words(&f.variant) == words(&variant))
        {
            continue;
        }
        found.push(Found {
            fighter,
            variant,
            path: file.path,
            pac: file.data,
            csp: None,
            stc: None,
            bp: None,
        });
    }
    let single = found.len() == 1;
    for (kind, file) in pictures {
        let name = words(base_name(&file.path).trim_end_matches(".png"));
        let pick = found
            .iter()
            .enumerate()
            .filter(|(_, f)| !f.variant.is_empty() && name.starts_with(&words(&f.variant)))
            .max_by_key(|(_, f)| f.variant.len())
            .map(|(i, _)| i)
            .or(if single { Some(0) } else { None });
        let Some(i) = pick else { continue };
        let target = &mut found[i];
        let Ok(img) = decode_png(&file.data) else {
            continue;
        };
        let slot = match kind {
            PictureKind::Csp => &mut target.csp,
            PictureKind::Stock => &mut target.stc,
            PictureKind::Portrait => &mut target.bp,
        };
        if slot.is_none() {
            *slot = Some(img);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn costume_names() {
        let n = |p: &str| costume_name(p).map(|(f, v)| (f.name, v));
        assert_eq!(
            n("P+ Versions/FitMarioGold.pac"),
            Some(("Mario", "Gold".into()))
        );
        assert_eq!(n("FitMarioXX.pcs"), Some(("Mario", "XX".into())));
        assert_eq!(
            n("FitPokeLizardon05.pac"),
            Some(("PokeLizardon", "05".into()))
        );
        assert_eq!(n("FitKirbyDonkey06.pac"), None);
        assert_eq!(n("FitKirby06.pac"), Some(("Kirby", "06".into())));
        assert_eq!(n("FitMarioMotionEtc.pac"), None);
        assert_eq!(n("FitMario.pac"), None);
        assert_eq!(n("FitMarioAltZ.pac"), None);
        assert_eq!(n("readme.txt"), None);
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        encode_png(&Image {
            width: w,
            height: h,
            rgba: vec![200; (w * h * 4) as usize],
        })
        .unwrap()
    }

    fn file(path: &str, data: Vec<u8>) -> ArchiveFile {
        ArchiveFile {
            path: path.into(),
            data,
        }
    }

    #[test]
    fn a_pack_of_several_matches_its_pictures() {
        let files = vec![
            file("vBrawl Versions/FitMarioGold.pac", vec![2]),
            file("P+ Versions/FitMarioGold.pac", vec![1]),
            file("P+ Versions/FitMarioMetal.pac", vec![3]),
            file("P+ Versions/FitMarioMetal64.pac", vec![4]),
            file("Cosmetics/CSP/Gold_CSP.png", png(128, 160)),
            file("Cosmetics/CSP/HD/Gold_CSP_HD.png", png(512, 640)),
            file("Cosmetics/CSP/Metal64_CSP.png", png(128, 160)),
            file("Cosmetics/CSP/Metal_CSP.png", png(128, 160)),
            file("Cosmetics/BP/Metal.png", png(48, 56)),
            file("Cosmetics/Stock/MetalS_STC.png", png(32, 32)),
        ];
        let found = find_skins(files);
        let v: Vec<(&str, &str, u8)> = found
            .iter()
            .map(|f| (f.fighter.name, f.variant.as_str(), f.pac[0]))
            .collect();
        assert_eq!(
            v,
            [
                ("Mario", "Gold", 1),
                ("Mario", "Metal", 3),
                ("Mario", "Metal64", 4)
            ]
        );
        let gold = &found[0];
        assert_eq!(gold.csp.as_ref().map(|i| i.width), Some(128));
        let metal = &found[1];
        assert!(metal.csp.is_some() && metal.bp.is_some() && metal.stc.is_some());
        assert!(found[2].csp.is_some() && found[2].bp.is_none());
    }

    #[test]
    fn one_costume_takes_any_picture() {
        let found = find_skins(vec![
            file("FitFoxXX.pcs", vec![1]),
            file("csp.png", png(128, 160)),
        ]);
        assert_eq!(found.len(), 1);
        assert!(found[0].csp.is_some());
    }

    #[test]
    fn reads_a_zip() {
        // A zip of one stored and one deflated entry, written by hand.
        let entries: [(&str, &[u8], bool); 2] = [
            ("FitMarioRed.pac", b"ARC\0 costume", false),
            ("dir/readme.txt", b"hello hello hello", true),
        ];
        let mut zip = Vec::new();
        let mut central = Vec::new();
        for (name, data, deflate) in entries {
            let stored = if deflate {
                let mut e =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                std::io::Write::write_all(&mut e, data).unwrap();
                e.finish().unwrap()
            } else {
                data.to_vec()
            };
            let method: u16 = if deflate { 8 } else { 0 };
            let offset = zip.len() as u32;
            let crc = crc32(data, 0);
            let mut local = vec![0u8; 30];
            local[..4].copy_from_slice(&0x0403_4b50u32.to_le_bytes());
            local[8..10].copy_from_slice(&method.to_le_bytes());
            local[14..18].copy_from_slice(&crc.to_le_bytes());
            local[18..22].copy_from_slice(&(stored.len() as u32).to_le_bytes());
            local[22..26].copy_from_slice(&(data.len() as u32).to_le_bytes());
            local[26..28].copy_from_slice(&(name.len() as u16).to_le_bytes());
            zip.extend_from_slice(&local);
            zip.extend_from_slice(name.as_bytes());
            zip.extend_from_slice(&stored);
            let mut c = vec![0u8; 46];
            c[..4].copy_from_slice(&0x0201_4b50u32.to_le_bytes());
            c[10..12].copy_from_slice(&method.to_le_bytes());
            c[16..20].copy_from_slice(&crc.to_le_bytes());
            c[20..24].copy_from_slice(&(stored.len() as u32).to_le_bytes());
            c[24..28].copy_from_slice(&(data.len() as u32).to_le_bytes());
            c[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
            c[42..46].copy_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(&c);
            central.extend_from_slice(name.as_bytes());
        }
        let dir_at = zip.len() as u32;
        zip.extend_from_slice(&central);
        let mut end = vec![0u8; 22];
        end[..4].copy_from_slice(&0x0605_4b50u32.to_le_bytes());
        end[8..10].copy_from_slice(&2u16.to_le_bytes());
        end[10..12].copy_from_slice(&2u16.to_le_bytes());
        end[12..16].copy_from_slice(&(central.len() as u32).to_le_bytes());
        end[16..20].copy_from_slice(&dir_at.to_le_bytes());
        zip.extend_from_slice(&end);

        let entries = zip_entries(&zip).unwrap();
        assert_eq!(zip_read(&zip, &entries[1]).unwrap(), b"hello hello hello");
        let files = read_zip(&zip).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].data, b"ARC\0 costume");
        let mut broken = zip.clone();
        broken[31 + "FitMarioRed.pac".len()] ^= 1;
        assert!(read_zip(&broken).is_err());
    }
}
