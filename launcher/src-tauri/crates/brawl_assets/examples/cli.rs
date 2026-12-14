//! Development CLI for the Brawl asset extraction (the port of `src/brawl_assets/cli.ts`; not part of the launcher).
//!
//!   cargo run -p ppo-brawl-assets --example cli -- --disc-folder <.../DATA/files> [--sd <sd.raw>] [--out <dir>]
//!   cargo run -p ppo-brawl-assets --example cli -- --iso <game.iso> --dolphin-tool <DolphinTool.exe> ...
//!   ... survey <disc|sd>:<relative path> [<regex>]    lists every texture / font in an archive
//!   ... sounds [<regex>] [--details]                  lists the sound archive's sounds (id, name, type, file, group)
//!   ... sound-export <name|id> <out.wav> [--origin disc|sd]   decodes one wave sound to a WAV file
//!
//! The filters are the `regex` crate's expressions (JavaScript's in the original: the same for plain ones).
//
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;

use indexmap::IndexSet;
use ppo_brawl_assets::catalog::{Origin, SoundCandidate};
use ppo_brawl_assets::extract::{extract_brawl_assets, DiscInput, ExtractOptions};
use ppo_brawl_assets::formats::brsar::{file_groups, sound_type, sound_type_name};
use ppo_brawl_assets::formats::container::{find_fonts, find_textures};
use ppo_brawl_assets::formats::rfnt::parse_rfnt;
use ppo_brawl_assets::formats::rwsd::wave_encoding_name;
use ppo_brawl_assets::sounds::SoundLibrary;
use ppo_brawl_assets::sources::{
    DiscFolderSource, DiscIsoOptions, DiscIsoSource, FileData, GameFileSource, SdSource,
};
use ppo_brawl_assets::wav::encode_wav;
use ppo_brawl_assets::{Error, Result};
use ppo_common::js::number_to_string;

/// A flag's value: the word after it, or `true` when another flag (or nothing) follows.
enum Flag {
    Text(String),
    Set,
}

#[derive(Default)]
struct Args {
    positional: Vec<String>,
    flags: HashMap<String, Flag>,
}

impl Args {
    fn text(&self, key: &str) -> Option<&str> {
        match self.flags.get(key) {
            Some(Flag::Text(v)) => Some(v),
            _ => None,
        }
    }

    fn set(&self, key: &str) -> bool {
        self.flags.contains_key(key)
    }

    fn at(&self, n: usize) -> Option<&str> {
        self.positional.get(n).map(String::as_str)
    }
}

fn parse_args(argv: &[String]) -> Args {
    let mut out = Args::default();
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        if let Some(key) = a.strip_prefix("--") {
            match argv.get(i + 1) {
                Some(next) if !next.starts_with("--") => {
                    out.flags.insert(key.to_string(), Flag::Text(next.clone()));
                    i += 1;
                }
                _ => {
                    out.flags.insert(key.to_string(), Flag::Set);
                }
            }
        } else {
            out.positional.push(a.clone());
        }
        i += 1;
    }
    out
}

const USAGE: &str = "Usage:
  cli.ts (--disc-folder <dir> | --iso <image> --dolphin-tool <exe>) [--sd <sd.raw or folder>] [--out <dir>] [--all-costumes]
  cli.ts (--disc-folder <dir> | --iso ...) [--sd ...] survey <disc|sd>:<path> [<regex>]
  cli.ts (--disc-folder <dir> | --iso ...) [--sd ...] sounds [<regex>] [--details]
  cli.ts (--disc-folder <dir> | --iso ...) [--sd ...] sound-export <name|id> <out.wav> [--origin disc|sd]";

fn disc_input(args: &Args) -> Result<DiscInput> {
    if let Some(path) = args.text("disc-folder") {
        return Ok(DiscInput::Folder { path: path.to_string() });
    }
    if let (Some(path), Some(tool)) = (args.text("iso"), args.text("dolphin-tool")) {
        return Ok(DiscInput::Iso { path: path.to_string(), dolphin_tool_path: tool.to_string() });
    }
    Err(Error::new(USAGE))
}

fn open_disc(disc: &DiscInput) -> Result<Box<dyn GameFileSource>> {
    Ok(match disc {
        DiscInput::Folder { path } => Box::new(DiscFolderSource::open(path)?),
        DiscInput::Iso { path, dolphin_tool_path } => Box::new(DiscIsoSource::open(DiscIsoOptions {
            iso_path: path.clone(),
            dolphin_tool_path: dolphin_tool_path.clone(),
            tmp_dir: None,
            exec: None,
        })?),
    })
}

