//! The packaging tool's costume part (docs/design/skins-library.md §10): what is checked for a
//! costume to be safe online, and the bundle one becomes. The same code runs for a player's import
//! (the library's "online" mark), for an admin's Approve (the catalog bundle) and in `brawl-pack`,
//! the command line tool (`src/bin/brawl_pack.rs`).
//!
//! A costume is [`Verdict::Safe`] when it passes the checks the catalog's server and every receiving
//! launcher run (`skin_check`, the same source):
//! - the file within what online play loads (the Network heap's largest stock costume), unpacked
//!   within the largest stock costume of that fighter on the card;
//! - LZ77, ARC, BRRES and MDL0 in bounds;
//! - exactly the skeleton of the stock costume it stands in for: bone names, parents and bind pose
//!   drive where hitboxes are, so a different skeleton plays differently on this machine alone.
//!
//! A costume the game loads but that fails the size or skeleton checks is [`Verdict::OfflineOnly`].
//! Damaged ones are [`Verdict::Refused`]. A costume shipped unpacked (a plain ARC) is packed with
//! LZ77 first, as the game's own are: most then fit.

use crate::costume_check::{fits, read_costume};
use crate::costume_slots::costume_file_path;
use crate::extra_slots::{read_fighter, Image, PPLUS_ROOT};
use crate::fighters::{by_cosmetic, Fighter};
use crate::import::{encode_png, find_skins, ArchiveFile, Found};
use crate::sync::check::Stock;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_mod_pack::archive::{self, Format, Skipped};
use ppo_mod_pack::bundle::{self, BundleFile};
use ppo_mod_pack::sources::SourceRef;
use ppo_mod_pack::verify::{is_dolphin_texture, Finding, Kind, Report, Verdict};
use serde_json::{json, Value};
use std::time::Instant;

/// The tool's name and version in a bundle's check report.
pub const TOOL: &str = "brawl-pack 1";

/// What an archive's entries are read for: costumes and their pictures.
pub fn wanted(path: &str, _size: u64) -> bool {
    let low = path.to_lowercase();
    low.ends_with(".pac") || low.ends_with(".pcs") || (low.ends_with(".png") && !is_dolphin_texture(path))
}

fn is_plain_arc(pac: &[u8]) -> bool {
    pac.starts_with(b"ARC\0")
}

/// The costume as the bundle and the library keep it: LZ77-packed (type 0x11, as Project+'s own).
pub fn packed_costume(pac: &[u8]) -> Vec<u8> {
    if is_plain_arc(pac) {
        ppo_brawl_assets::formats::lz77::compress_lz77(pac, true)
    } else {
        pac.to_vec()
    }
}

/// The CSS slot a costume stands in for: the slot that loads its file number when its name has one
/// (`FitMario05.pac`), else the first.
pub fn base_slot_for(vol: Option<&Fat32Volume>, fighter: &Fighter, variant: &str) -> u32 {
    let Ok(no) = variant.trim().parse::<u32>() else {
        return 0;
    };
    vol.and_then(|v| read_fighter(v, PPLUS_ROOT, u32::from(fighter.kind)).ok())
        .and_then(|f| f.list.iter().position(|p| u32::from(p.1) == no))
        .map_or(0, |s| s as u32)
}

