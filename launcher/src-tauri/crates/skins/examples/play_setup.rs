//! What Play starts Project+ with when skins are on, for a harness test (harness/tests/test_skin_online.py):
//! the skins imported into a library in `<user_data>` (checked against `<card>`, and the disc with `--disc`),
//! turned on, then the launcher's own `card_list` (Project+'s overlay with the extra slots and the online marker
//! files) and `Online/skins.json` in `<online_dir>`.
//!
//!     cargo run -p ppo-skins --example play_setup -- <user_data> <card> <online_dir> [--disc <dir>] <skin>...
//!
//! `--build <id> <folder> <card>`: another build in the list; each skin takes the place of its costume `--no <n>`, else
//! of the one it is named after (or the best one). `--tool <DolphinTool>`: `--disc` is an image. `--offline`: the list of a game alone, `--training`: Training Mode's, `--replays`: a replay's. `--keep`, without skins: what the game saved in the
//! last Dolphin goes on the card (`keep_written`). `--pplus-no <n>`: in Project+ the skins take the place of its
//! costume file `n`, instead of being extra costumes. `--others <slot>`: the others see them as the costume of that
//! CSS slot of Project+. `--wii <folder>`: what a real Wii's card with Brawl Online gets for the skins (`console_files`),
//! written there instead.
//!
//! Prints each skin's verdict and the own slots the game is told about.

use ppo_mod_pack::archive::{read, Limits};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_skins::card_list::{BuildCard, ListUse};
use ppo_skins::fighters::by_cosmetic;
use ppo_skins::import::{find_skins, ArchiveFile};
use ppo_skins::library::{Library, SkinSource};
use ppo_skins::library_setup::{console_files, ConsoleCard};
use ppo_skins::pack::{disc_reader, wanted};
use ppo_skins::replace::{default_slot, named_number, BuildCostumes};
use std::path::{Path, PathBuf};

