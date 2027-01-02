use super::*;
use crate::import::{find_skins, ArchiveFile};
use crate::library::{Library, SkinSource};
use crate::online::testing::temp_dir;
use crate::pack::as_projects;
use crate::align::StockCostume;
use crate::stock::Stock as Card;
use skin_check::fixtures::{arc, brres, lz11_literals, Bone};
use std::sync::Arc;

/// A card with one costume of Mario's: the bones of `dat`'s joints, each one above the last.
struct Tall;

impl Card for Tall {
    fn base(&self, fighter: u8, slot: u8) -> Result<Arc<StockCostume>, String> {
        StockCostume::read(&self.file(fighter, slot)?).map(Arc::new).map_err(|e| format!("{e:?}"))
    }
    fn file(&self, _fighter: u8, _slot: u8) -> Result<Vec<u8>, String> {
        let names = ["TopN", "TransN", "XRotN", "YRotN", "HipN", "WaistN"];
        let bones: Vec<Bone> = names.into_iter().zip(-1..).map(|(name, parent)| Bone { name, parent, x: 0.0 }).collect();
        let mut body = brres(&bones, 9, 0);
        let model = folders(&body)?.into_iter().find(|f| f.0 == MODELS).ok_or("no models")?.1[0].1;
        let list = model + u32::from_be_bytes(body[model + 0x14..model + 0x18].try_into().unwrap()) as usize;
        for (high, (_, bone)) in read_group(&body, list)?.into_iter().enumerate() {
            body[bone + 0x8C..bone + 0x90].copy_from_slice(&(2.0 * high as f32).to_be_bytes());
        }
        Ok(lz11_literals(&arc(&[(2, body), (4, Vec::new())])))
    }
}

/// A Melee costume of six joints, each one above the last, and a triangle on the first, whose model is called `root`. `far`: how far its points are from it.
pub fn dat(root: &str, far: f32) -> Vec<u8> {
    made(root, far, false)
}

/// The same; `hat`: with another joint beside them, which has the same triangle on it.
fn made(root: &str, far: f32, hat: bool) -> Vec<u8> {
    const SECOND: usize = 0x160;
    const HAT: usize = SECOND + 5 * 0x40;
    let mut data = vec![0u8; if hat { HAT + 0x40 } else { HAT }];
    let mut pointers = Vec::new();
    let mut put = |at: usize, v: u32| data[at..at + 4].copy_from_slice(&v.to_be_bytes());
    let mut point = |put: &mut dyn FnMut(usize, u32), at: usize, to: u32| {
        pointers.push(at as u32);
        put(at, to);
    };
    let (object, material, colours, mesh, attributes, list, places): (u32, u32, u32, u32, u32, u32, u32) = (0x40, 0x50, 0x68, 0x80, 0xA0, 0xE0, 0x100);
    point(&mut put, 16, object);
    (0..3).for_each(|i| put(32 + 4 * i, 1f32.to_bits()));
    point(&mut put, object as usize + 8, material);
    point(&mut put, object as usize + 12, mesh);
    put(material as usize + 4, 4);
    point(&mut put, material as usize + 12, colours);
    put(colours as usize + 4, 0xFF00_00FF);
    put(colours as usize + 12, 1f32.to_bits());
    point(&mut put, mesh as usize + 8, attributes);
    put(mesh as usize + 12, 1);
    point(&mut put, mesh as usize + 16, list);
    // (Places, by a byte each: three floats.)
    for (i, v) in [9, 2, 1, 4, 12].into_iter().enumerate() {
        put(attributes as usize + 4 * i, v);
    }
    point(&mut put, attributes as usize + 20, places);
    put(attributes as usize + 24, 0xFF);
    put(list as usize, 0x9000_0300);
    put(list as usize + 4, 0x0102_0000);
    for (i, v) in [0.0, 0.0, 0.0, far, 0.0, 0.0, 0.0, far, 0.0].into_iter().enumerate() {
        put(places as usize + 4 * i, f32::to_bits(v));
    }
    let mut below = 0;
    for at in (SECOND..HAT).step_by(0x40) {
        point(&mut put, below + 8, at as u32);
        below = at;
    }
    if hat {
        point(&mut put, HAT + 16, object);
    }
    for at in (SECOND..=if hat { HAT } else { below }).step_by(0x40) {
        (0..3).for_each(|i| put(at + 32 + 4 * i, 1f32.to_bits()));
        put(at + 48, 1f32.to_bits());
    }
    let mut roots = vec![0, 0];
    let mut names: Vec<u8> = root.bytes().chain([0]).collect();
    if hat {
        roots.extend([HAT as u32, names.len() as u32]);
        names.extend(b"PlyPurinGrHat_TopN_joint\0");
    }
    let size = 32 + data.len() + 4 * (pointers.len() + roots.len()) + names.len();
    let mut out = [size as u32, data.len() as u32, pointers.len() as u32, roots.len() as u32 / 2, 0, 0, 0, 0].map(u32::to_be_bytes).concat();
    out.extend(data);
    out.extend(pointers.into_iter().chain(roots).flat_map(u32::to_be_bytes));
    out.extend(names);
    out
}