/// Checks `pac` (as packed by [`packed_costume`]) of `fighter` standing in for `base_slot`.
/// `stock`: the build's costumes (None: no card here, so not provably safe).
pub fn verify_costume(pac: &[u8], path: &str, fighter: &Fighter, base_slot: u32, stock: Option<&dyn Stock>) -> Report {
    let mut r = Report::new(Kind::Costume, path);
    r.fact("stored", pac.len());
    r.fact("fighter", fighter.cosmetic);
    r.fact("baseSlot", base_slot);
    let cosmetic = fighter.cosmetic;
    // Global bounds first: what no machine would load online.
    let costume = match skin_check::check_costume(pac) {
        Ok(c) => c,
        Err(skin_check::Refusal::TooLarge(_) | skin_check::Refusal::UnpackedTooLarge(_)) => {
            // Too large for online play; offline the game loads what fits the fighter's memory.
            match read_costume(pac) {
                Ok(c) if fits(c.unpacked.len() as u64, 0) => {
                    r.fact("unpacked", c.unpacked.len());
                    r.find(Finding::new("tooLarge", format!("{} bytes ({} unpacked)", pac.len(), c.unpacked.len()), Verdict::OfflineOnly));
                }
                Ok(c) => r.find(Finding::new("tooLarge", format!("{} bytes unpacked", c.unpacked.len()), Verdict::Refused)),
                Err(e) => r.find(Finding::new("structure", e, Verdict::Refused)),
            }
            return r;
        }
        Err(e) => {
            // What the online checks refuse but the game reads (a model's lists past its declared
            // size, as some tools write them) is the player's to play offline.
            let offline = read_costume(pac).is_ok_and(|c| fits(c.unpacked.len() as u64, 0));
            r.find(Finding::new("structure", e.to_string(), if offline { Verdict::OfflineOnly } else { Verdict::Refused }));
            return r;
        }
    };
    r.fact("unpacked", costume.unpacked);
    r.fact("models", costume.models.len());
    r.fact("bones", costume.models.first().map_or(0, |m| m.bones));
    let Some(stock) = stock else {
        r.find(Finding::new("noCard", "no Project+ card to check the skeleton against", Verdict::OfflineOnly));
        return r;
    };
    match stock.fighter_max_unpacked(cosmetic) {
        Ok(max) if costume.unpacked > max => {
            r.find(Finding::new("tooLarge", format!("unpacks to {} bytes, this fighter's largest is {max}", costume.unpacked), Verdict::OfflineOnly))
        }
        Ok(_) => {}
        Err(e) => r.find(Finding::new("noCard", e, Verdict::OfflineOnly)),
    }
    match stock.base(cosmetic, u8::try_from(base_slot).unwrap_or(0)) {
        Ok(base) => {
            if let Err(e) = skin_check::same_skeletons(&costume, &base) {
                r.find(Finding::new("skeleton", e, Verdict::OfflineOnly));
            }
        }
        Err(e) => r.find(Finding::new("noCard", e, Verdict::OfflineOnly)),
    }
    r
}

/// The costume as it is kept and bundled, and its report: [`packed_costume`], checked, and when only
/// float noise and recomputed flags keep its skeleton from the stock one's, aligned with it
/// ([`crate::align`]) and checked again (finding "aligned", facts "alignedBones", "moved", "turned").
pub fn prepare_costume(raw: &[u8], path: &str, fighter: &Fighter, base_slot: u32, stock: Option<&dyn Stock>) -> (Vec<u8>, Report) {
    let costume = packed_costume(raw);
    let report = verify_costume(&costume, path, fighter, base_slot, stock);
    let skeleton_only = report.findings.iter().all(|f| f.code == "skeleton") && !report.findings.is_empty();
    let (Some(stock), true) = (stock, skeleton_only) else {
        return (costume, report);
    };
    let aligned = (|| {
        let base = stock.base(fighter.cosmetic, u8::try_from(base_slot).ok()?).ok()?;
        let skin = skin_check::check_costume(&costume).ok()?;
        let arc = crate::costume_check::unpack(&costume).ok()?;
        crate::align::align_skeleton(&arc, &skin, &base)
    })();
    let Some(a) = aligned else {
        return (costume, report);
    };
    let packed = ppo_brawl_assets::formats::lz77::compress_lz77(&a.arc, true);
    let mut again = verify_costume(&packed, path, fighter, base_slot, Some(stock));
    if again.verdict != Verdict::Safe {
        return (costume, report);
    }
    again.find(Finding::new("aligned", format!("{} bones set to the stock costume's", a.bones), Verdict::Safe));
    again.fact("alignedBones", a.bones);
    again.fact("moved", a.moved);
    again.fact("turned", a.turned);
    (packed, again)
}

/// A picture as the bundle keeps it: at the size the game shows it (`w` x `h` at most, never
/// enlarged), PNG.
fn picture(img: &Image, w: u32, h: u32) -> Option<Vec<u8>> {
    let scale = (w as f32 / img.width as f32).min(h as f32 / img.height as f32).min(1.0);
    let (sw, sh) = (((img.width as f32 * scale).round() as u32).max(1), ((img.height as f32 * scale).round() as u32).max(1));
    encode_png(&img.resized(sw, sh)).ok()
}

/// What the person packing adds: the catalog entry's name and credit.
#[derive(Clone, Debug, Default)]
pub struct PackInfo {
    pub name: Option<String>,
    pub author: Option<String>,
    /// A thumbnail already rendered (PNG), when the launcher made one.
    pub thumb: Option<Vec<u8>>,
}

