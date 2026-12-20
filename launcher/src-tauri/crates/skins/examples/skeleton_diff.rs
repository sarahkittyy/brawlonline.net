//! `skeleton_diff <skin archive or .pac> <entry name part> <stock .pac>`: bone by bone, where a
//! costume's skeleton differs from a stock costume's (skin_check's canonical records): parent,
//! flags, billboard, each scale/rotation/translation value, and the largest matrix difference.
use ppo_mod_pack::archive::{read, Limits};
use ppo_skins::pack::packed_costume;

fn records(b: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < b.len() {
        let end = at + b[at..].iter().position(|&c| c == 0).unwrap();
        out.push((String::from_utf8_lossy(&b[at..end]).into_owned(), b[end + 1..end + 1 + 12 + 132].to_vec()));
        at = end + 1 + 12 + 132;
    }
    out
}

fn f(r: &[u8], k: usize) -> f32 {
    f32::from_be_bytes(r[12 + 4 * k..16 + 4 * k].try_into().unwrap())
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).unwrap();
    let got = read(&bytes, &a[1], &|p, _| p.to_lowercase().ends_with(".pac") && p.contains(a[2].as_str()), Limits::default()).unwrap();
    let skin_file = &got.entries.first().expect("no such entry").data;
    let skin = skin_check::check_costume(&packed_costume(skin_file)).unwrap();
    let stock = skin_check::check_costume(&packed_costume(&std::fs::read(&a[3]).unwrap())).unwrap();
    const SRT: [&str; 9] = ["sx", "sy", "sz", "rx", "ry", "rz", "tx", "ty", "tz"];
    for (m, (s, t)) in skin.models.iter().zip(&stock.models).enumerate() {
        println!("model {m} {}: {} bones vs {}", s.name, s.bones, t.bones);
        let (rs, rt) = (records(&s.skeleton), records(&t.skeleton));
        let mut same = 0;
        for ((n1, a1), (n2, a2)) in rs.iter().zip(&rt) {
            if a1 == a2 && n1 == n2 {
                same += 1;
                continue;
            }
            let mut what = Vec::new();
            if n1 != n2 {
                what.push(format!("name {n1} vs {n2}"));
            }
            let u = |r: &[u8], o: usize| u32::from_be_bytes(r[o..o + 4].try_into().unwrap());
            for (o, label) in [(0, "parent"), (4, "flags"), (8, "billboard")] {
                if u(a1, o) != u(a2, o) {
                    what.push(format!("{label} {:#x} vs {:#x}", u(a1, o), u(a2, o)));
                }
            }
            for (k, label) in SRT.iter().enumerate() {
                if f(a1, k).to_bits() != f(a2, k).to_bits() {
                    what.push(format!("{label} {} vs {}", f(a1, k), f(a2, k)));
                }
            }
            let mtx = (9..33).map(|k| (f(a1, k) - f(a2, k)).abs()).fold(0f32, f32::max);
            if mtx > 0.0 {
                what.push(format!("matrix {mtx:e}"));
            }
            println!("  {n1}: {}", what.join(", "));
        }
        println!("  {same} bones the same");
    }
}