fn file(path: &str, data: Vec<u8>) -> ArchiveFile {
    ArchiveFile { path: path.into(), data }
}

/// Each costume found: its fighter, what it is called beside the mod's name, and whether Nana is with Popo.
fn found(files: Vec<ArchiveFile>) -> Vec<(&'static str, String, bool)> {
    costumes(files).into_iter().map(|(f, name, _, _, c)| (f.name, name, c.with_nana())).collect()
}

#[test]
fn a_costume_is_known_by_its_model() {
    let named = |root: &str, path: &str| found(vec![file(path, dat(root, 1.0))]).first().map(|f| f.0);
    assert_eq!(named("PlyMario5K_Share_joint", "whatever.dat"), Some("Mario"));
    assert_eq!(named("PlyDrmario5KRe_Share_joint", "x.dat"), Some("Mario"));
    // (One with a model renamed is known by its file's name.)
    assert_eq!(named("Mine_Share_joint", "PlFxNr.dat"), Some("Fox"));
    for (root, path) in [("PlyPichu5K_Share_joint", "PlPcNr.dat"), ("grNLa_joint", "GrNLa.dat"), ("Mine_Share_joint", "x.dat")] {
        assert_eq!(named(root, path), None, "{root}");
    }
    assert!(is_costume(&dat("PlyMario5K_Share_joint", 1.0)));
    assert!(!is_costume(&dat("PlyMario5K_Share_joint", 1.0)[1..]));
    assert!(!is_costume(b"DATA"));
}

#[test]
fn nana_goes_with_popo() {
    let climber = |root: &str, far| dat(&format!("Ply{root}_Share_joint"), far);
    let set = |folder: &str, far: f32| {
        vec![file(&format!("{folder}/a.dat"), climber("Popo5KGr", far)), file(&format!("{folder}/b.dat"), climber("Nana5KYe", far + 1.0))]
    };
    assert_eq!(found(set("x", 1.0)), [("Popo", String::new(), true)]);
    let two = set("Cats", 1.0).into_iter().chain(set("Dogs", 3.0)).collect();
    assert_eq!(found(two), [("Popo", "Cats".into(), true), ("Popo", "Dogs".into(), true)]);
    // (In colours that aren't a pair, but the only ones.)
    assert_eq!(found(vec![file("a.dat", climber("Popo5K", 1.0)), file("b.dat", climber("Nana5KWh", 1.0))]), [("Popo", String::new(), true)]);
    assert_eq!(found(vec![file("b.dat", climber("Nana5K", 1.0))]), [("Popo", String::new(), false)]);
}

