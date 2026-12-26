//! `stock_skeletons <Project+ card> <out>`: the costumes and skeletons of a stock card, as
//! tools/pplus_packs/stock_skeletons.py packs them into src/stock_skeletons.lzma.
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_skins::card_costumes::Tables;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let [_, card, out] = &args[..] else { return Err("stock_skeletons <card> <out>".into()) };
    let vol = Fat32Volume::open(card).map_err(|e| e.to_string())?;
    std::fs::write(out, Tables::of_card(&vol)?.to_bytes()).map_err(|e| e.to_string())
}
