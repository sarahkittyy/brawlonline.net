//! Stages drawn as for their pictures on the stage select, `<n>-icon.png` and `<n>-wide.png`, and how long each took:
//!
//!     cargo run --release -p ppo-stages --example stage_pictures -- <out folder> <list of stage files>
//!
//! A line `card:<card>` of the list has all of Project+'s own on it.

use ppo_skins::import::encode_png;
use ppo_stages::fit::Read;
use ppo_stages::{layouts, picture};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, list] = &args[..] else { return Err("<out folder> <list>".into()) };
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut files: Vec<(String, Option<(i16, i16)>, Vec<u8>)> = Vec::new();
    for line in std::fs::read_to_string(list).map_err(|e| e.to_string())?.lines().filter(|l| !l.is_empty()) {
        if let Some(card) = line.strip_prefix("card:") {
            let vol = layouts::open(std::path::Path::new(card))?;
            for l in layouts::read(&vol, layouts::PPLUS_ROOT)? {
                let path = ppo_stages::check::card_path(layouts::PPLUS_ROOT, &l.files[0]);
                files.push((l.id.clone(), l.place.hides, vol.read_file(&path).map_err(|e| e.to_string())?));
            }
        } else {
            files.push((line.to_owned(), None, std::fs::read(line).map_err(|e| e.to_string())?));
        }
    }
    for (n, (name, hides, bytes)) in files.iter().enumerate() {
        let at = std::time::Instant::now();
        let made = Read::new(bytes).ok_or_else(|| "no stage".to_owned()).and_then(|r| picture::drawn(&r, *hides, &[(112, 96), (312, 65)]));
        let took = at.elapsed().as_millis();
        match made {
            Ok(p) => {
                for (what, img) in ["icon", "wide"].iter().zip(&p) {
                    std::fs::write(format!("{out}/{n}-{what}.png"), encode_png(img)?).map_err(|e| e.to_string())?;
                }
                println!("{n}\t{took} ms\t{name}");
            }
            Err(e) => println!("{n}\t{took} ms\t{name}\t{e}"),
        }
    }
    Ok(())
}
