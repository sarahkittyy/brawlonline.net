//! Cases of src/disc_info.rs.

use std::sync::{Arc, Mutex};

use ppo_common::node_error::NodeError;
use ppo_dolphin_base::dolphin_tool::ExecFn;
use ppo_dolphin_base::error::DolphinError;
use ppo_dolphin_base::game_data::{ByteProgress, DiscPlatform as GdPlatform, GameData};
use ppo_dolphin_base::js::JsNumber;
use ppo_dolphin_base::brawl_disc::BRAWL_NTSC_U_DISC;
use ppo_dolphin_mods::disc_info::*;
use ppo_dolphin_mods::types::{default_controller, DiscPlatform};
use sha1::Digest;

use crate::common::TempDir;

// describe("disc info")

#[test]
fn reads_dolphintool_s_header_a_wii_disc_has_a_title_id() {
    let wii = parse_header_json(
        "{\"country\":\"USA\",\"game_id\":\"SMNE01\",\"internal_name\":\"New SUPER MARIO BROS. Wii\",\"region\":\"NTSC-U\",\"revision\":2,\"title_id\":281476374285893}",
    )
    .unwrap();
    assert_eq!(
        wii,
        DiscInfo {
            game_id: "SMNE01".into(),
            title: "New SUPER MARIO BROS. Wii".into(),
            revision: 2.0,
            platform: DiscPlatform::Wii,
            title_id: Some("00010000534d4e45".into()),
        }
    );
    let gc = parse_header_json("{\"game_id\":\"GALE01\",\"internal_name\":\"Super Smash Bros Melee\",\"revision\":2}").unwrap();
    assert_eq!(gc.platform, DiscPlatform::Gamecube);
    assert_eq!(gc.title_id, None);
}

#[test]
fn refuses_what_is_not_a_disc() {
    assert!(parse_header_json("Error: Unable to open input file").unwrap_err().message.contains("not a GameCube or Wii disc"));
    assert!(parse_header_json("{\"game_id\":\"../x\"}").unwrap_err().message.contains("not a GameCube or Wii disc"));
}

type Calls = Arc<Mutex<Vec<Vec<String>>>>;

fn exec_with(calls: Calls, answer: fn(&[String]) -> String) -> ExecFn {
    Arc::new(move |file, args, _timeout| {
        let mut call = vec![file];
        call.extend(args.iter().cloned());
        calls.lock().unwrap().push(call);
        let out = answer(&args);
        Box::pin(async move { Ok::<_, DolphinError>(out) })
    })
}

#[tokio::test]
async fn runs_dolphintool_with_the_disc_as_one_argument() {
    let calls: Calls = Arc::default();
    let exec = exec_with(calls.clone(), |args| {
        if args[0] == "header" {
            "{\"game_id\":\"RSBE01\",\"internal_name\":\"SUPER SMASH BROS. BRAWL\",\"revision\":2,\"title_id\":1}".into()
        } else {
            "9AC7242A5FEEBE1D0A6E2775C21F482C471B2240\n".into()
        }
    });
    let disc = "C:/Games/My Games (USA)/Brawl.rvz";
    assert_eq!(read_disc_info("tool", disc, Some(exec.clone())).await.unwrap().game_id, "RSBE01");
    assert_eq!(disc_content_sha1("tool", disc, Some(exec)).await.unwrap(), "9ac7242a5feebe1d0a6e2775c21f482c471b2240");
    let calls = calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0], ["tool", "header", "-i", disc, "-j"]);
    // ["tool", "verify", "-u", expect.any(String), "-i", disc, "-a", "sha1"]
    assert_eq!(calls[1].len(), 8);
    assert_eq!(calls[1][..3], ["tool", "verify", "-u"]);
    assert_eq!(calls[1][4..], ["-i", disc, "-a", "sha1"]);
    let failing = exec_with(Arc::default(), |_| "Error: no hash".into());
    assert!(disc_content_sha1("tool", disc, Some(failing)).await.unwrap_err().message.contains("Could not check"));
}

