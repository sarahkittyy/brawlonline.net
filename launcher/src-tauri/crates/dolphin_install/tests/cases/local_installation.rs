//! A Dolphin build already on disk: its User folder and its Dolphin.ini.

use crate::support::{exists, join, read, read_text, write, TempDir};
use ppo_dolphin_base::config::config::PartialSyncedDolphinSettings;
use ppo_dolphin_base::types::DolphinLaunchType;
use ppo_dolphin_install::local_installation::{LocalDolphinInstallation, SeedProgress};
use std::sync::{Arc, Mutex};

fn bytes(size: usize, seed: u8) -> Vec<u8> {
    vec![seed; size]
}

// LocalDolphinInstallation.ensureUserFolder (development template)

fn files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("Launcher/Project+ Netplay Launcher.dol", bytes(3000, 1)),
        ("Wii/sd.raw", bytes(200_000, 2)),
        ("Wii/title/data.bin", bytes(500, 3)),
        ("Config/Dolphin.ini", bytes(100, 4)),
        ("Logs/dolphin.log", bytes(50, 5)),
    ]
}
const TOTAL: u64 = 3000 + 200_000 + 500 + 100; // Logs/ is never copied

struct Template {
    _root: TempDir,
    dir: String,
    template: String,
    user_data: String,
}

impl Template {
    fn new() -> Template {
        let root = TempDir::new("local-install-");
        let dir = root.join(&["case-0"]);
        let template = join(&[&dir, "template-user"]);
        let user_data = join(&[&dir, "userData"]);
        for (rel, data) in files() {
            let mut parts = vec![template.as_str()];
            parts.extend(rel.split('/'));
            write(&join(&parts), data);
        }
        Template { _root: root, dir, template, user_data }
    }

    fn make(&self) -> LocalDolphinInstallation {
        LocalDolphinInstallation::new(DolphinLaunchType::Netplay, &join(&[&self.dir, "Dolphin.exe"]), &self.user_data, Some(&self.template), false)
    }
}

type Seen = Arc<Mutex<Vec<(u64, u64)>>>;

fn recorder(seen: &Seen) -> SeedProgress {
    let seen = seen.clone();
    Arc::new(move |d, t| seen.lock().unwrap().push((d, t)))
}

#[tokio::test]
async fn copies_the_template_once_with_progress_to_every_caller_at_the_same_time() {
    let t = Template::new();
    let a = t.make();
    let b = t.make();
    let (seen_a, seen_b): (Seen, Seen) = (Arc::default(), Arc::default());
    let (ra, rb, rc) =
        tokio::join!(a.ensure_user_folder(Some(recorder(&seen_a))), b.ensure_user_folder(Some(recorder(&seen_b))), a.ensure_user_folder(None));
    (ra.unwrap(), rb.unwrap(), rc.unwrap());
    for (rel, data) in files() {
        let mut parts = vec![a.user_folder()];
        parts.extend(rel.split('/'));
        let copy = join(&parts);
        if rel.starts_with("Logs/") {
            assert!(!exists(&copy));
        } else {
            assert_eq!(read(&copy), data);
        }
    }
    for seen in [&seen_a, &seen_b] {
        let seen = seen.lock().unwrap().clone();
        assert!(!seen.is_empty());
        for (i, (d, total)) in seen.iter().enumerate() {
            assert_eq!(*total, TOTAL);
            assert!(d <= total);
            if i > 0 {
                assert!(*d >= seen[i - 1].0);
            }
        }
        assert_eq!(seen[seen.len() - 1], (TOTAL, TOTAL));
    }
    assert_eq!(seen_a.lock().unwrap()[0], (0, TOTAL));

    // Done: nothing is copied again, no progress.
    let later: Seen = Arc::default();
    t.make().ensure_user_folder(Some(recorder(&later))).await.unwrap();
    assert!(later.lock().unwrap().is_empty());
}

#[tokio::test]
async fn after_an_interruption_copies_only_what_is_missing_and_never_keeps_a_truncated_file() {
    let t = Template::new();
    let inst = t.make();
    // What a killed seed leaves: the launcher DOL in place, the card only as a `.partial`.
    let dol = join(&[inst.user_folder(), "Launcher", "Project+ Netplay Launcher.dol"]);
    write(&dol, "the user's own DOL");
    write(&join(&[inst.user_folder(), "Wii", "sd.raw.partial"]), "half");

    let seen: Seen = Arc::default();
    inst.ensure_user_folder(Some(recorder(&seen))).await.unwrap();
    assert_eq!(read(&join(&[inst.user_folder(), "Wii", "sd.raw"])), bytes(200_000, 2));
    assert!(!exists(&join(&[inst.user_folder(), "Wii", "sd.raw.partial"])));
    // Existing files are never replaced.
    assert_eq!(read_text(&dol), "the user's own DOL");
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen[seen.len() - 1], (TOTAL - 3000, TOTAL - 3000));
    // The template is only read.
    assert_eq!(read(&join(&[&t.template, "Wii", "sd.raw"])), bytes(200_000, 2));
}

// LocalDolphinInstallation Dolphin.ini

struct Ini {
    _root: TempDir,
    dir: String,
    inst: LocalDolphinInstallation,
    ini_path: String,
}