/// One costume of a mod, checked and (when safe) bundled.
pub struct PackedCostume {
    pub report: Report,
    pub fighter: &'static Fighter,
    pub base_slot: u32,
    pub variant: String,
    pub name: String,
    /// The costume file as bundled (LZ77-packed).
    pub costume: Vec<u8>,
    pub manifest: Value,
    /// The bundle, for a [`Verdict::Safe`] costume.
    pub bundle: Option<Vec<u8>>,
    pub found: Found,
}

/// A whole mod packed.
pub struct Packed {
    pub formats: Vec<Format>,
    pub costumes: Vec<PackedCostume>,
    pub skipped: Vec<Skipped>,
    /// Dolphin texture replacements in it (a texture pack, not a costume).
    pub dolphin_textures: usize,
    /// Milliseconds: reading the archive, checking and packing.
    pub read_ms: u64,
    pub pack_ms: u64,
}

/// A checked costume and what goes with it into a bundle.
pub struct BundleInput<'a> {
    /// As the game loads it ([`packed_costume`]).
    pub pac: &'a [u8],
    pub fighter: &'a Fighter,
    pub base_slot: u32,
    pub name: &'a str,
    pub author: Option<&'a str>,
    pub source: Option<&'a SourceRef>,
    /// The costume's path in what was fetched.
    pub path: &'a str,
    pub csp: Option<&'a Image>,
    pub stc: Option<&'a Image>,
    pub bp: Option<&'a Image>,
    pub thumb: Option<&'a [u8]>,
    pub report: &'a Report,
}

/// The manifest and the bundle of a checked costume (bundled whatever its verdict: the caller sends
/// only safe ones on).
pub fn bundle_costume(input: &BundleInput) -> (Value, Vec<u8>) {
    let mut files = vec![("costume", BundleFile { name: "costume.pac".into(), data: input.pac.to_vec() })];
    for (role, img, w, h) in [("csp", input.csp, 128, 160), ("stc", input.stc, 32, 32), ("bp", input.bp, 96, 112)] {
        if let Some(png) = img.and_then(|i| picture(i, w, h)) {
            files.push((role, BundleFile { name: format!("{role}.png"), data: png }));
        }
    }
    if let Some(thumb) = input.thumb {
        files.push(("thumb", BundleFile { name: "thumb.png".into(), data: thumb.to_vec() }));
    }
    let mut listed = serde_json::Map::new();
    for (role, f) in &files {
        listed.insert((*role).to_owned(), bundle::file_entry(f));
    }
    let mut m = json!({
        "v": bundle::VERSION,
        "type": "costume",
        "build": crate::library::PPLUS,
        "fighter": input.fighter.cosmetic,
        "baseSlot": input.base_slot,
        "name": input.name,
        "source": input.source,
        "path": input.path,
        "files": listed,
        "check": { "tool": TOOL, "report": input.report },
    });
    if let Some(a) = input.author.filter(|a| !a.trim().is_empty()) {
        m["author"] = a.trim().into();
    }
    let plain: Vec<BundleFile> = files.into_iter().map(|(_, f)| f).collect();
    let bytes = bundle::write(&m, &plain);
    (m, bytes)
}

/// A costume's name from the mod's name and the file's variant ("Metal Mario (Gold)").
pub fn skin_name(mod_name: &str, fighter: &Fighter, variant: &str, several: bool) -> String {
    let variant = variant.trim();
    match (mod_name.trim(), several || variant.chars().any(|c| c.is_alphabetic())) {
        ("", _) => format!("{} {variant}", fighter.name).trim().to_owned(),
        (n, true) if !variant.is_empty() && !n.to_lowercase().contains(&variant.to_lowercase()) => format!("{n} ({variant})"),
        (n, _) => n.to_owned(),
    }
}

