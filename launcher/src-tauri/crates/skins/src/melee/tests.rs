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

/// `dat` as the fighter's own file: it holds the same six joints as its thing of number `number`, whose first two joints
/// are the figure's and the line's. `colours`: Mr. Game & Watch's four, and the line's.
fn own_file(root: &str, number: usize, far: f32, colours: [u32; 5]) -> Vec<u8> {
    let costume = dat("x", far);
    let word = |at: usize| u32::from_be_bytes(costume[at..at + 4].try_into().unwrap()) as usize;
    let (size, count) = (word(4), word(8));
    let mut data = costume[32..32 + size].to_vec();
    let mut pointers: Vec<u32> = (0..count).map(|i| word(32 + size + 4 * i) as u32).collect();
    let fighter = data.len();
    let (own, items, item, model, lists, list, joints) = (fighter + 0x50, fighter + 0x70, fighter + 0xB0, fighter + 0xD0, fighter + 0xD8, fighter + 0xE0, fighter + 0xF0);
    data.resize(fighter + 0xF4, 0);
    let mut put = |at: usize, v: u32| data[at..at + 4].copy_from_slice(&v.to_be_bytes());
    colours.into_iter().enumerate().for_each(|(i, c)| put(own + 4 + 4 * i, c));
    put(list, 1 << 16);
    put(list + 8, 1 << 16);
    put(joints, 0x0001_0000);
    let links = [(fighter + 4, own), (fighter + 0x48, items), (items + 4 * number, item), (item + 4, lists), (item + 0x10, model), (model, 0), (lists, list), (list + 4, joints), (list + 12, joints + 1)];
    for (at, to) in links {
        pointers.push(at as u32);
        put(at, to as u32);
    }
    let size = 32 + data.len() + 4 * pointers.len() + 8 + root.len() + 1;
    let mut out = [size as u32, data.len() as u32, pointers.len() as u32, 1, 0, 0, 0, 0].map(u32::to_be_bytes).concat();
    out.extend(data);
    out.extend(pointers.into_iter().chain([fighter as u32, 0]).flat_map(u32::to_be_bytes));
    out.extend(root.bytes().chain([0]));
    out
}

const FLAT: [u32; 5] = [0xFF, 0x6E00_00FF, 0x6EFF, 0x6E_00FF, 0xFFFF_FF80];
const GREG: [u32; 5] = [0xFFFF_FFFF, 0xFFFF_FFFF, 0xFFFF_FFFF, 0xFFFF_FFFF, 0xFF];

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
    // (A pack of one for each fighter, each in an archive of its own.)
    let marth = |path: &str| file(path, dat("PlyMars5K_Share_joint", 1.0));
    assert_eq!(names(vec![fox("Fox - The Dawn King.zip/PlFxNrMod.dat", "", 1.0), marth("Marth - The High King.zip/PlMsNrMod.dat")]), ["Fox - The Dawn King", "Marth - The High King"]);
    assert_eq!(names(vec![fox("PlFxNr.dat", "", 1.0), marth("PlMsNr.dat")]), ["Neutral", "Neutral"]);
}

/// `dat`'s triangle on the second joint and not the top one, and mixed: it follows the third.
fn on_a_joint_of_the_body() -> Vec<u8> {
    let (top, second, third, object, mesh): (usize, usize, usize, u32, usize) = (0, 0x160, 0x1A0, 0x40, 0x80);
    let costume = dat("PlyMario5K_Share_joint", 1.0);
    let word = |at: usize| u32::from_be_bytes(costume[at..at + 4].try_into().unwrap()) as usize;
    let (size, count) = (word(4), word(8));
    let mut data = costume[32..32 + size].to_vec();
    let mut pointers: Vec<u32> = (0..count).map(|i| word(32 + size + 4 * i) as u32).filter(|&p| p as usize != top + 16).collect();
    let (mixes, mix) = (size, size + 8);
    data.resize(size + 24, 0);
    let mut put = |at: usize, v: u32| data[at..at + 4].copy_from_slice(&v.to_be_bytes());
    put(top + 4, 1 << 1);
    put(second + 4, 1);
    put(mesh + 12, 0x2000_0001);
    put(mix + 4, 1f32.to_bits());
    for (at, to) in [(second + 16, object), (mesh + 20, mixes as u32), (mixes, mix as u32), (mix, third as u32)] {
        pointers.push(at as u32);
        put(at, to);
    }
    let rest = &costume[32 + size + 4 * count..];
    let whole = 32 + data.len() + 4 * pointers.len() + rest.len();
    let mut out = [whole as u32, data.len() as u32, pointers.len() as u32, 1, 0, 0, 0, 0].map(u32::to_be_bytes).concat();
    out.extend(data);
    out.extend(pointers.into_iter().flat_map(u32::to_be_bytes));
    out.extend(rest);
    out
}

