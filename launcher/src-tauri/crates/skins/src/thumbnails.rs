//! Thumbnails of library skins (docs/design/skins-library.md §5): the game draws the fighter, standing,
//! in the preview Dolphin on a stage whose models draw nothing, and the picture is keyed on the
//! empty background into a PNG with transparency, kept in a cache of a fixed size.
//!
//! Here: the stage that draws nothing (its models' draw lists emptied, its collision and
//! everything else as it was, so the fighter stands where it always does), the key, the cache and
//! the frames of the live view (thumbnail_service.rs drives the Dolphin).

use ppo_brawl_assets::formats::arc::is_arc;
use ppo_brawl_assets::formats::brres::read_resource_group;
use ppo_brawl_assets::formats::lz77::{compress_lz77, decompress, detect_compression};
use ppo_brawl_assets::js::{read_i32be, read_u16be, read_u32be};

use crate::card_overlay::CardFile;
use crate::costume_check::unpack;
use crate::extra_slots::Image;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use std::path::{Path, PathBuf};

/// NW4R's draw-list byte code: return (the end of the list).
const RETURN: u8 = 0x01;

/// The MDL0s of a BRRES at `at` of `buf`: their offsets.
pub(crate) fn models(buf: &[u8], at: usize) -> Vec<usize> {
    let Ok(root) = read_u16be(buf, (at + 0x0C) as i64) else { return Vec::new() };
    let root = (at + root as usize) as i64;
    let mut out = Vec::new();
    for folder in read_resource_group(buf, root + 8).unwrap_or_default() {
        for f in read_resource_group(buf, folder.data_offset).unwrap_or_default() {
            if let Ok(m) = usize::try_from(f.data_offset) {
                if buf.get(m..m + 4) == Some(b"MDL0") {
                    out.push(m);
                }
            }
        }
    }
    out
}

/// Empties the model's DrawOpa and DrawXlu lists (section 0, Definitions): it loads and animates
/// as before and draws nothing. Answers how many lists it emptied.
fn blank_model(buf: &mut [u8], at: usize) -> usize {
    let Ok(version) = read_u32be(buf, at as i64 + 8) else { return 0 };
    if !(8..=11).contains(&version) {
        return 0;
    }
    let Ok(defs) = read_i32be(buf, at as i64 + 0x10) else { return 0 };
    if defs <= 0 {
        return 0;
    }
    let group = at as i64 + defs as i64;
    let mut emptied = 0;
    for e in read_resource_group(buf, group).unwrap_or_default() {
        if e.name == "DrawOpa" || e.name == "DrawXlu" {
            if let Some(b) = usize::try_from(e.data_offset).ok().and_then(|o| buf.get_mut(o)) {
                *b = RETURN;
                emptied += 1;
            }
        }
    }
    emptied
}

/// Makes the models of a BRRES draw nothing; they load and animate as before.
pub fn blank_models(bres: &mut [u8]) -> usize {
    models(bres, 0).into_iter().map(|m| blank_model(bres, m)).sum()
}