/// Reads `bytes` (a mod's file named `file_name`), finds its costumes, checks each against `card`'s
/// stock costumes (`stock`, `vol`), and bundles the safe ones.
pub fn pack(
    bytes: &[u8],
    file_name: &str,
    source: &SourceRef,
    vol: Option<&Fat32Volume>,
    stock: Option<&dyn Stock>,
    info: &PackInfo,
) -> Result<Packed, String> {
    let started = Instant::now();
    let read = archive::read(bytes, file_name, &|p, s| wanted(p, s) || is_dolphin_texture(p), archive::Limits::default())?;
    let dolphin_textures = read.entries.iter().filter(|e| is_dolphin_texture(&e.path)).count();
    let files: Vec<ArchiveFile> =
        read.entries.into_iter().filter(|e| !is_dolphin_texture(&e.path)).map(|e| ArchiveFile { path: e.path, data: e.data }).collect();
    let found = find_skins(files);
    let read_ms = started.elapsed().as_millis() as u64;
    let several = found.len() > 1;
    let mod_name = info.name.clone().unwrap_or_default();
    let base_slots: Vec<u32> = found.iter().map(|f| base_slot_for(vol, f.fighter, &f.variant)).collect();
    // Packing (LZ77, about a second for a large costume) and checking, costumes side by side.
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 8));
    let mut checked: Vec<(Vec<u8>, Report)> = Vec::with_capacity(found.len());
    for (chunk, slots) in found.chunks(threads).zip(base_slots.chunks(threads)) {
        std::thread::scope(|s| {
            let jobs: Vec<_> = chunk
                .iter()
                .zip(slots)
                .map(|(f, &base_slot)| {
                    s.spawn(move || prepare_costume(&f.pac, &f.path, f.fighter, base_slot, stock))
                })
                .collect();
            checked.extend(jobs.into_iter().map(|j| j.join().expect("packing a costume")));
        });
    }
    let mut costumes = Vec::new();
    for ((f, base_slot), (costume, report)) in found.into_iter().zip(base_slots).zip(checked) {
        let fighter = f.fighter;
        let name = skin_name(&mod_name, fighter, &f.variant, several);
        let (manifest, bytes) = bundle_costume(&BundleInput {
            pac: &costume,
            fighter,
            base_slot,
            name: &name,
            author: info.author.as_deref(),
            source: Some(source),
            path: &f.path,
            csp: f.csp.as_ref(),
            stc: f.stc.as_ref(),
            bp: f.bp.as_ref(),
            thumb: info.thumb.as_deref(),
            report: &report,
        });
        let bundle = (report.verdict == Verdict::Safe).then_some(bytes);
        costumes.push(PackedCostume { report, fighter, base_slot, variant: f.variant.clone(), name, costume, manifest, bundle, found: f });
    }
    Ok(Packed { formats: read.formats, costumes, skipped: read.skipped, dolphin_textures, read_ms, pack_ms: started.elapsed().as_millis() as u64 - read_ms })
}

/// Reads a file of the Brawl disc by its path under `files/` ("fighter/fox/FitFox00.pac").
pub type DiscRead = std::sync::Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

/// The disc as a [`DiscRead`]: an extracted folder (one holding `DATA/files` or `files`), or an image
/// read file by file through DolphinTool.
pub fn disc_reader(disc: &str, dolphin_tool: Option<&str>) -> DiscRead {
    use ppo_brawl_assets::sources::{DiscFolderSource, DiscIsoOptions, DiscIsoSource, GameFileSource};
    let (disc, tool) = (disc.to_owned(), dolphin_tool.map(str::to_owned));
    std::sync::Arc::new(move |rel: &str| {
        let mut src: Box<dyn GameFileSource> = match &tool {
            _ if ppo_common::fs_stat::is_dir(&disc) => Box::new(DiscFolderSource::open(&disc).ok()?),
            Some(tool) => Box::new(
                DiscIsoSource::open(DiscIsoOptions { iso_path: disc.clone(), dolphin_tool_path: tool.clone(), tmp_dir: None, exec: None }).ok()?,
            ),
            None => return None,
        };
        let got = src.read(rel).ok().flatten().map(|d| d.to_vec());
        let _ = src.close();
        got
    })
}

/// The build's stock costumes, the card's and then the disc's: Project+'s card holds only the files
/// that differ from the disc, so some slots load the disc's file (Fox's first six on 3.x cards).
pub struct CardAndDisc {
    card_path: std::path::PathBuf,
    card: crate::sync::check::CardStock,
    disc: Option<DiscRead>,
    bases: std::sync::Mutex<std::collections::HashMap<(u8, u8), std::sync::Arc<skin_check::Costume>>>,
}