fn main() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let disc = args.iter().position(|a| a == "--disc").map(|i| {
        let d = args.remove(i + 1);
        args.remove(i);
        d
    });
    let tool = args.iter().position(|a| a == "--tool").map(|i| {
        args.remove(i);
        args.remove(i)
    });
    if let Some(d) = disc.clone() {
        let tool = tool.clone().unwrap_or_default();
        ppo_skins::library_setup::use_disc(std::sync::Arc::new(move || Some((d.clone(), tool.clone()))));
    }
    let offline = args.iter().position(|a| a == "--offline").map(|i| args.remove(i)).is_some();
    let training = args.iter().position(|a| a == "--training").map(|i| args.remove(i)).is_some();
    let replays = args.iter().position(|a| a == "--replays").map(|i| args.remove(i)).is_some();
    let other = args.iter().position(|a| a == "--build").map(|i| {
        args.remove(i);
        (args.remove(i), args.remove(i), PathBuf::from(args.remove(i)))
    });
    let no = args.iter().position(|a| a == "--no").map(|i| {
        args.remove(i);
        args.remove(i).parse::<u32>().expect("--no <n>")
    });
    let pplus_no = args.iter().position(|a| a == "--pplus-no").map(|i| {
        args.remove(i);
        args.remove(i).parse::<u32>().expect("--pplus-no <n>")
    });
    let others = args.iter().position(|a| a == "--others").map(|i| {
        args.remove(i);
        args.remove(i).parse::<u32>().expect("--others <slot>")
    });
    let wii = args.iter().position(|a| a == "--wii").map(|i| {
        args.remove(i);
        PathBuf::from(args.remove(i))
    });
    if args.get(1).is_some_and(|a| a == "--keep") {
        ppo_skins::card_list::keep_written(Path::new(&args[0]));
        return Ok(());
    }
    if args.len() < 4 && !(args.len() == 3 && (training || replays)) {
        return Err(
            "usage: play_setup <user_data> <card> <online_dir> [--disc <dir>] <skin>...".into(),
        );
    }
    let (user_data, card, online_dir) = (
        PathBuf::from(&args[0]),
        PathBuf::from(&args[1]),
        PathBuf::from(&args[2]),
    );
    let mut lib =
        Library::open(&user_data).with_disc(disc.as_deref().map(|d| disc_reader(d, tool.as_deref())));
    for skin in &args[3..] {
        let bytes = std::fs::read(skin).map_err(|e| format!("{skin}: {e}"))?;
        let got = read(&bytes, skin, &wanted, Limits::default())?;
        let files = got
            .entries
            .into_iter()
            .map(|e| ArchiveFile {
                path: e.path,
                data: e.data,
            })
            .collect();
        let stem = Path::new(skin)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let result = lib.add(find_skins(files), Some(&card), SkinSource::File, &stem)?;
        for s in &result.added {
            println!(
                "{} {}: {:?} {:?}",
                s.name,
                &s.sha256[..12],
                s.checks.verdict,
                s.checks.findings
            );
            if let (Some((id, folder, card)), Some(fighter)) = (&other, by_cosmetic(s.fighter)) {
                let vol = Fat32Volume::open(card).map_err(|e| e.to_string())?;
                let read = std::time::Instant::now();
                let pac = std::fs::read(lib.pac_path(&s.sha256)).map_err(|e| e.to_string())?;
                let disc = disc.as_deref().map(|d| disc_reader(d, tool.as_deref()));
                let costumes = BuildCostumes::read(&vol, &format!("/{folder}"), fighter, disc.as_ref(), None)?;
                let slots = costumes.slots(&pac);
                let taken = lib.replaced(id, s.fighter, &s.sha256);
                let no = no.or(default_slot(&slots, named_number(s.origin.as_deref(), fighter), &taken));
                println!("{}: {slots:?} -> {no:?} in {:?}", costumes.describe(), read.elapsed());
                lib.set_replace(&s.sha256, id, no)?;
            }
            match pplus_no {
                Some(no) => lib.set_replace(&s.sha256, "pplus", Some(no))?,
                None if s.checks.usable() => lib.set_enabled(&s.sha256, true)?,
                None => {}
            }
            lib.set_fallback(&s.sha256, others)?;
        }
        for r in &result.refused {
            println!("refused: {r:?}");
        }
    }
    if let Some(to) = wii {
        let made = console_files(&user_data, &card, ConsoleCard { online: true, slots: true }, None)?;
        println!("{} skins; left out: {:?}", made.on, made.left_out);
        let hosted = made.hosted.into_iter().map(|f| (f.path, std::fs::read(&f.host).expect("a library file")));
        for (path, data) in made.files.into_iter().map(|f| (f.path, f.data)).chain(hosted) {
            let file = to.join(path.trim_start_matches('/'));
            std::fs::create_dir_all(file.parent().unwrap()).and_then(|()| std::fs::write(&file, data)).map_err(|e| format!("{}: {e}", file.display()))?;
        }
        return Ok(());
    }
    let mut builds = vec![BuildCard { id: "pplus".into(), name: "Project+".into(), card, folder: "Project+".into() }];
    builds.extend(other.map(|(id, folder, card)| BuildCard { id: id.clone(), name: id, card, folder }));
    let use_ = match (offline, training, replays) {
        (true, _, _) => ListUse::Offline,
        (_, true, _) => ListUse::Training,
        (_, _, true) => ListUse::Replays { running: false },
        _ => ListUse::Play { running: false },
    };
    let start = std::time::Instant::now();
    let log = ppo_core::log::capture();
    let list = ppo_skins::library_setup::card_list(&user_data, &online_dir, &builds, use_, &|_| Default::default())?;
    println!("list: {} in {:?}", list.display(), start.elapsed());
    for line in log.take() {
        println!("log: {line:?}");
    }
    println!("{}", std::fs::read_to_string(&list).map_err(|e| e.to_string())?);
    let skins_json = std::fs::read_to_string(online_dir.join("skins.json")).unwrap_or_default();
    println!("skins.json: {}", skins_json.replace('\n', " "));
    Ok(())
}