fn regex(filter: Option<&str>, ignore_case: bool) -> Result<Option<regex::Regex>> {
    let Some(filter) = filter else {
        return Ok(None);
    };
    regex::RegexBuilder::new(filter)
        .case_insensitive(ignore_case)
        .build()
        .map(Some)
        .map_err(|e| Error::new(format!("Invalid regular expression: /{filter}/: {e}")))
}

fn survey(args: &Args, spec: &str, filter: Option<&str>) -> Result<()> {
    // `spec.split(/:(.+)/)`
    let (origin, rel) = match spec.split_once(':') {
        Some((origin, rel)) if !rel.is_empty() => (origin, rel),
        _ => return Err(Error::new(USAGE)),
    };
    let disc = disc_input(args)?;
    let mut src: Box<dyn GameFileSource> =
        if origin == "sd" { Box::new(SdSource::open(args.text("sd").unwrap_or("undefined"))?) } else { open_disc(&disc)? };
    let body = (|| {
        let Some(buf) = src.read(rel)? else {
            return Err(Error::new(format!("{spec}: not found")));
        };
        let re = regex(filter, false)?;
        for t in find_textures(&buf)? {
            if re.as_ref().is_none_or(|re| re.is_match(&t.path)) {
                let palette = if t.palette.is_some() { " +PLT0" } else { "" };
                println!("tex  {}  {} {}x{}{palette}", t.path, t.tex.format_name, t.tex.width, t.tex.height);
            }
        }
        for (path, data) in find_fonts(&buf)? {
            let r = parse_rfnt(&data)?;
            println!(
                "font {}  {} cell {}x{} baseline {} sheets {}x{}x{} chars {}",
                if path.is_empty() { "<root>" } else { &path },
                r.sheet_format_name,
                r.cell_width,
                r.cell_height,
                r.baseline,
                r.sheet_count,
                r.sheet_width,
                r.sheet_height,
                r.code_to_glyph.len()
            );
        }
        Ok(())
    })();
    src.close()?;
    body
}

fn with_sounds(args: &Args, f: impl FnOnce(&mut SoundLibrary) -> Result<()>) -> Result<()> {
    let mut disc = open_disc(&disc_input(args)?)?;
    let mut sd = match args.text("sd") {
        Some(path) => Some(SdSource::open(path)?),
        None => None,
    };
    let mut files: HashMap<String, Result<Option<FileData>>> = HashMap::new();
    let body = {
        let (disc, sd) = (&mut disc, &mut sd);
        let mut lib = SoundLibrary::new(|origin: Origin, file: &str| {
            let src: &mut dyn GameFileSource = match origin {
                Origin::Sd => match sd {
                    Some(sd) => sd,
                    None => return Ok(None),
                },
                Origin::Disc => &mut **disc,
            };
            files.entry(format!("{origin}:{file}")).or_insert_with(|| src.read(file)).clone()
        });
        f(&mut lib)
    };
    if let Some(sd) = &mut sd {
        sd.close()?;
    }
    disc.close()?;
    body
}

/// A sound's name for the library, which keeps the catalog's (that live as long as the program).
fn candidate(origin: Origin, sound: &str) -> SoundCandidate {
    SoundCandidate { origin, sound: Box::leak(sound.to_string().into_boxed_str()) }
}

fn list_sounds(args: &Args, filter: Option<&str>) -> Result<()> {
    with_sounds(args, |lib| {
        let Some(archive) = lib.archive(Origin::Disc)? else {
            return Err(Error::new("no sound archive on the disc"));
        };
        let brsar = &archive.brsar;
        let re = regex(filter, true)?;
        for s in &brsar.sounds {
            if re.as_ref().is_some_and(|re| !re.is_match(&s.name)) {
                continue;
            }
            let groups: IndexSet<String> = file_groups(brsar, s.file_id)
                .iter()
                .map(|g| format!("{}:{}", g.id, g.name.as_deref().unwrap_or("-")))
                .collect();
            let kind = sound_type_name(s.sound_type).map_or_else(|| s.sound_type.to_string(), str::to_string);
            let groups = groups.into_iter().collect::<Vec<_>>().join(",");
            let mut line = format!("{}\t{}\t{kind}\tfile {}\tentry {}\tgroup {groups}", s.id, s.name, s.file_id, s.index);
            if args.set("details") && s.sound_type == sound_type::WAVE {
                match lib.load(&candidate(Origin::Disc, &s.name)) {
                    Ok(Some(l)) => {
                        let w = &l.decoded.wave;
                        line += &format!(
                            "\t{} {}ch {} Hz {} ms{}",
                            wave_encoding_name(w.encoding).unwrap_or("undefined"),
                            w.channels.len(),
                            number_to_string(l.decoded.sample_rate),
                            number_to_string(l.duration_ms),
                            if w.looped { " loop" } else { "" }
                        );
                    }
                    Ok(None) => {}
                    Err(err) => line += &format!("\t({})", err.message),
                }
            }
            println!("{line}");
        }
        Ok(())
    })
}

