//! The mods' portraits kept in the asset cache (AlephZeroChill's cases of PR #92, and the port's own).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use futures::FutureExt;
use ppo_brawl_assets::formats::brres::{build_brres, build_tex0};
use ppo_brawl_assets::formats::gx::gx_format;
use ppo_brawl_assets::png::decode_png;
use ppo_game_assets::game_character_icons::GameCharacterIcons;
use ppo_game_assets::game_stage_icons::{find_card_fn, GameCard};
use serde_json::Value;

use crate::common::Scratch;

/// A card as a folder with one character, Cloud (kind 0x4F, cosmetic id 121).
fn write_card(card: &std::path::Path, fill: u8) {
    let pf = card.join("rex_").join("pf");
    let (configs, portraits) = (pf.join("BrawlEx").join("CosmeticConfig"), pf.join("info").join("portrite"));
    std::fs::create_dir_all(&configs).unwrap();
    std::fs::create_dir_all(&portraits).unwrap();
    let mut cosmetic = vec![0; 0x40];
    cosmetic[..4].copy_from_slice(b"COSC");
    cosmetic[0x10] = 121;
    cosmetic[0x20..0x25].copy_from_slice(b"Cloud");
    std::fs::write(configs.join("Cosmetic4F.dat"), cosmetic).unwrap();
    let picture = build_brres(&[("InfFace.6051", build_tex0(gx_format::I8, 24, 24, &[fill; 24 * 24]))], &[]);
    std::fs::write(portraits.join("InfFace6051.brres"), picture).unwrap();
}

/// The icons over `<scratch>/cache`, the card of every game asked for being `<scratch>/card`; and how often one was
/// looked for.
fn icons(scratch: &Scratch, has_card: bool) -> (Arc<GameCharacterIcons>, Arc<AtomicU32>) {
    let asked = Arc::new(AtomicU32::new(0));
    let (count, sd_path) = (asked.clone(), scratch.path(&["card"]));
    let find = find_card_fn(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
        let card = has_card.then(|| GameCard { sd_path: sd_path.clone(), folder: "rex_".into() });
        async move { Ok(card) }
    });
    (GameCharacterIcons::new(scratch.path(&["cache"]), find, Arc::new(|| async {}.boxed())), asked)
}

fn first_byte(scratch: &Scratch, characters: &Value) -> u8 {
    let file = characters["79"]["file"].as_str().unwrap();
    let mut parts = vec!["cache"];
    parts.extend(file.split('/'));
    decode_png(&std::fs::read(scratch.path(&parts)).unwrap()).unwrap().rgba[0]
}

#[tokio::test]
async fn keeps_the_portraits_until_the_card_changes_and_then_gives_them_new_addresses() {
    let scratch = Scratch::new("character-icons-");
    let card = scratch.0.join("card");
    write_card(&card, 0x42);
    let (icons, _) = icons(&scratch, true);

    let first = icons.get("rex-0.5").await.unwrap();
    assert_eq!(first["79"]["name"], "Cloud");
    assert_eq!(first_byte(&scratch, &first), 0x42);
    let picture = card.join("rex_/pf/info/portrite/InfFace6051.brres");

    write_card(&card, 0x99);
    filetime(&card, 10);
    let updated = icons.get("rex-0.5").await.unwrap();
    assert_eq!(first_byte(&scratch, &updated), 0x99);
    assert_ne!(updated["79"]["file"], first["79"]["file"], "the page keeps pictures by their address");
    // Unchanged since: the same answer, without the card's files.
    std::fs::remove_file(&picture).unwrap();
    filetime(&card, 10);
    assert_eq!(icons.get("rex-0.5").await.unwrap(), updated);
    // Only the card's portraits as they are now are kept.
    let folders = std::fs::read_dir(scratch.path(&["cache", "games", "rex-0.5", "characters"])).unwrap().count();
    assert_eq!(folders, 1);
}

/// The card's time, `seconds` past a fixed one.
fn filetime(card: &std::path::Path, seconds: u64) {
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000 + seconds);
    let mut options = std::fs::OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_BACKUP_SEMANTICS: a folder.
        options.write(true).custom_flags(0x0200_0000);
    }
    #[cfg(not(windows))]
    options.read(true);
    options.open(card).unwrap().set_modified(at).unwrap();
}

#[tokio::test]
async fn project_plus_unknown_games_and_missing_cards_have_none() {
    let scratch = Scratch::new("character-icons-");
    let (icons, asked) = icons(&scratch, false);
    for game in ["pplus", "../escape", ""] {
        assert_eq!(icons.get(game).await.unwrap(), Value::Null, "{game}");
    }
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    assert_eq!(icons.get("rex-0.5").await.unwrap(), Value::Null);
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn asking_twice_at_once_reads_the_card_once() {
    let scratch = Scratch::new("character-icons-");
    write_card(&scratch.0.join("card"), 1);
    let (icons, asked) = icons(&scratch, true);
    let (a, b) = futures::join!(icons.get("rex-0.5"), icons.get("rex-0.5"));
    let a = a.unwrap();
    assert_eq!(a["79"]["name"], "Cloud");
    assert_eq!(a, b.unwrap());
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}
