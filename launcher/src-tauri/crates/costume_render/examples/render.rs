//! Draws costume files' pictures, `<file>_csp.png`, `_bp.png` and `_stc.png`, one after the other, and times them:
//!
//!   cargo run --release -p costume_render --example render -- <out folder> <fighter | -> <costume.pac>..
//!
//! `-`: each file's own fighter, by its name (`FitMario05.pac`) or the one in it.

use costume_render::{render, Rgba};
use std::path::Path;
use std::time::Instant;

fn write(path: &Path, picture: &Rgba) {
    let file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut png = png::Encoder::new(file, picture.width, picture.height);
    png.set_color(png::ColorType::Rgba);
    png.write_header().unwrap().write_image_data(&picture.rgba).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, fighter, files @ ..] = &args[..] else { panic!("<out folder> <fighter | -> <costume.pac>..") };
    std::fs::create_dir_all(out).unwrap();
    for file in files {
        let pac = std::fs::read(file).unwrap();
        let name = Path::new(file).file_stem().unwrap().to_string_lossy().into_owned();
        let own = [name.clone(), costume_render::own_name(&pac)].into_iter().find(|n| n.starts_with("Fit")).unwrap_or_default();
        let own = own.trim_start_matches("Fit").trim_end_matches(|c: char| c.is_ascii_digit());
        let started = Instant::now();
        let made = render(&pac, if fighter == "-" { own } else { fighter });
        let took = started.elapsed().as_millis();
        match made {
            Ok(p) => {
                for (kind, picture) in [("csp", &p.csp), ("bp", &p.bp), ("stc", &p.stc)] {
                    write(&Path::new(out).join(format!("{name}_{kind}.png")), picture);
                }
                println!("{took:5} ms  {name}");
            }
            Err(e) => println!("{took:5} ms  {name}: {e}"),
        }
    }
}