fn export_sound(args: &Args, name_or_id: Option<&str>, out: Option<&str>) -> Result<()> {
    let (Some(name_or_id), Some(out)) = (name_or_id.filter(|s| !s.is_empty()), out.filter(|s| !s.is_empty())) else {
        return Err(Error::new(USAGE));
    };
    let origin = if args.text("origin") == Some("sd") { Origin::Sd } else { Origin::Disc };
    with_sounds(args, |lib| {
        let archive = lib.archive(Origin::Disc)?;
        let sound = if name_or_id.bytes().all(|b| b.is_ascii_digit()) {
            let id = name_or_id.parse::<usize>().ok();
            archive.as_ref().and_then(|a| a.brsar.sounds.get(id?)).map(|s| s.name.clone())
        } else {
            Some(name_or_id.to_string())
        };
        let loaded = match sound.filter(|s| !s.is_empty()) {
            Some(sound) => lib.load(&candidate(origin, &sound))?,
            None => None,
        };
        let Some(l) = loaded else {
            let hint = if origin == Origin::Sd { " (or not replaced on the SD card)" } else { "" };
            return Err(Error::new(format!("{name_or_id}: not found{hint}")));
        };
        std::fs::write(out, encode_wav(l.decoded.sample_rate, &l.decoded.channels)?)
            .map_err(|e| Error::io_path(&e, "open", out))?;
        let Some(group) = &l.group else {
            return Err(Error::new("Cannot read properties of undefined (reading 'name')"));
        };
        println!(
            "{} {} ({}) from {origin}:{} -> {out}: {}ch {} Hz {} ms",
            l.sound.id,
            l.sound.name,
            group.name.as_deref().unwrap_or("undefined"),
            l.source,
            l.decoded.channels.len(),
            number_to_string(l.decoded.sample_rate),
            number_to_string(l.duration_ms)
        );
        Ok(())
    })
}

fn keys(v: &serde_json::Value) -> Vec<&str> {
    v.as_object().map(|m| m.keys().map(String::as_str).collect()).unwrap_or_default()
}

fn or_dash(text: String) -> String {
    if text.is_empty() {
        "-".to_string()
    } else {
        text
    }
}

fn run() -> Result<()> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = parse_args(&argv);
    if args.set("help") || args.set("h") {
        println!("{USAGE}");
        return Ok(());
    }
    match args.at(0) {
        Some("survey") => return survey(&args, args.at(1).unwrap_or(""), args.at(2)),
        Some("sounds") => return list_sounds(&args, args.at(1)),
        Some("sound-export") => return export_sound(&args, args.at(1), args.at(2)),
        _ => {}
    }
    // The original's default is `.asset-cache` in the launcher's folder.
    let default_out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.asset-cache");
    let out = args.text("out").map_or_else(|| default_out.to_string_lossy().into_owned(), str::to_string);
    let started = std::time::Instant::now();
    let mut last = String::new();
    let mut on_progress = |done: u32, total: u32, label: &str| {
        let line = format!("[{done}/{total}] {label}");
        if line != last {
            println!("{line}");
            last = line;
        }
    };
    let manifest = extract_brawl_assets(ExtractOptions {
        disc: Some(disc_input(&args)?),
        sd_raw_path: args.text("sd").map(str::to_string),
        cache_dir: out.clone(),
        on_progress: Some(&mut on_progress),
        all_costumes: args.set("all-costumes"),
        tmp_dir: None,
    })?;
    println!("\nWrote {out} in {:.1}s", started.elapsed().as_secs_f64());
    println!("textures: {}", or_dash(keys(&manifest["textures"]).join(", ")));
    println!("fonts:    {}", or_dash(keys(&manifest["fonts"]).join(", ")));
    println!("stocks:   {}", keys(&manifest["stocks"]).len());
    let sounds: Vec<String> = manifest["sounds"]
        .as_object()
        .map(|sounds| {
            sounds
                .iter()
                .map(|(k, v)| {
                    let ms = v["durationMs"].as_f64().map_or_else(|| "null".to_string(), number_to_string);
                    format!("{k} ({}, {ms} ms, {})", v["sound"].as_str().unwrap_or(""), v["origin"].as_str().unwrap_or(""))
                })
                .collect()
        })
        .unwrap_or_default();
    println!("sounds:   {}", or_dash(sounds.join(", ")));
    println!("missing:  {}", or_dash(manifest.missing().join(", ")));
    if !manifest.warnings().is_empty() {
        println!("warnings:\n  {}", manifest.warnings().join("\n  "));
    }
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("{}", err.message);
        std::process::exit(1);
    }
}