impl CardAndDisc {
    pub fn new(card: &std::path::Path, disc: Option<DiscRead>) -> CardAndDisc {
        CardAndDisc {
            card_path: card.to_owned(),
            card: crate::sync::check::CardStock::new(card, PPLUS_ROOT),
            disc,
            bases: Default::default(),
        }
    }

    /// The disc's path of each of `fighter`'s Masquerade file numbers, slot by slot.
    fn disc_paths(&self, fighter: u8) -> Option<Vec<(String, String)>> {
        use crate::costume_slots::{kind_for_cosmetic, masq_path, parse_masq};
        let kind = kind_for_cosmetic(fighter)?;
        let vol = Fat32Volume::open(&self.card_path).ok()?;
        let numbers = parse_masq(&vol.read_file(&masq_path(PPLUS_ROOT, kind)?).ok()?);
        // costume_file_path("", ..) is "/pf/fighter/<folder>/Fit<Name><NN>.pac"; the disc has no pf/.
        numbers
            .iter()
            .map(|&no| {
                let card = costume_file_path(PPLUS_ROOT, kind, u32::from(no))?;
                Some((card, costume_file_path("", kind, u32::from(no))?.trim_start_matches("/pf/").to_owned()))
            })
            .collect()
    }

    /// A disc's costume file (Brawl's are plain ARCs, larger than what online play sends) checked
    /// as the game would hold it packed.
    fn disc_costume(&self, path: &str) -> Option<Result<skin_check::Costume, String>> {
        let bytes = (self.disc.as_ref()?)(path)?;
        Some(skin_check::check_costume(&packed_costume(&bytes)).map_err(|e| format!("the disc's {path}: {e}")))
    }
}

impl Stock for CardAndDisc {
    fn base(&self, fighter: u8, base_slot: u8) -> Result<std::sync::Arc<skin_check::Costume>, String> {
        let card_err = match self.card.base(fighter, base_slot) {
            Ok(c) => return Ok(c),
            Err(e) => e,
        };
        if let Some(c) = self.bases.lock().unwrap().get(&(fighter, base_slot)) {
            return Ok(c.clone());
        }
        let Some((_, path)) = self.disc_paths(fighter).and_then(|p| p.into_iter().nth(usize::from(base_slot))) else {
            return Err(card_err);
        };
        let costume = std::sync::Arc::new(self.disc_costume(&path).ok_or(card_err)??);
        self.bases.lock().unwrap().insert((fighter, base_slot), costume.clone());
        Ok(costume)
    }

    /// The card's largest, or a disc file's when one of the fighter's slots loads the disc's.
    fn fighter_max_unpacked(&self, fighter: u8) -> Result<usize, String> {
        let card = self.card.fighter_max_unpacked(fighter);
        let (Some(disc), Some(paths)) = (&self.disc, self.disc_paths(fighter)) else {
            return card;
        };
        let Ok(vol) = Fat32Volume::open(&self.card_path) else { return card };
        let mut max = card.as_ref().map_or(0, |m| *m);
        let mut seen = std::collections::HashSet::new();
        for (on_card, on_disc) in paths {
            if !seen.insert(on_disc.clone()) || vol.read_file(&on_card).is_ok() {
                continue;
            }
            if let Some(bytes) = disc(&on_disc) {
                max = max.max(skin_check::unpacked_size(&bytes).unwrap_or(bytes.len()));
            }
        }
        if max == 0 {
            return card;
        }
        Ok(max)
    }
}