/// An ARC whose models draw nothing, and how many lists that emptied. Entries without models are
/// kept as they are; the others are packed again if they were.
fn blank_arc(buf: &[u8], depth: u32) -> (Vec<u8>, usize) {
    let Ok(count) = read_u16be(buf, 6) else { return (buf.to_vec(), 0) };
    let mut out = buf[..0x40.min(buf.len())].to_vec();
    let mut emptied = 0;
    let mut off = 0x40;
    for _ in 0..count {
        let Ok(size) = read_i32be(buf, off as i64 + 4) else { return (buf.to_vec(), 0) };
        let data = off + 0x20;
        if size < 0 || data + size as usize > buf.len() {
            return (buf.to_vec(), 0);
        }
        let (entry, n) = blank_entry(&buf[data..data + size as usize], depth + 1);
        emptied += n;
        let mut header = buf[off..data].to_vec();
        header[4..8].copy_from_slice(&(entry.len() as u32).to_be_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(&entry);
        out.resize(out.len().div_ceil(0x20) * 0x20, 0);
        off = (data + size as usize).div_ceil(0x20) * 0x20;
    }
    (out, emptied)
}

fn blank_entry(data: &[u8], depth: u32) -> (Vec<u8>, usize) {
    if depth > 4 {
        return (data.to_vec(), 0);
    }
    let packed = detect_compression(data);
    let raw = if data.starts_with(b"bres") || is_arc(data) {
        data.to_vec()
    } else if packed.is_some() {
        match decompress(data) {
            Ok(raw) => raw,
            Err(_) => return (data.to_vec(), 0),
        }
    } else {
        return (data.to_vec(), 0);
    };
    let (blank, emptied) = if raw.starts_with(b"bres") {
        let mut raw = raw;
        let emptied = blank_models(&mut raw);
        (raw, emptied)
    } else if is_arc(&raw) {
        blank_arc(&raw, depth)
    } else {
        (raw, 0)
    };
    if emptied == 0 {
        (data.to_vec(), 0)
    } else if packed.is_some() && !(data.starts_with(b"bres") || is_arc(data)) {
        // Packed again: the game reads the stage file into a buffer sized for it (Smashville
        // unpacked, 5.6 MB in place of 1.9, never got to the match).
        (compress_lz77(&blank, true), emptied)
    } else {
        (blank, emptied)
    }
}

/// A stage file (.pac) whose models draw nothing, and how many draw lists it emptied.
pub fn blank_stage(file: &[u8]) -> Result<(Vec<u8>, usize), String> {
    let buf = unpack(file).map_err(|_| "not a stage file".to_string())?;
    Ok(blank_arc(&buf, 0))
}

/// The stage thumbnails are drawn on (preview_replay.rs' stage, Smashville): P+ loads one of its
/// files by the clock, so all of them.
pub const THUMB_STAGE_FILES: &str = "STGSMASHVILLE";

/// The card files that make the thumbnails' stage draw nothing.
pub fn blank_stage_files(vol: &Fat32Volume, root: &str) -> Result<Vec<CardFile>, String> {
    let dir = format!("{root}/pf/stage/melee");
    let entry = vol.lookup(&dir).map_err(|e| e.to_string())?.ok_or("no stages on the card")?;
    let mut out = Vec::new();
    for e in vol.list_dir(entry.first_cluster).map_err(|e| e.to_string())? {
        // (Its clock's files; not the ones a held button picks.)
        let name = e.name.to_uppercase();
        if !name.starts_with(THUMB_STAGE_FILES) || !name[THUMB_STAGE_FILES.len()..].starts_with("_0") {
            continue;
        }
        let path = format!("{dir}/{}", e.name);
        let data = vol.read_file(&path).map_err(|e| e.to_string())?;
        let (data, emptied) = blank_stage(&data)?;
        if emptied == 0 {
            return Err(format!("{path}: no models"));
        }
        out.push(CardFile { path, data });
    }
    Ok(out)
}

/// A thumbnail's size: a fighter standing, fitted, its feet on the bottom edge's margin.
pub const THUMB_WIDTH: u32 = 192;
pub const THUMB_HEIGHT: u32 = 240;
const MARGIN: u32 = 4;
/// The background Dolphin clears to (`"previewKey"`): magenta, the colour fighters have least of.
pub const KEY: [u8; 3] = [0xFF, 0x00, 0xFF];
/// Distances from the key (RGB): nearer than this is background, farther than SOLID the fighter,
/// between them an edge (the game's anti-aliasing and the picture's filtering blend the two).
const CLEAR: f32 = 60.0;
const SOLID: f32 = 140.0;
/// The rows the HUD covers (the timer above, the damage below), as parts of the picture's height.
const HUD_TOP: f32 = 0.16;
const HUD_BOTTOM: f32 = 0.80;
/// Fewer of the fighter's pixels than this: nothing usable was drawn.
const MIN_PIXELS: usize = 300;

/// The fighter keyed out of a live-view frame.
pub(crate) struct Cut {
    /// The frame, its colours premultiplied by the coverage: the key taken out of the blend.
    pub image: Image,
    /// The box of what is the fighter's (its corners, within).
    pub area: Area,
}

pub(crate) type Area = (usize, usize, usize, usize);

/// Keys the fighter out of a frame (RGBA, the background [`KEY`]). `None`: no fighter is in it. `one`: only its
/// highest part of some size, and not what floats around it (a head drawn alone, over Charizard's tail flame).
pub(crate) fn cut_out(frame: &Image, one: bool) -> Option<Cut> {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let (top, bottom) = ((h as f32 * HUD_TOP) as usize, (h as f32 * HUD_BOTTOM) as usize);
    let mut alpha = vec![0f32; w * h];
    let mut rgba = vec![0u8; w * h * 4];
    for i in top * w..bottom * w {
        let p = &frame.rgba[i * 4..i * 4 + 3];
        let d = (0..3).map(|c| (f32::from(p[c]) - f32::from(KEY[c])).powi(2)).sum::<f32>().sqrt();
        let a = ((d - CLEAR) / (SOLID - CLEAR)).clamp(0.0, 1.0);
        alpha[i] = a;
        for c in 0..3 {
            rgba[i * 4 + c] = (f32::from(p[c]) - (1.0 - a) * f32::from(KEY[c])).clamp(0.0, 255.0 * a).round() as u8;
        }
        rgba[i * 4 + 3] = (a * 255.0).round() as u8;
    }
    let parts = parts(&alpha, w, h);
    let largest = parts.iter().map(Vec::len).max()?;
    let least = if one { largest / 6 } else { largest.div_ceil(50) };
    let mut kept: Vec<&Vec<usize>> = parts.iter().filter(|p| p.len() >= least).collect();
    if one {
        // (They come in the order of their first pixels, row by row.)
        kept.truncate(1);
    }
    if kept.iter().map(|p| p.len()).sum::<usize>() < MIN_PIXELS {
        return None;
    }
    let mut b = (usize::MAX, usize::MAX, 0, 0);
    for (x, y) in kept.iter().flat_map(|p| p.iter()).map(|i| (i % w, i / w)) {
        b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
    }
    if one {
        // Its own pixels, and the soft edge around them.
        let mut own = vec![false; w * h];
        for (x, y) in kept[0].iter().map(|i| (i % w, i / w)) {
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                own[ny * w + x.saturating_sub(1)..=ny * w + (x + 1).min(w - 1)].fill(true);
            }
        }
        for (p, _) in rgba.chunks_exact_mut(4).zip(own).filter(|(_, own)| !own) {
            p.fill(0);
        }
    }
    Some(Cut {
        image: Image { width: frame.width, height: frame.height, rgba },
        area: (b.0.saturating_sub(1), b.1.saturating_sub(1), (b.2 + 1).min(w - 1), (b.3 + 1).min(h - 1)),
    })
}

