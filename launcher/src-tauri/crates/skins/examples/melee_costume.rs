//! Makes Melee costumes into Project+ ones, and says what the online check says of them:
//!
//!   cargo run -p ppo-skins --example melee_costume -- <out folder> <folder of stock Fit*00.pac> <PlFxNr.dat>..
//!
//! A fighter's own file goes with its costume after a plus: `PlGwNr.dat+PlGw.dat`. Of a folder, every costume in it, as an
//! import finds them. `--prints <PlGw.dat>..` says the
//! prints of a file's props, for tables.txt.

use ppo_skins::melee::{convert_to_fit, fighters, who, Source};
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--prints") {
        for file in &args[1..] {
            println!("{file}: {:?}", ppo_skins::melee::prints(&std::fs::read(file).unwrap()));
        }
        return;
    }
    let [out, stocks, files @ ..] = &args[..] else { panic!("<out folder> <folder of stock costumes> <Melee costume>..") };
    std::fs::create_dir_all(out).unwrap();
    for file in files {
        if Path::new(file).is_dir() {
            whole(Path::new(file), Path::new(out), Path::new(stocks));
            continue;
        }
        let (file, props) = file.split_once('+').map_or((file.as_str(), None), |(f, p)| (f, Some(p)));
        let Some((fighter, colour)) = who(&std::fs::read(file).unwrap(), file) else {
            println!("{file}: no Melee costume");
            continue;
        };
        let stock = std::fs::read(Path::new(stocks).join(format!("Fit{}00.pac", fighter.name))).unwrap();
        let stock = ppo_skins::costume_check::unpack(&stock).unwrap();
        let started = std::time::Instant::now();
        match made(file, props, &fighter, &colour, &stock) {
            Err(e) => println!("{file}: {e}"),
            Ok(made) => {
                let pac = ppo_skins::pack::packed_costume(&made.arc);
                let name = Path::new(file).file_stem().unwrap().to_string_lossy();
                std::fs::write(Path::new(out).join(format!("Fit{}00_{name}.pac", fighter.name)), &pac).unwrap();
                let cosmetic = ppo_skins::fighters::FIGHTERS.iter().find(|f| f.name == fighter.name).unwrap().cosmetic;
                let verdict = verdict(&pac, cosmetic, &stock);
                println!("{name}: {} triangles, {} bones matched, {} KB, {} ms, {verdict} {:?}", made.triangles, made.bones_matched, pac.len() / 1024, started.elapsed().as_millis(), made.notes);
            }
        }
    }
}

/// The costumes of a folder, as an import of it has them.
fn whole(dir: &Path, out: &Path, stocks: &Path) {
    fn walk(dir: &Path, base: &str, files: &mut Vec<ppo_skins::import::ArchiveFile>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let path = format!("{base}{}", e.file_name().to_string_lossy());
            if e.path().is_dir() {
                walk(&e.path(), &format!("{path}/"), files);
            } else if path.to_lowercase().ends_with(".dat") {
                files.push(ppo_skins::import::ArchiveFile { data: std::fs::read(e.path()).unwrap(), path });
            }
        }
    }
    let mut files = Vec::new();
    walk(dir, "", &mut files);
    let id = dir.file_name().unwrap().to_string_lossy();
    for (n, (fighter, name, path, file, costume)) in ppo_skins::melee::costumes(files).into_iter().enumerate() {
        let stock = std::fs::read(stocks.join(format!("Fit{}00.pac", fighter.name))).unwrap();
        let stock = ppo_skins::costume_check::unpack(&stock).unwrap();
        let said = match costume.convert(&file, &stock, fighter.cosmetic) {
            Err(e) => e,
            Ok(pac) => {
                std::fs::write(out.join(format!("Fit{}00_{id}_{n}.pac", fighter.name)), &pac).unwrap();
                verdict(&pac, fighter.cosmetic, &stock)
            }
        };
        println!("{id} {n} {} \"{name}\" {path}: {said}", fighter.name);
    }
}

fn verdict(pac: &[u8], cosmetic: u8, stock: &[u8]) -> String {
    match (skin_check::check_costume_for(pac, cosmetic), skin_check::check_unpacked(stock)) {
        (Ok(new), Ok(old)) => skin_check::same_skeletons(&new, &old).map_or_else(|e| format!("NOT SAFE: {e}"), |()| format!("safe online, {} of {} bytes", new.memory(), skin_check::max_memory(cosmetic).unwrap_or(0))),
        (Err(e), _) | (_, Err(e)) => format!("REFUSED: {e}"),
    }
}

/// The Ice Climbers are two files: `PlPp..` beside `PlNn..`.
fn made(file: &str, props: Option<&str>, fighter: &fighters::MeleeFighter, colour: &str, stock: &[u8]) -> Result<ppo_skins::melee::Converted, String> {
    let other = (fighter.code == "Pp").then(|| std::fs::read(file.replace("PlPp", "PlNn")).ok()).flatten();
    let props = props.map(|p| std::fs::read(p).unwrap());
    let (own, nana) = (std::fs::read(file).unwrap(), fighters::by_code("Nn").unwrap());
    let mut sources = vec![Source { file: &own, fighter, colour, props: props.as_deref() }];
    sources.extend(other.as_deref().map(|file| Source { file, fighter: &nana, colour, props: None }));
    let cosmetic = ppo_skins::fighters::FIGHTERS.iter().find(|f| f.name == fighter.name).unwrap().cosmetic;
    convert_to_fit(&sources, stock, |arc| skin_check::check_costume_for(&ppo_skins::pack::packed_costume(arc), cosmetic).is_ok())
}