#[test]
fn several_are_told_apart() {
    let fox = |path: &str, colour: &str, far| file(path, dat(&format!("PlyFox5K{colour}_Share_joint"), far));
    let names = |files| found(files).into_iter().map(|f| f.1).collect::<Vec<_>>();
    assert_eq!(names(vec![fox("PlFxNr.dat", "", 1.0), fox("PlFxOr.dat", "Or", 2.0)]), ["Neutral", "Orange"]);
    assert_eq!(names(vec![fox("PlFxNr Wolf.dat.dat", "", 1.0), fox("PlFxNr_(Red hat).dat", "", 2.0)]), ["Wolf", "Red hat"]);
    assert_eq!(names(vec![fox("One/PlFxNr.dat", "", 1.0), fox("Two/PlFxNr.dat", "", 2.0)]), ["One", "Two"]);
    // (The same file twice is one.)
    assert_eq!(names(vec![fox("One/PlFxNr.dat", "", 1.0), fox("Two/PlFxNr.dat", "", 1.0)]), [""]);
    // (So is one that is there for each of Melee's colours.)
    assert_eq!(names(vec![fox("PlFxNr.dat", "", 1.0), fox("PlFxOr.dat", "Or", 1.0)]), [""]);
    let twice = |far| [fox("PlFxNr cat.dat", "", far), fox("PlFxOr cat.dat", "Or", far + 1.0), fox("PlFxOr dog.dat", "Or", far + 2.0)];
    assert_eq!(names(twice(1.0).into()), ["Neutral", "cat Orange", "dog"]);
}

#[test]
fn it_becomes_one_with_the_games_own_skeleton() {
    let skins = find_skins(vec![file("PlMrNr.dat", dat("PlyMario5K_Share_joint", 1.0)), file("PlMrNr_csp.png", Vec::new())]);
    let (pac, slot) = as_projects(&skins[0], 0, Some(&Tall)).unwrap();
    let skin = skin_check::check_costume_for(&pac, 0).unwrap();
    skin_check::same_skeletons(&skin, &Tall.base(0, slot as u8).unwrap()).unwrap();
    assert!(pac != Tall.file(0, 0).unwrap() && skins[0].csp.is_none());
    let (again, _) = as_projects(&skins[0], 0, Some(&Tall)).unwrap();
    assert!(pac == again, "the same file gives the same skin on every computer");
}

#[test]
fn a_hat_goes_with_the_body() {
    let file = made("PlyPurin5KGr_Share_joint", 1.0, true);
    let body = dat::Dat::open(&file).unwrap().body().unwrap();
    // (It is put where the joint is that it goes with, and her own objects are counted alone: they are shown and hidden by their number.)
    assert_eq!((body.parts.len(), body.objects, body.joints.len()), (2, 1, 7));
    assert_eq!((body.joints[6].parent, body.joints[6].world.at()), (Some(5), [0.0, 5.0, 0.0]));
    assert_eq!(body.parts[1].points[0].hangs, [(6, 1.0)]);
}

#[test]
fn a_part_nobody_sees_is_left_out() {
    let mut file = dat("PlyMario5K_Share_joint", 1.0);
    let clear = |file: &[u8]| material::is_clear(&dat::Dat::open(file).unwrap().body().unwrap().parts[0]);
    let (mode, alpha) = (32 + 0x54, 32 + 0x74);
    file[alpha..alpha + 4].fill(0);
    // (A solid one's alpha says nothing.)
    assert!(!clear(&file));
    file[mode] |= 0x40;
    assert!(clear(&file));
    file[alpha..alpha + 4].copy_from_slice(&0.5f32.to_be_bytes());
    assert!(!clear(&file));
}

#[test]
fn a_damaged_one_is_refused() {
    let whole = dat("PlyMario5K_Share_joint", 1.0);
    // (Any byte of it may be anything: it says so, and doesn't stop the launcher.)
    for at in (0..whole.len() - 24).step_by(3) {
        for v in [0, 0x7F, 0xFF] {
            let mut bad = whole.clone();
            bad[at] = v;
            for skin in find_skins(vec![file("PlMrNr.dat", bad)]) {
                let _ = as_projects(&skin, 0, Some(&Tall));
            }
        }
    }
}

#[test]
fn without_a_card_it_isnt_added() {
    let dir = temp_dir("melee-no-card");
    let skins = find_skins(vec![file("PlMrNr.dat", dat("PlyMario5K_Share_joint", 1.0))]);
    let got = Library::open(&dir).add(skins, None, SkinSource::File, "Mario").unwrap();
    assert!(got.added.is_empty() && got.refused.len() == 1);
    let _ = std::fs::remove_dir_all(dir);
}