/// The stock costume file of `fighter`'s first slot on the card (tests and the CLI's self-check).
pub fn stock_costume(vol: &Fat32Volume, cosmetic: u32) -> Option<Vec<u8>> {
    let f = by_cosmetic(cosmetic)?;
    let list = read_fighter(vol, PPLUS_ROOT, u32::from(f.kind)).ok()?.list;
    let no = list.first()?.1;
    vol.read_file(&costume_file_path(PPLUS_ROOT, u32::from(f.kind), u32::from(no))?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fighters::FIGHTERS;
    use crate::sync::check::tests::{skin_file, stock_file, FakeStock};

    fn mario() -> &'static Fighter {
        &FIGHTERS[0]
    }

    #[test]
    fn a_recolour_with_the_stock_skeleton_is_safe() {
        let stock = FakeStock { max: 1 << 20 };
        let r = verify_costume(&skin_file(0, 9), "FitMarioX.pac", mario(), 0, Some(&stock));
        assert_eq!(r.verdict, Verdict::Safe, "{:?}", r.findings);
        assert!(r.facts["bones"].as_u64().unwrap() > 0);
    }

    #[test]
    fn another_skeleton_is_offline_only() {
        let stock = FakeStock { max: 1 << 20 };
        // A skin for slot 1 (its hip moved) checked as standing in for slot 0.
        let r = verify_costume(&skin_file(1, 9), "FitMarioX.pac", mario(), 0, Some(&stock));
        assert_eq!(r.verdict, Verdict::OfflineOnly);
        assert_eq!(r.findings[0].code, "skeleton");
        let r = verify_costume(&skin_file(1, 9), "FitMarioX.pac", mario(), 1, Some(&stock));
        assert_eq!(r.verdict, Verdict::Safe);
    }

    #[test]
    fn larger_than_the_fighters_largest_is_offline_only() {
        let stock = FakeStock { max: 10 };
        let r = verify_costume(&skin_file(0, 9), "FitMarioX.pac", mario(), 0, Some(&stock));
        assert_eq!(r.verdict, Verdict::OfflineOnly);
        assert_eq!(r.findings[0].code, "tooLarge");
    }

    #[test]
    fn without_a_card_nothing_is_called_safe() {
        let r = verify_costume(&skin_file(0, 9), "FitMarioX.pac", mario(), 0, None);
        assert_eq!(r.verdict, Verdict::OfflineOnly);
        assert_eq!(r.findings[0].code, "noCard");
    }

    #[test]
    fn damaged_is_refused() {
        let mut f = skin_file(0, 9);
        let n = f.len();
        f.truncate(n / 2);
        let r = verify_costume(&f, "FitMarioX.pac", mario(), 0, Some(&FakeStock { max: 1 << 20 }));
        assert_eq!(r.verdict, Verdict::Refused);
        assert!(!stock_file(0).is_empty());
    }

    #[test]
    fn packs_a_mod_into_bundles() {
        let skin = skin_file(0, 9);
        let other = skin_file(1, 3);
        let zip = ppo_mod_pack_test_zip(&[("P+/FitMarioGold.pac", &skin), ("P+/FitMarioOdd.pac", &other), ("readme.txt", b"hi")]);
        let src = SourceRef::Gamebanana { mod_id: 7, file_id: Some(8) };
        let info = PackInfo { name: Some("Metal Mario".into()), author: Some("someone".into()), thumb: Some(b"\x89PNG thumb".to_vec()) };
        let p = pack(&zip, "metal.zip", &src, None, Some(&FakeStock { max: 1 << 20 }), &info).unwrap();
        assert_eq!(p.formats, vec![Format::Zip]);
        assert_eq!(p.costumes.len(), 2);
        let gold = p.costumes.iter().find(|c| c.variant == "Gold").unwrap();
        assert_eq!(gold.name, "Metal Mario (Gold)");
        let (m, files) = bundle::read(gold.bundle.as_ref().unwrap()).unwrap();
        assert_eq!(m["fighter"], 0);
        assert_eq!(m["source"], json!({ "kind": "gamebanana", "modId": 7, "fileId": 8 }));
        assert_eq!(m["path"], "P+/FitMarioGold.pac");
        assert_eq!(m["author"], "someone");
        assert_eq!(m["check"]["report"]["verdict"], "safe");
        assert_eq!(files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["costume.pac", "thumb.png"]);
        let odd = p.costumes.iter().find(|c| c.variant == "Odd").unwrap();
        assert!(odd.bundle.is_none(), "not safe, not bundled");
    }

    /// A stored zip (the bundle writer's), for archives in tests.
    fn ppo_mod_pack_test_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let files: Vec<BundleFile> = files.iter().map(|(n, d)| BundleFile { name: (*n).into(), data: d.to_vec() }).collect();
        let mut zip = bundle::write(&json!({}), &files);
        // (bundle.json is in it too; the packer skips it like any file that isn't a costume.)
        zip.shrink_to_fit();
        zip
    }

    #[test]
    fn a_plain_arc_is_packed_like_the_games_own() {
        let plain = b"ARC\0rest of an archive".repeat(50);
        let packed = packed_costume(&plain);
        assert_eq!(packed[0], 0x11);
        assert!(packed.len() < plain.len());
        assert_eq!(packed_costume(&packed), packed);
    }
}