#[tokio::test]
async fn hashes_a_plain_disc_image_itself_with_progress_and_leaves_other_formats_to_dolphintool() {
    let dir = TempDir::new("mods-disc-");
    // A Wii disc's header: its magic at 0x18; a GameCube disc's at 0x1C.
    let mut wii = vec![7u8; 0x10000];
    wii[0x18..0x1c].copy_from_slice(&0x5d1c9ea3u32.to_be_bytes());
    let mut gc = vec![3u8; 0x400];
    gc[0x1c..0x20].copy_from_slice(&0xc2339f3du32.to_be_bytes());
    // An RVZ starts with its own header ("RVZ\x01"), the disc's header further in.
    let mut rvz = b"RVZ\x01".to_vec();
    rvz.extend(vec![0u8; 0x400]);
    let (f_wii, f_gc, f_rvz, f_split, f_tiny) =
        (dir.join(&["Brawl.iso"]), dir.join(&["Melee.gcm"]), dir.join(&["Brawl.rvz"]), dir.join(&["Brawl.part0.iso"]), dir.join(&["tiny.iso"]));
    std::fs::write(&f_wii, &wii).unwrap();
    std::fs::write(&f_gc, &gc).unwrap();
    std::fs::write(&f_rvz, &rvz).unwrap();
    std::fs::write(&f_split, &wii).unwrap();
    std::fs::write(&f_tiny, "short").unwrap();
    assert!(is_plain_disc_image(&f_wii).await.unwrap());
    assert!(is_plain_disc_image(&f_gc).await.unwrap());
    assert!(!is_plain_disc_image(&f_rvz).await.unwrap());
    assert!(!is_plain_disc_image(&f_split).await.unwrap());
    assert!(!is_plain_disc_image(&f_tiny).await.unwrap());

    let calls: Calls = Arc::default();
    let exec = exec_with(calls.clone(), |_| "0E95949AC585F357E79FCD34B20670B5DCA97AC2\n".into());
    let seen = Arc::new(Mutex::new(Vec::<f64>::new()));
    let s = seen.clone();
    let progress: ByteProgress = Arc::new(move |done, _| s.lock().unwrap().push(done));
    let plain = disc_content_sha1_with_progress("tool", &f_wii, Some(progress), Some(exec.clone())).await.unwrap();
    let want: String = sha1::Sha1::digest(&wii).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(plain, want);
    assert_eq!(seen.lock().unwrap().last().copied(), Some(wii.len() as f64));
    assert!(calls.lock().unwrap().is_empty());
    assert_eq!(disc_content_sha1_with_progress("tool", &f_rvz, None, Some(exec)).await.unwrap(), "0e95949ac585f357e79fcd34b20670b5dca97ac2");
    let calls = calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0][1..3], ["verify", "-u"]);
    assert_eq!(calls[0][4..], ["-i", f_rvz.as_str(), "-a", "sha1"]);
}

fn data(game_data: Option<&'static str>, platform: GdPlatform) -> ReadGameDataFn {
    Arc::new(move |_, _, _| {
        Box::pin(async move {
            Ok::<_, NodeError>(GameData {
                game_id: "RSBE01".into(),
                revision: JsNumber(1.0),
                platform,
                data_offset: Some(JsNumber(0xf800000 as f64)),
                tmd_sha1: None,
                h3_ok: true,
                used_block_errors: Some(JsNumber(0.0)),
                unused_block_errors: Some(JsNumber(0.0)),
                game_data: game_data.map(str::to_owned),
            })
        })
    })
}

#[tokio::test]
async fn names_a_disc_by_its_game_data_brawl_rev_1_and_rev_2_as_one_a_disc_without_game_data_by_its_contents() {
    let contents: ContentSha1Fn = Arc::new(|_, _, _| Box::pin(async { Ok("c".repeat(40)) }));
    let id = |disc: &'static str, d: ReadGameDataFn| {
        let c = contents.clone();
        async move { disc_identity("tool", disc, None, Some(d), Some(c)).await.unwrap() }
    };
    assert_eq!(id("rev1.iso", data(Some("0d79fc54ef81e223b65eb8d4b1854643fc677554"), GdPlatform::Wii)).await, BRAWL_NTSC_U_DISC);
    assert_eq!(id("rev2.wbfs", data(Some("e6ae2404f96cff10be1c4dda8559001c3a7dfd34"), GdPlatform::Wii)).await, BRAWL_NTSC_U_DISC);
    let eights: &'static str = Box::leak("8".repeat(40).into_boxed_str());
    assert_eq!(id("nsmbw.rvz", data(Some(eights), GdPlatform::Wii)).await, "8".repeat(40));
    // Damaged or modified, or a GameCube disc: its contents, as before.
    assert_eq!(id("damaged.wbfs", data(None, GdPlatform::Wii)).await, "c".repeat(40));
    assert_eq!(id("melee.iso", data(None, GdPlatform::Gamecube)).await, "c".repeat(40));
}

#[test]
fn knows_what_controller_a_game_is_made_for() {
    use ppo_dolphin_mods::types::DiscPlatform::{Gamecube, Wii};
    use ppo_dolphin_mods::types::ModsController::{Gc, Wiimote};
    assert_eq!(default_controller(Some("SMNE01"), Some(Wii), None), Wiimote);
    assert_eq!(default_controller(Some("RSBE01"), Some(Wii), None), Gc);
    assert_eq!(default_controller(Some("GALE01"), Some(Gamecube), None), Gc);
    // Virtual Console WADs: a GameCube controller (Nintendo 64, SNES); WiiWare a Wii Remote.
    assert_eq!(default_controller(Some("NALE01"), Some(Wii), Some("000100014e414c45")), Gc);
    assert_eq!(default_controller(Some("JAAE01"), Some(Wii), Some("000100014a414145")), Gc);
    assert_eq!(default_controller(Some("WPPE01"), Some(Wii), Some("0001000157505045")), Wiimote);
    // A disc whose ID starts with a Virtual Console letter is still a Wii disc.
    assert_eq!(default_controller(Some("NBGE01"), Some(Wii), Some("000100004e424745")), Wiimote);
    assert!(is_brawl_game_id(Some("RSBP01")));
}
