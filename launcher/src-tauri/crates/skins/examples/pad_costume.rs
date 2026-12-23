//! `pad_costume <sd.raw> <disc folder> <cosmetic> <file no> <seed> <out.pac> [stored] [unpacked]`: a
//! stock costume (the card's `Fit<Name><NN>.pac`, else the disc's) grown to the size limits
//! (docs/design/skins-library.md §11): one more ARC entry, a BRRES with textures no model uses
//! (each at most 1024x1024), whose pixels are `seed`'s noise (which LZ77 can't shrink, for the
//! stored size) then zeros (for the unpacked size). Its skeleton is the stock one, so it passes as
//! safe at the largest size the checks allow: what the harness's big-skin match loads. `stored` /
//! `unpacked` default to skin_check's limits less 4 KiB.
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::formats::brres::{build_brres, build_tex0};
use ppo_brawl_assets::formats::lz77::compress_lz77;
use ppo_skins::costume_check::unpack;
use ppo_skins::costume_slots::costume_file_path;
use ppo_skins::extra_slots::PPLUS_ROOT;
use ppo_skins::fighters::by_cosmetic;

/// I8: 1 byte per pixel, 8x4 blocks.
const I8: u32 = 1;
const WIDTH: usize = 1024;

/// The most rows one texture has (skin_check takes textures up to 1024 on a side).
const ROWS: usize = 1024;

fn pad_entry(noise: usize, zeros: usize, seed: u64) -> Vec<u8> {
    let rows = (noise + zeros).div_ceil(WIDTH).div_ceil(4).max(1) * 4;
    let mut px = vec![0u8; WIDTH * rows];
    let mut x = seed | 1;
    for b in px.iter_mut().take(noise) {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = x as u8;
    }
    // As many textures as it takes, each at most ROWS high.
    let names: Vec<String> = (0..rows.div_ceil(ROWS)).map(|i| format!("pad{i}")).collect();
    let textures: Vec<(&str, Vec<u8>)> = px
        .chunks(WIDTH * ROWS)
        .zip(&names)
        .map(|(part, name)| (name.as_str(), build_tex0(I8, WIDTH as u16, (part.len() / WIDTH) as u16, part)))
        .collect();
    build_brres(&textures, &[])
}

/// `arc` with `entry` appended (type 3, texture data; file index 0x7F; aligned to 0x20).
fn append(arc: &[u8], entry: &[u8]) -> Vec<u8> {
    let count = u16::from_be_bytes([arc[6], arc[7]]) as usize;
    let mut off = 0x40;
    for _ in 0..count {
        let size = u32::from_be_bytes(arc[off + 4..off + 8].try_into().unwrap()) as usize;
        off = (off + 0x20 + size).div_ceil(0x20) * 0x20;
    }
    let mut out = arc[..off.min(arc.len())].to_vec();
    out.resize(off, 0);
    out[6..8].copy_from_slice(&((count + 1) as u16).to_be_bytes());
    let mut head = [0u8; 0x20];
    head[0..2].copy_from_slice(&3i16.to_be_bytes());
    head[2..4].copy_from_slice(&0x7Fi16.to_be_bytes());
    head[4..8].copy_from_slice(&(entry.len() as u32).to_be_bytes());
    head[10..12].copy_from_slice(&(-1i16).to_be_bytes());
    out.extend_from_slice(&head);
    out.extend_from_slice(entry);
    out.resize(out.len().div_ceil(0x20) * 0x20, 0);
    out
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (card, disc, cosmetic, no, seed, out) =
        (&a[1], &a[2], a[3].parse::<u8>().unwrap(), a[4].parse::<u32>().unwrap(), a[5].parse::<u64>().unwrap(), &a[6]);
    let f = by_cosmetic(u32::from(cosmetic)).expect("a fighter");
    let want_stored = a.get(7).map_or(skin_check::MAX_STORED - 4096, |s| s.parse().unwrap());
    let path = costume_file_path(PPLUS_ROOT, u32::from(f.kind), no).expect("a costume number");
    let name = path.rsplit('/').next().unwrap_or_default().to_owned();
    let vol = Fat32Volume::open(card).unwrap();
    let file = vol.read_file(&path).ok().unwrap_or_else(|| {
        let p = std::path::Path::new(disc).join("DATA/files/fighter").join(f.folder).join(&name);
        std::fs::read(&p).or_else(|_| std::fs::read(std::path::Path::new(disc).join("files/fighter").join(f.folder).join(&name))).unwrap()
    });
    let arc = unpack(&file).unwrap();
    let stock = skin_check::check_costume(&compress_lz77(&arc, true)).unwrap();
    let most = skin_check::max_memory(cosmetic).unwrap() - (stock.memory() - stock.unpacked);
    let want_unpacked = a.get(8).map_or(most - 4096, |s| s.parse().unwrap());
    // Noise: what is left of the stored size after the stock costume's own (LZ77 writes noise at
    // 9/8 of its size); zeros: the rest of the unpacked size. Adjusted twice against the real result.
    let base = compress_lz77(&arc, true).len();
    // (A fighter whose unpacked limit is close to its stock costume's size takes only that much.)
    let most_noise = want_unpacked.saturating_sub(arc.len() + 0x400);
    let mut noise = (want_stored.saturating_sub(base) * 8 / 9).saturating_sub(4096).min(most_noise);
    let mut packed = Vec::new();
    for _ in 0..3 {
        let zeros = want_unpacked.saturating_sub(arc.len() + noise + 0x200);
        let grown = append(&arc, &pad_entry(noise, zeros, seed));
        packed = compress_lz77(&grown, true);
        let over = packed.len() as i64 - want_stored as i64;
        if (-8192..=0).contains(&over) {
            break;
        }
        if over < 0 && noise == most_noise {
            break;
        }
        noise = ((noise as i64 - over * 8 / 9 - 2048).max(0) as usize).min(most_noise);
    }
    let c = skin_check::check_costume_for(&packed, cosmetic).unwrap_or_else(|e| panic!("{name}: {e}"));
    skin_check::same_skeletons(&c, &stock).unwrap();
    std::fs::write(out, &packed).unwrap();
    println!(
        "{name}: stored {} (limit {}), unpacked {} (limit {}), stock {} / {}",
        c.stored,
        skin_check::MAX_STORED,
        c.unpacked,
        most,
        file.len(),
        arc.len()
    );
}