/// Premultiplied colours made straight. An edge keeps none of the key's colour (red and blue both over green,
/// magenta's spill).
pub(crate) fn straight(img: &mut Image) {
    for p in img.rgba.chunks_exact_mut(4) {
        let a = p[3];
        if a == 0 {
            p.fill(0);
            continue;
        }
        for c in &mut p[..3] {
            *c = ((u32::from(*c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8;
        }
        if a < 255 {
            let spill = p[0].min(p[2]).saturating_sub(p[1]);
            p[0] -= spill;
            p[2] -= spill;
        }
    }
}

/// The fighter keyed out of a live-view frame (RGBA, the background [`KEY`]): fitted into a
/// [`THUMB_WIDTH`] x [`THUMB_HEIGHT`] picture with transparency, its feet at the bottom. `None`
/// when no fighter is in it.
pub fn key_frame(frame: &Image) -> Option<Image> {
    let Cut { image, area: (x0, y0, x1, y1) } = cut_out(frame, false)?;
    // The box, premultiplied, scaled to fit, then straight alpha again.
    let (bw, bh) = (x1 - x0 + 1, y1 - y0 + 1);
    let row = image.width as usize * 4;
    let rgba = (y0..=y1).flat_map(|y| &image.rgba[y * row + x0 * 4..y * row + (x1 + 1) * 4]).copied().collect();
    let crop = Image { width: bw as u32, height: bh as u32, rgba };
    let room = ((THUMB_WIDTH - 2 * MARGIN) as f32, (THUMB_HEIGHT - 2 * MARGIN) as f32);
    let scale = (room.0 / bw as f32).min(room.1 / bh as f32).min(2.0);
    let (sw, sh) = (((bw as f32 * scale).round() as u32).max(1), ((bh as f32 * scale).round() as u32).max(1));
    let mut scaled = if scale < 0.5 { crop.resized(sw * 2, sh * 2).resized(sw, sh) } else { crop.resized(sw, sh) };
    straight(&mut scaled);
    let mut out = Image { width: THUMB_WIDTH, height: THUMB_HEIGHT, rgba: vec![0; (THUMB_WIDTH * THUMB_HEIGHT * 4) as usize] };
    let (ox, oy) = ((THUMB_WIDTH - sw) / 2, THUMB_HEIGHT - MARGIN - sh);
    for y in 0..sh {
        let from = (y * sw * 4) as usize;
        let to = (((oy + y) * THUMB_WIDTH + ox) * 4) as usize;
        out.rgba[to..to + sw as usize * 4].copy_from_slice(&scaled.rgba[from..from + sw as usize * 4]);
    }
    Some(out)
}

/// The 8-connected parts of the coverage that are at least half covered. (The fighter is every part that is not a
/// speck, a 50th of the largest: props apart from the body stay.)
fn parts(alpha: &[f32], w: usize, h: usize) -> Vec<Vec<usize>> {
    let mut seen = vec![false; w * h];
    let mut parts = Vec::new();
    for start in 0..w * h {
        if seen[start] || alpha[start] < 0.5 {
            continue;
        }
        seen[start] = true;
        let mut part = vec![start];
        let mut next = 0;
        while let Some(&i) = part.get(next) {
            next += 1;
            let (x, y) = (i % w, i / w);
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = ny * w + nx;
                    if !seen[j] && alpha[j] >= 0.5 {
                        seen[j] = true;
                        part.push(j);
                    }
                }
            }
        }
        parts.push(part);
    }
    parts
}

/// The thumbnails on disk: `<sha256>.png` each, the least recently used going first once they
/// take more than `max_bytes`.
pub struct ThumbCache {
    dir: PathBuf,
    max_bytes: u64,
}

/// The cache's size: about 1,000 thumbnails (30 KB each).
pub const CACHE_BYTES: u64 = 32 * 1024 * 1024;

impl ThumbCache {
    pub fn new(dir: impl Into<PathBuf>, max_bytes: u64) -> ThumbCache {
        ThumbCache { dir: dir.into(), max_bytes }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, key: &str) -> Option<PathBuf> {
        (key.len() <= 64 && !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| self.dir.join(format!("{key}.png")))
    }

    /// A thumbnail (PNG), now the most recently used.
    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        let path = self.path(key)?;
        let data = std::fs::read(&path).ok()?;
        if let Ok(f) = std::fs::File::options().write(true).open(&path) {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
        Some(data)
    }

    pub fn put(&self, key: &str, png: &[u8]) -> Result<(), String> {
        let path = self.path(key).ok_or("bad key")?;
        ppo_common::fs_stat::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("png.tmp");
        std::fs::write(&tmp, png).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
        self.trim();
        Ok(())
    }

    pub fn remove(&self, key: &str) {
        if let Some(path) = self.path(key) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Takes the least recently used out until the rest fit.
    pub fn trim(&self) {
        let Ok(dir) = std::fs::read_dir(&self.dir) else { return };
        let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = dir
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "png"))
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                Some((m.modified().ok()?, m.len(), e.path()))
            })
            .collect();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        files.sort();
        for (_, len, path) in files {
            if total <= self.max_bytes {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= len;
            }
        }
    }
}