impl Ini {
    fn new() -> Ini {
        let root = TempDir::new("local-install-");
        let dir = root.join(&["ini-0"]);
        let inst = LocalDolphinInstallation::new(DolphinLaunchType::Netplay, &join(&[&dir, "Dolphin.exe"]), &join(&[&dir, "data"]), None, false);
        let ini_path = join(&[inst.user_folder(), "Config", "Dolphin.ini"]);
        std::fs::create_dir_all(ppo_dolphin_base::node_path::dirname(&ini_path)).unwrap();
        Ini { _root: root, dir, inst, ini_path }
    }

    fn read_ini(&self) -> String {
        read_text(&self.ini_path)
    }
}

async fn play_repairs_a_dolphin_ini_that_overlapping_saves_garbled(eol: &str) {
    let c = Ini::new();
    // A user's netplay Dolphin.ini (IDs and paths replaced). Dolphin and the launcher have
    // saved it many times since, keeping the garbled lines as keys and adding back the keys
    // the lines swallowed, so [Analytics] and [SDL_Hints] show up twice.
    write(
        &c.ini_path,
        [
            "[Core]",
            "DefaultISO = E:\\Roms\\Wii\\SSBB_NTSC2.iso",
            "[Online]",
            "ReplayDir = C:\\Users\\player\\Documents\\Brawl Online",
            "SSaveReplays = TrueRReplayMonthlyFolders = True[[Analytics]ID = 11111111111111111111111111111111",
            "SaveReplays = True",
            "ReplayMonthlyFolders = True",
            "[General]",
            "WirelessMac = 00:17:ab:00:00:01",
            "ISOPaths = 1",
            "ISOPath0 = E:\\Roms\\Wii",
            "[NetPlay]",
            "TTraversalChoice = traversal[[SDL_Hints]SSDL_JOYSTICK_DIRECTINPUT = 1",
            "SDL_JOYSTICK_WGI = 0",
            "TraversalChoice = traversal",
            "[DSP]",
            "DSPThread = True",
            "[Analytics]",
            "ID = 22222222222222222222222222222222",
            "[SDL_Hints]",
            "SDL_JOYSTICK_DIRECTINPUT = 1",
            "SDL_JOYSTICK_WGI = 0",
            "",
        ]
        .join(eol),
    );

    c.inst
        .update_settings(&PartialSyncedDolphinSettings {
            replay_path: Some("C:\\Users\\player\\Documents\\Brawl Online".to_owned()),
            enable_netplay_replays: Some(false),
            enable_monthly_subfolders: Some(true),
            ..PartialSyncedDolphinSettings::default()
        })
        .await
        .unwrap();

    // The garbled keys are gone; keys saved whole after the garbling win over the ones
    // recovered from it (the second analytics ID).
    assert_eq!(
        c.read_ini(),
        [
            "[Core]",
            "DefaultISO = E:\\Roms\\Wii\\SSBB_NTSC2.iso",
            "[Online]",
            "ReplayDir = C:\\Users\\player\\Documents\\Brawl Online",
            "SaveReplays = False",
            "ReplayMonthlyFolders = True",
            "[General]",
            "WirelessMac = 00:17:ab:00:00:01",
            "ISOPaths = 1",
            "ISOPath0 = E:\\Roms\\Wii",
            "[NetPlay]",
            "SDL_JOYSTICK_WGI = 0",
            "TraversalChoice = traversal",
            "[DSP]",
            "DSPThread = True",
            "[Analytics]",
            "ID = 22222222222222222222222222222222",
            "[SDL_Hints]",
            "SDL_JOYSTICK_DIRECTINPUT = 1",
            "SDL_JOYSTICK_WGI = 0",
            "",
        ]
        .join("\n")
    );
}

#[tokio::test]
async fn play_repairs_a_dolphin_ini_that_overlapping_saves_garbled_lf() {
    play_repairs_a_dolphin_ini_that_overlapping_saves_garbled("\n").await;
}

#[tokio::test]
async fn play_repairs_a_dolphin_ini_that_overlapping_saves_garbled_crlf() {
    play_repairs_a_dolphin_ini_that_overlapping_saves_garbled("\r\n").await;
}

#[tokio::test]
async fn keeps_both_changes_when_the_iso_setting_saves_the_game_path_and_default_iso_at_once() {
    let c = Ini::new();
    write(&c.ini_path, "[Core]\r\nDefaultISO = E:\\Roms\\Wii\\SSBB_NTSC.iso\r\n");
    for round in 0..20 {
        let iso = join(&[&c.dir, &format!("Roms{round}"), &format!("SSBB_NTSC{}.iso", if round % 2 == 1 { "2" } else { "" })]);
        let game_dir = ppo_dolphin_base::node_path::dirname(&iso);
        // What a change of the isoPath setting runs.
        let (a, b) = tokio::join!(c.inst.add_game_path(&game_dir), c.inst.set_default_iso(&iso));
        (a.unwrap(), b.unwrap());
        assert_eq!(c.read_ini(), format!("[Core]\nDefaultISO = {iso}\n[General]\nISOPaths = 1\nISOPath0 = {game_dir}\n"));
    }
}
