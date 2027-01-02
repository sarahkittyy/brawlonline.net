//! Makes Melee costumes into Project+ ones, and says what the online check says of them:
//!
//!   cargo run -p ppo-skins --example melee_costume -- <out folder> <folder of stock Fit*00.pac> <PlFxNr.dat>..

use ppo_skins::melee::{convert_to_fit, fighters, who, Source};
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, stocks, files @ ..] = &args[..] else { panic!("<out folder> <folder of stock costumes> <Melee costume>..") };
    std::fs::create_dir_all(out).unwrap();
    for file in files {
        let Some((fighter, colour)) = who(&std::fs::read(file).unwrap(), file) else {
            println!("{file}: no Melee costume");
            continue;
        };
        let stock = std::fs::read(Path::new(stocks).join(format!("Fit{}00.pac", fighter.name))).unwrap();
        let stock = ppo_skins::costume_check::unpack(&stock).unwrap();
        let started = std::time::Instant::now();
        match made(file, &fighter, &colour, &stock) {
            Err(e) => println!("{file}: {e}"),
            Ok(made) => {
                let pac = ppo_skins::pack::packed_costume(&made.arc);
                let name = Path::new(file).file_stem().unwrap().to_string_lossy();
                std::fs::write(Path::new(out).join(format!("Fit{}00_{name}.pac", fighter.name)), &pac).unwrap();
                let cosmetic = ppo_skins::fighters::FIGHTERS.iter().find(|f| f.name == fighter.name).unwrap().cosmetic;
                let verdict = match (skin_check::check_costume_for(&pac, cosmetic), skin_check::check_unpacked(&stock)) {
                    (Ok(new), Ok(old)) => skin_check::same_skeletons(&new, &old).map_or_else(|e| format!("NOT SAFE: {e}"), |()| format!("safe online, {} of {} bytes", new.memory(), skin_check::max_memory(cosmetic).unwrap_or(0))),
                    (Err(e), _) | (_, Err(e)) => format!("REFUSED: {e}"),
                };
                println!("{name}: {} triangles, {} bones matched, {} KB, {} ms, {verdict} {:?}", made.triangles, made.bones_matched, pac.len() / 1024, started.elapsed().as_millis(), made.notes);
            }
        }
    }
}

/// The Ice Climbers are two files: `PlPp..` beside `PlNn..`.
fn made(file: &str, fighter: &fighters::MeleeFighter, colour: &str, stock: &[u8]) -> Result<ppo_skins::melee::Converted, String> {
    let other = (fighter.code == "Pp").then(|| std::fs::read(file.replace("PlPp", "PlNn")).ok()).flatten();
    let (own, nana) = (std::fs::read(file).unwrap(), fighters::by_code("Nn").unwrap());
    let mut sources = vec![Source { file: &own, fighter, colour }];
    sources.extend(other.as_deref().map(|file| Source { file, fighter: &nana, colour }));
    let cosmetic = ppo_skins::fighters::FIGHTERS.iter().find(|f| f.name == fighter.name).unwrap().cosmetic;
    convert_to_fit(&sources, stock, |arc| skin_check::check_costume_for(&ppo_skins::pack::packed_costume(arc), cosmetic).is_ok())
}
