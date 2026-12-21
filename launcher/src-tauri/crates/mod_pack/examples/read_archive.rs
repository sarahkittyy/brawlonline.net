//! `read_archive <file>...`: what each archive holds and how long reading its costumes and pictures
//! takes (the corpus check of docs/design/skins-library.md §10.2).
use ppo_mod_pack::archive::{read, Limits};
use std::time::Instant;

fn main() {
    for path in std::env::args().skip(1) {
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                println!("{path}: {e}");
                continue;
            }
        };
        let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned();
        let started = Instant::now();
        let want = |p: &str, _: u64| {
            let l = p.to_lowercase();
            l.ends_with(".pac") || l.ends_with(".pcs") || l.ends_with(".png")
        };
        match read(&bytes, &name, &want, Limits::default()) {
            Ok(a) => {
                let size: usize = a.entries.iter().map(|e| e.data.len()).sum();
                println!("{name}: {:?} {} bytes -> {} wanted ({size} bytes), {} skipped, {:?}", a.formats, bytes.len(), a.entries.len(), a.skipped.len(), started.elapsed());
                for e in &a.entries {
                    println!("  + {} {}", e.path, e.data.len());
                }
                for s in &a.skipped {
                    match &s.error {
                        Some(e) => println!("  ! {} {} {e:?}", s.path, s.size),
                        None => println!("  - {} {}", s.path, s.size),
                    }
                }
            }
            Err(e) => println!("{name}: ERROR {e}"),
        }
    }
}