/// The live view's stream (`multipart/x-mixed-replace` JPEG parts): the next whole part in `buf`,
/// taken out of it.
pub fn take_part(buf: &mut Vec<u8>) -> Option<Vec<u8>> {
    const LENGTH: &[u8] = b"Content-Length: ";
    let at = buf.windows(LENGTH.len()).position(|w| w == LENGTH)?;
    let eol = at + buf[at..].windows(2).position(|w| w == b"\r\n")?;
    let len: usize = std::str::from_utf8(&buf[at + LENGTH.len()..eol]).ok()?.trim().parse().ok()?;
    let start = eol + buf[eol..].windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    if buf.len() < start + len {
        return None;
    }
    let part = buf[start..start + len].to_vec();
    buf.drain(..start + len);
    Some(part)
}

/// A JPEG decoded to RGBA.
pub fn decode_jpeg(data: &[u8]) -> Result<Image, String> {
    let run = || -> std::io::Result<Image> {
        let decompress = mozjpeg::Decompress::new_mem(data)?;
        let mut started = decompress.rgba()?;
        let (width, height) = (started.width() as u32, started.height() as u32);
        let rgba: Vec<u8> = started.read_scanlines()?;
        started.finish()?;
        Ok(Image { width, height, rgba })
    };
    // (mozjpeg reports a broken file by unwinding.)
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(Ok(img)) if img.rgba.len() == (img.width * img.height * 4) as usize => Ok(img),
        Ok(Ok(_)) => Err("a JPEG of the wrong size".into()),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("not a JPEG".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::costume_check::testing::{brres_with_model, mdl0};
    use ppo_brawl_assets::formats::arc::{build_arc, ArcBuildFile};
    use ppo_brawl_assets::js::put_i32be;

    #[test]
    fn a_stage_draws_nothing() {
        // A model with two draw lists (section 0): its group at the end, names after it.
        let mut m = mdl0(&[("TopN", -1, 1.0)]);
        let group = m.len();
        let names = group + 8 + 3 * 16;
        let lists = names + 16;
        m.resize(lists + 8, 0);
        put_i32be(&mut m, 2, group + 4);
        for (i, name) in ["DrawOpa", "DrawXlu"].iter().enumerate() {
            let e = group + 8 + (i + 1) * 16;
            m[names + i * 8..names + i * 8 + name.len()].copy_from_slice(name.as_bytes());
            put_i32be(&mut m, (names + i * 8 - group) as i32, e + 8);
            put_i32be(&mut m, (lists + i * 4 - group) as i32, e + 12);
            m[lists + i * 4] = 0x04; // (draw: material, object, bone, priority)
        }
        put_i32be(&mut m, group as i32, 0x10);
        let len = m.len() as u32;
        m[4..8].copy_from_slice(&len.to_be_bytes());
        let brres = brres_with_model(&m);
        let stage = build_arc("STGTEST", &[ArcBuildFile { r#type: 2, file_index: 0, data: &brres }]);

        let (blank, emptied) = blank_stage(&stage).unwrap();
        assert_eq!(emptied, 2);
        assert_eq!(blank.len(), stage.len());
        // (The same inside a packed ARC inside the ARC, as Smashville is: packed again.)
        let packed = ppo_brawl_assets::formats::lz77::compress_lz77(&stage, true);
        let outer = build_arc("STG", &[ArcBuildFile { r#type: 1, file_index: 0, data: &packed }]);
        let (nested, n) = blank_stage(&outer).unwrap();
        assert_eq!(n, 2);
        let inner = &nested[0x60..0x60 + u32::from_be_bytes(nested[0x44..0x48].try_into().unwrap()) as usize];
        assert_eq!(decompress(inner).unwrap(), blank);
        let changed: Vec<usize> = (0..stage.len()).filter(|&i| stage[i] != blank[i]).collect();
        assert_eq!(changed.len(), 2, "only the lists' first bytes");
        assert!(changed.iter().all(|&i| blank[i] == RETURN));
        assert!(blank_stage(b"not a stage").is_err());
    }
    fn frame_with(w: u32, h: u32, body: (u32, u32, u32, u32), colour: [u8; 3]) -> Image {
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let inside = x >= body.0 && x < body.2 && y >= body.1 && y < body.3;
                let c = if inside { colour } else { KEY };
                rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        Image { width: w, height: h, rgba }
    }

    #[test]
    fn keys_the_fighter_out() {
        // A dark fighter (Game & Watch's black stays) 60 x 130 in a 320 x 240 frame.
        let frame = frame_with(320, 240, (130, 50, 190, 180), [10, 10, 10]);
        let t = key_frame(&frame).unwrap();
        assert_eq!((t.width, t.height), (THUMB_WIDTH, THUMB_HEIGHT));
        let at = |x: u32, y: u32| &t.rgba[((y * t.width + x) * 4) as usize..((y * t.width + x) * 4 + 4) as usize];
        // Corners clear, the middle the fighter's colour, the feet on the margin.
        assert_eq!(at(0, 0)[3], 0);
        assert_eq!(at(THUMB_WIDTH / 2, THUMB_HEIGHT / 2), &[10, 10, 10, 255]);
        let lowest = (0..THUMB_HEIGHT).rev().find(|&y| at(THUMB_WIDTH / 2, y)[3] > 0).unwrap();
        assert!(lowest >= THUMB_HEIGHT - MARGIN - 2, "{lowest}");
        // Fitted: the taller side fills the room.
        let rows = (0..THUMB_HEIGHT).filter(|&y| at(THUMB_WIDTH / 2, y)[3] > 0).count() as u32;
        assert!(rows >= THUMB_HEIGHT - 2 * MARGIN - 4, "{rows}");
    }

    #[test]
    fn one_part_is_the_highest_of_some_size() {
        // A head, a larger flame lower down, and a speck above both.
        let mut frame = frame_with(320, 240, (100, 70, 140, 110), [40, 200, 60]);
        for (x0, y0, x1, y1) in [(200, 120, 260, 180), (110, 50, 114, 54)] {
            for i in (y0..y1).flat_map(|y| (x0..x1).map(move |x| (y * 320 + x) * 4)) {
                frame.rgba[i..i + 3].copy_from_slice(&[30, 30, 200]);
            }
        }
        let cut = cut_out(&frame, true).unwrap();
        assert_eq!(cut.area, (99, 69, 140, 110));
        assert_eq!(cut.image.rgba[(150 * 320 + 230) * 4 + 3], 0, "the flame is gone");
        assert!(cut_out(&frame, false).unwrap().area.2 > 250);
    }

    #[test]
    fn an_edge_pixel_is_partly_covered() {
        // A column 80 % key, 20 % fighter beside the fighter: kept, partly transparent.
        let mut frame = frame_with(320, 240, (100, 60, 220, 180), [40, 200, 60]);
        for y in 60..180 {
            let i = ((y * 320 + 99) * 4) as usize;
            frame.rgba[i..i + 3].copy_from_slice(&[212, 40, 216]);
        }
        let t = key_frame(&frame).unwrap();
        let row = THUMB_HEIGHT / 2;
        let alphas: Vec<u8> = (0..THUMB_WIDTH).map(|x| t.rgba[((row * THUMB_WIDTH + x) * 4 + 3) as usize]).collect();
        let first = alphas.iter().position(|&a| a > 0).unwrap();
        assert!(alphas[first] < 255, "the edge is soft: {:?}", &alphas[first..first + 4]);
        assert_eq!(alphas[first + 4], 255);
    }

    #[test]
    fn nothing_drawn_is_no_thumbnail() {
        let frame = frame_with(320, 240, (0, 0, 0, 0), [0, 0, 0]);
        assert!(key_frame(&frame).is_none());
        // The HUD's rows are not the fighter.
        let hud = frame_with(320, 240, (0, 220, 320, 240), [250, 250, 250]);
        assert!(key_frame(&hud).is_none());
    }

    #[test]
    fn the_cache_keeps_the_recently_used() {
        let dir = std::env::temp_dir().join(format!("ppo-thumbs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = ThumbCache::new(&dir, 250);
        cache.put("aa", &[1; 100]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        cache.put("bb", &[2; 100]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(cache.get("aa").is_some()); // (now the newer)
        std::thread::sleep(std::time::Duration::from_millis(20));
        cache.put("cc", &[3; 100]).unwrap();
        assert!(cache.get("bb").is_none(), "the least recently used went");
        assert_eq!(cache.get("aa").unwrap(), vec![1; 100]);
        assert!(cache.get("cc").is_some());
        assert!(cache.get("../x").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_the_streams_parts() {
        let mut buf = b"HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=f\r\n\r\n--f\r\nContent-Type: image/jpeg\r\nContent-Length: 3\r\n\r\nabc\r\n--f\r\nContent-Type: image/jpeg\r\nContent-Length: 4\r\n\r\nde".to_vec();
        assert_eq!(take_part(&mut buf).unwrap(), b"abc");
        assert!(take_part(&mut buf).is_none());
        buf.extend_from_slice(b"fg\r\n");
        assert_eq!(take_part(&mut buf).unwrap(), b"defg");
        assert!(decode_jpeg(b"not a jpeg").is_err());
    }
}
