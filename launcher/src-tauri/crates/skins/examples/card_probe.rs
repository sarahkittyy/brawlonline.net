//! `card_probe <sd.raw> <fighter folder> [costume file to compare with the stock FitXxx00]`: the
//! fighter's files and Masquerade list on the card, and where a costume's skeleton differs from the
//! stock one (the bytes of skin_check's canonical record).
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_skins::costume_slots::{masq_path, parse_masq};
use ppo_skins::fighters::FIGHTERS;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let vol = Fat32Volume::open(&a[1]).unwrap();
    let f = FIGHTERS.iter().find(|f| f.folder == a[2]).unwrap();
    let dir = format!("/Project+/pf/fighter/{}", f.folder);
    let e = vol.lookup(&dir).unwrap().unwrap();
    let mut names: Vec<String> = vol.list_dir(e.first_cluster).unwrap().into_iter().map(|e| e.name).filter(|n| n.starts_with("Fit")).collect();
    names.sort();
    println!("{} files: {}", names.len(), names.join(" "));
    let masq = vol.read_file(&masq_path("/Project+", u32::from(f.kind)).unwrap()).unwrap();
    println!("masq numbers: {:?}", parse_masq(&masq));
    if let Some(skin) = a.get(3) {
        let skin = skin_check::check_costume(&std::fs::read(skin).unwrap()).unwrap();
        let no = parse_masq(&masq)[0];
        let stock_file = vol.read_file(&format!("{dir}/Fit{}{no:02}.pac", f.name)).unwrap();
        let stock = skin_check::check_costume(&stock_file).unwrap();
        for (m, (s, t)) in skin.models.iter().zip(&stock.models).enumerate() {
            println!("model {m}: {} bones vs {}; {} bytes vs {}", s.bones, t.bones, s.skeleton.len(), t.skeleton.len());
            let diff: Vec<usize> = s.skeleton.iter().zip(&t.skeleton).enumerate().filter(|(_, (x, y))| x != y).map(|(i, _)| i).collect();
            println!("  {} bytes differ, first at {:?}", diff.len(), diff.iter().take(12).collect::<Vec<_>>());
            // Per bone: name, 0, parent, flags, billboard, SRT (9 floats), matrices (24 floats).
            let recs = |b: &[u8]| -> Vec<(String, Vec<u8>)> {
                let mut out = Vec::new();
                let mut at = 0;
                while at < b.len() {
                    let end = at + b[at..].iter().position(|&c| c == 0).unwrap();
                    let name = String::from_utf8_lossy(&b[at..end]).into_owned();
                    out.push((name, b[end + 1..end + 1 + 12 + 132].to_vec()));
                    at = end + 1 + 12 + 132;
                }
                out
            };
            let (rs, rt) = (recs(&s.skeleton), recs(&t.skeleton));
            let (mut head, mut srt_max, mut mtx_max, mut negzero) = (0, 0f32, 0f32, 0);
            for ((n1, a1), (n2, a2)) in rs.iter().zip(&rt) {
                if n1 != n2 || a1[..12] != a2[..12] {
                    head += 1;
                }
                for k in 0..33 {
                    let x = f32::from_be_bytes(a1[12 + 4 * k..16 + 4 * k].try_into().unwrap());
                    let y = f32::from_be_bytes(a2[12 + 4 * k..16 + 4 * k].try_into().unwrap());
                    if x.to_bits() != y.to_bits() && x == y {
                        negzero += 1;
                    }
                    let d = (x - y).abs();
                    if k < 9 { srt_max = srt_max.max(d) } else { mtx_max = mtx_max.max(d) }
                }
            }
            println!("  names/parents/flags differ in {head} bones; -0 vs 0: {negzero}; largest SRT diff {srt_max:e}, matrix diff {mtx_max:e}");
            if let Some(&i) = diff.first() {
                let lo = i.saturating_sub(8);
                println!("  skin  {:02x?}\n  stock {:02x?}", &s.skeleton[lo..(i + 24).min(s.skeleton.len())], &t.skeleton[lo..(i + 24).min(t.skeleton.len())]);
            }
        }
    }
}