#[test]
fn a_mesh_of_a_joint_in_the_body_is_as_seen_from_it() {
    let file = on_a_joint_of_the_body();
    let body = dat::Dat::open(&file).unwrap().body().unwrap();
    let points = &body.parts[0].points;
    // (The joint stands one above the top one, and the points are of where they stood with the whole body.)
    assert_eq!(points.iter().map(|p| p.place).collect::<Vec<_>>(), [[0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [0.0, 2.0, 0.0]]);
    assert!(points.iter().all(|p| p.blended && p.hangs == [(2, 1.0)]));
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

#[test]
fn the_fighters_own_file_goes_with_its_costume() {
    let costume = |path: &str, far| file(path, dat("PlyGamewatch5K_Share_joint", far));
    let own = |path: &str, far| file(path, own_file("ftDataGamewatch", 8, far, GREG));
    let with = |files| costumes(files).into_iter().map(|(.., path, _, c)| (path, c.props().map(<[u8]>::len))).collect::<Vec<_>>();
    let len = own("", 1.0).data.len();
    // (The one beside it; another folder's only when there is no other.)
    assert_eq!(with(vec![costume("a/PlGwNr.dat", 1.0), own("b/PlGw.dat", 1.0)]), [("a/PlGwNr.dat".into(), Some(len))]);
    let two = vec![costume("a/PlGwNr.dat", 1.0), own("b/PlGw.dat", 1.0), own("c/PlGw.dat", 2.0)];
    assert_eq!(with(two), [("a/PlGwNr.dat".into(), None)]);
    let other = vec![file("PlFxNr.dat", dat("PlyFox5K_Share_joint", 1.0)), own("PlGw.dat", 1.0)];
    assert_eq!(costumes(other).iter().map(|c| (c.0.name, c.4.props().is_some())).collect::<Vec<_>>(), [("Fox", false), ("GameWatch", true)]);
}

#[test]
fn mr_game_and_watchs_file_alone_is_his_colours() {
    let own = |colours| file("PlGw.dat", own_file("ftDataGamewatch", 8, 1.0, colours));
    let names = |colours| found(vec![own(colours)]).into_iter().map(|f| f.1).collect::<Vec<_>>();
    assert_eq!(names([0xFF, 0x1122_33FF, 0x1122_33FF, 0x6E_00FF, 0xFFFF_FF80]), [""]);
    assert_eq!(names([0xFF, 0x1122_33FF, 0x4422_33FF, 0x6E_00FF, 0xFFFF_FF80]), ["Red", "Blue"]);
    assert_eq!(names(GREG), [""]);
    // (With Melee's colours, one for what it has for him to hold.)
    assert_eq!(names(FLAT), [""]);
    assert!(is_costume(&own(GREG).data) && is_costume(&own(FLAT).data));
    // A fighter of whom nothing in it is a costume's.
    assert!(!is_costume(&own_file("ftDataMario", 1, 1.0, FLAT)));
}

#[test]
fn what_he_throws_is_the_skins() {
    let names = ["TopN", "SausageAM", "SausageBM"];
    let bones: Vec<Bone> = names.into_iter().zip([-1, 0, 0]).map(|(name, parent)| Bone { name, parent, x: 0.0 }).collect();
    let card = arc(&[(2, brres(&bones, 9, 0)), (2, brres(&bones, 9, 0))]);
    let own = own_file("ftDataGamewatch", 8, 3.0, GREG);
    let made = |print: Option<u32>| {
        let mut fighter = fighters::by_code("Gw").unwrap();
        fighter.props.retain(|p| p.number == 8);
        let prop = &mut fighter.props[0];
        // (The fixtures' models have one name, and its triangle is on the first joint.)
        (prop.model, prop.also, prop.print, prop.pieces[0].joints) = ("Model", Vec::new(), print.unwrap_or(prop.print), Some([0, 1]));
        convert(&[Source { file: &own, fighter: &fighter, colour: "Nr", props: Some(&own) }], &card, u32::MAX).unwrap()
    };
    let triangles = |arc: &[u8]| entries(arc).unwrap().iter().map(|e| e.data.len()).collect::<Vec<_>>();
    let (new, same) = (made(None), made(Some(u32::from_str_radix(&prints(&own)[0].1, 16).unwrap())));
    assert!(new.triangles > 0 && triangles(&new.arc) != triangles(&card));
    // One that is Melee's own stays Project+'s.
    assert_eq!((same.triangles, triangles(&same.arc)), (0, triangles(&card)));
}

#[test]
fn a_damaged_own_file_is_refused() {
    let whole = own_file("ftDataGamewatch", 8, 1.0, GREG);
    let card = crate::costume_check::unpack(&Tall.file(0, 0).unwrap()).unwrap();
    for at in (0..whole.len() - 16).step_by(3) {
        for v in [0, 0x7F, 0xFF] {
            let mut bad = whole.clone();
            bad[at] = v;
            for (fighter, _, _, file, costume) in costumes(vec![file("PlGw.dat", bad)]) {
                let _ = costume.convert(&file, &card, fighter.cosmetic);
            }
        }
    }
}

/// A body of `parts`, by name: where each stands in Melee's and in Brawl's, and the one it is on. Then how `at` hangs on it.
fn hung(parts: &[(&'static str, Option<usize>, [f32; 3], [f32; 3])], swing: &[usize], on: usize, at: [f32; 3]) -> hang::Hung {
    let same = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let stands = |at| maths::Mat::about(same, [0.0; 3], at);
    let mut fighter = fighters::by_code("Mt").unwrap();
    fighter.joints = parts.iter().enumerate().map(|(i, p)| Some(p.0).filter(|_| !swing.contains(&i))).collect();
    fighter.swings = vec![swing.iter().map(|&i| (i, parts[i].0)).collect()];
    let joints = parts.iter().map(|p| dat::Joint { parent: p.1, world: stands(p.2), unbind: stands(p.2.map(|v| -v)) }).collect();
    let body = dat::Body { joints, parts: Vec::new(), objects: 0, notes: Vec::new() };
    // (Melee has no chest here; Brawl does.)
    fighter.joints.iter_mut().filter(|p| **p == Some("BustN")).for_each(|p| *p = None);
    let bones: Vec<hang::Bone> = parts.iter().map(|p| hang::Bone { name: p.0.into(), bind: stands(p.3) }).collect();
    let hanger = hang::Hanger::new(&fighter, &body.joints, &bones).unwrap();
    let point = dat::Point { uv: [[0.0; 2]; 2], colour: [255; 4], hangs: vec![(on, 1.0)], place: at, normal: [0.0, 1.0, 0.0], blended: true };
    let part = Part { number: 0, material: Material::pictured([1, 1]), cull: 2, points: vec![point], triangles: Vec::new() };
    hanger.hang(&body, &part).remove(0)
}

/// Hips, a spine, a leg and a tail. Brawl has a chest as well, and its ankle is higher up.
const WITH_TAIL: [(&str, Option<usize>, [f32; 3], [f32; 3]); 10] = [
    ("TopN", None, [0.0; 3], [0.0; 3]),
    ("HipN", Some(0), [0.0, 5.0, 0.0], [0.0, 5.0, 0.0]),
    ("WaistN", Some(1), [0.0, 6.0, 0.0], [0.0, 6.0, 0.0]),
    ("NeckN", Some(2), [0.0, 9.0, 0.0], [0.0, 9.0, 0.0]),
    ("HeadN", Some(3), [0.0, 10.0, 0.0], [0.0, 10.0, 0.0]),
    ("LKneeJ", Some(1), [1.0, 3.0, 0.0], [1.0, 3.0, 0.0]),
    ("LFootJ", Some(5), [1.0, 1.0, 0.0], [1.0, 2.0, 0.0]),
    ("TailJ1", Some(1), [0.0, 5.0, -2.0], [0.0, 5.0, -2.0]),
    ("TailJ2", Some(7), [0.0, 5.0, -4.0], [0.0, 7.0, -2.0]),
    ("BustN", Some(2), [0.0; 3], [0.0, 7.5, 0.0]),
];

#[test]
fn a_tail_swings_by_its_own_bones() {
    let end = hung(&WITH_TAIL, &[7, 8], 8, [0.0, 5.0, -5.0]);
    assert_eq!(end.weights, [(8, 1.0)]);
    // (Brawl's starts from another pose, so it is laid along that.)
    let middle = hung(&WITH_TAIL, &[7, 8], 7, [0.0, 5.0, -3.0]);
    assert!(maths::length(maths::minus(middle.place, [0.0, 6.0, -2.0])) < 0.01, "{:?}", middle.place);
    assert!(maths::length(maths::minus(end.place, [0.0, 8.0, -2.0])) < 0.01, "{:?}", end.place);
    // One that lies as Brawl's does keeps its shape.
    let mut alike = WITH_TAIL;
    alike[8].3 = [0.0, 5.2, -4.0];
    assert_eq!(hung(&alike, &[7, 8], 8, [0.0, 5.0, -5.0]).place, [0.0, 5.0, -5.0]);
}

#[test]
fn a_shoe_stays_on_the_ground() {
    assert_eq!(hung(&WITH_TAIL, &[], 6, [1.0, 0.0, 0.5]).place, [1.0, 0.0, 0.5]);
}

#[test]
fn the_chest_follows_a_bone_melee_hasnt() {
    assert_eq!(hung(&WITH_TAIL, &[], 2, [0.0, 8.9, 1.0]).weights, [(9, 1.0)]);
    assert_eq!(hung(&WITH_TAIL, &[], 2, [0.0, 6.0, 1.0]).weights, [(2, 1.0)]);
}

#[test]
fn what_swings_isnt_a_part_of_the_body() {
    let codes = include_str!("tables.txt").lines().filter_map(|l| l.strip_prefix("fighter ")?.split(' ').next());
    let all: Vec<_> = codes.map(|c| fighters::by_code(c).unwrap()).collect();
    let lines = include_str!("tables.txt").lines().filter(|l| l.starts_with("swing ")).count();
    assert_eq!(all.iter().map(|f| f.swings.len()).sum::<usize>(), lines);
    for f in &all {
        let swings: Vec<_> = f.swings.iter().flatten().collect();
        assert!(swings.iter().all(|s| f.joints.get(s.0).copied().flatten().is_none() && !f.joints.contains(&Some(s.1))), "{}", f.name);
        assert!(f.swings.iter().all(|s| !s.is_empty() && s.is_sorted_by(|a, b| a.0 < b.0)), "{}", f.name);
        assert_eq!(swings.iter().map(|s| s.0).collect::<std::collections::HashSet<_>>().len(), swings.len(), "{}", f.name);
    }
}

#[test]
fn an_eye_is_drawn_over_the_face_it_is_in() {
    const DEPTH: u8 = 0x40;
    let depth = |mode: u32| {
        let mut m = Material::pictured([1, 1]);
        m.mode |= mode;
        let record = material::look(&m, 2, |_| Some(0)).record();
        record.windows(5).find(|w| w[..4] == [0x61, DEPTH, 0, 0]).map(|w| w[4])
    };
    // (Compared or not, how: 3 as near or nearer, 7 always; and written or not.)
    assert_eq!(depth(0), Some(1 | 3 << 1 | 1 << 4));
    assert_eq!(depth(material::OVER_ALL), Some(1 | 7 << 1 | 1 << 4));
}

/// A library with a skin that an older converter made, which was called "Old": its file, and the name of the skin.
fn with_an_old_one(name: &str) -> (Library, String) {
    let mut lib = Library::open(&temp_dir(name));
    let found = || find_skins(vec![file("PlMrNr.dat", dat("PlyMario5K_Share_joint", 1.0))]).remove(0);
    let mut old = found();
    (old.pac, old.melee) = (Tall.file(0, 0).unwrap(), None);
    let sha = lib.add(vec![old], None, SkinSource::File, "Old").unwrap().added[0].sha256.clone();
    let new = found();
    std::fs::write(lib.files().join(format!("{sha}.melee")), new.melee.unwrap().to_bytes(&new.path, &new.pac).unwrap()).unwrap();
    (lib, sha)
}

#[test]
fn what_a_skin_was_made_from_is_kept_whole() {
    let round = |files: Vec<ArchiveFile>| {
        for skin in find_skins(files) {
            let (melee, first) = (skin.melee.unwrap(), &skin.pac);
            let bytes = melee.to_bytes("a/b.dat", first).unwrap();
            let (path, again, other) = Costume::from_bytes(&bytes).unwrap();
            assert!(path == "a/b.dat" && again == *first && other.props() == melee.props() && other.with_nana() == melee.with_nana());
            assert!(bytes == other.to_bytes("a/b.dat", &again).unwrap());
            assert!(Costume::from_bytes(&bytes[..bytes.len() / 2]).is_err() && Costume::from_bytes(&[]).is_err());
        }
    };
    round(vec![file("a.dat", dat("PlyPopo5K_Share_joint", 1.0)), file("b.dat", dat("PlyNana5K_Share_joint", 2.0))]);
    round(vec![file("PlGwNr.dat", dat("PlyGamewatch5K_Share_joint", 1.0)), file("PlGw.dat", own_file("ftDataGamewatch", 8, 1.0, GREG))]);
    round(vec![file("PlGw.dat", own_file("ftDataGamewatch", 8, 1.0, GREG))]);
}

#[test]
fn a_skin_an_older_launcher_made_is_made_again_in_its_place() {
    let (mut lib, old) = with_an_old_one("melee-again");
    let red = crate::extra_slots::Image { width: 1, height: 1, rgba: vec![255, 0, 0, 255] };
    lib.set_enabled(&old, true).unwrap();
    lib.rename(&old, "Mine").unwrap();
    lib.set_picture(&old, "csp", &red).unwrap();
    let choices = lib.choices();

    let made = lib.remake(&lib.outdated(), None, &Tall);
    let changed = lib.take_remade(made).unwrap();
    let skin = lib.all()[0].clone();
    assert_eq!((lib.all().len(), &changed[..]), (1, &[(old.clone(), skin.sha256.clone())][..]));
    assert!(skin.sha256 != old && skin.enabled && skin.name == "Mine" && skin.was == [old.clone()]);
    assert_eq!(lib.pictures(&skin.sha256)[0].as_ref().map(|p| p.rgba.clone()), Some(red.rgba), "the player's own picture stays");
    assert_eq!(crate::library::sha256_hex(&std::fs::read(lib.pac_path(&skin.sha256)).unwrap()), skin.sha256);
    // A profile made before still has it on.
    lib.set_enabled(&skin.sha256, false).unwrap();
    lib.choose(&choices).unwrap();
    assert!(lib.all()[0].enabled);
    // (A game may have just started with the old one: its file goes at the next start.)
    assert!(lib.pac_path(&old).is_file());
    lib.sweep();
    assert!(!lib.pac_path(&old).is_file() && lib.pac_path(&skin.sha256).is_file());
    // And it is done once.
    assert!(lib.outdated().is_empty());
    lib.remove(&skin.sha256).unwrap();
    assert_eq!(std::fs::read_dir(lib.files()).unwrap().count(), 0);
}

#[test]
fn a_skin_brought_in_again_isnt_there_twice_once_the_old_one_is_made_again() {
    let (mut lib, old) = with_an_old_one("melee-twice");
    lib.set_enabled(&old, true).unwrap();
    let made = lib.remake(&lib.outdated(), None, &Tall);
    let mut new = find_skins(vec![file("PlMrNr.dat", dat("PlyMario5K_Share_joint", 1.0))]).remove(0);
    (new.pac, _) = as_projects(&new, 0, Some(&Tall)).map(|(p, s)| (crate::pack::prepare_for_card(&p, "", new.fighter, s, Some(&Tall)).0, s)).unwrap();
    new.melee = None;
    let now = lib.add(vec![new], None, SkinSource::File, "New").unwrap().added[0].sha256.clone();
    lib.take_remade(made).unwrap();
    assert_eq!(lib.all().iter().map(|s| (&s.sha256, s.enabled)).collect::<Vec<_>>(), [(&now, true)]);
}

#[test]
fn a_skin_that_would_get_worse_stays() {
    let (mut lib, old) = with_an_old_one("melee-worse");
    // (Of another fighter's skeleton.)
    let bad = find_skins(vec![file("PlMrNr.dat", dat("PlyMario5K_Share_joint", 0.0))]).remove(0);
    let at = lib.files().join(format!("{old}.melee"));
    std::fs::write(&at, &bad.melee.unwrap().to_bytes("x", b"no costume").unwrap()).unwrap();
    let made = lib.remake(&lib.outdated(), None, &Tall);
    assert!(made.is_empty() && lib.take_remade(made).unwrap().is_empty() && lib.all()[0].sha256 == old);
}
