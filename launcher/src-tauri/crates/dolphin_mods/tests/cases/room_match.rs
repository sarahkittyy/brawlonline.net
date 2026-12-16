//! Cases of src/room_match.rs.

use ppo_dolphin_base::brawl_disc::BRAWL_NTSC_U_DISC;
use ppo_dolphin_mods::room_match::*;
use ppo_dolphin_mods::types::{ModBuild, ModBuildParts, ModRoomBuild};

fn disc() -> String {
    "d".repeat(40)
}
fn other_disc() -> String {
    "e".repeat(40)
}
fn card() -> String {
    "5".repeat(64)
}
fn other_card() -> String {
    "6".repeat(64)
}

fn parts(disc: String, launcher: Option<String>, sd_card: Option<String>) -> Option<Option<ModBuildParts>> {
    Some(Some(ModBuildParts { disc, launcher, sd: sd_card.is_some(), sd_card: Some(sd_card), codes: None }))
}

fn build(id: &str) -> ModBuild {
    ModBuild {
        id: id.into(),
        name: id.into(),
        disc_path: format!("/games/{id}.iso"),
        launcher_path: None,
        sd_path: Some(format!("/games/{id}.raw")),
        game_id: Some(Some("RSBE01".into())),
        revision: Some(Some(1)),
        hash: Some(format!("{id:0<64}")),
        parts: parts(disc(), None, Some(card())),
        hash_key: Some("k".into()),
        ..Default::default()
    }
}

fn with_parts(id: &str, p: Option<Option<ModBuildParts>>) -> ModBuild {
    ModBuild { parts: p, ..build(id) }
}

fn no_card(id: &str, disc: String) -> ModBuild {
    ModBuild { sd_path: None, parts: parts(disc, None, None), ..build(id) }
}

fn pplus(card: String) -> ModBuild {
    ModBuild { built_in: Some(true), parts: parts(disc(), Some("l".repeat(64)), Some(card)), ..build("pplus") }
}

fn room() -> ModRoomBuild {
    ModRoomBuild { hash: "h".repeat(64), name: "REX".into(), disc: Some(disc()), disc_label: Some("RSBE01 Rev 1".into()), sd: Some(card()), ..Default::default() }
}

fn id_of(m: &RoomMatch) -> Option<String> {
    m.build.map(|b| b.id.clone())
}

fn ids(m: &RoomMatch) -> Vec<String> {
    m.choices.iter().map(|b| b.id.clone()).collect()
}

// describe("matchRoom")

#[test]
fn joins_with_the_same_disc_and_card() {
    let builds = [build("rex")];
    let m = match_room(&room(), &builds, None, None);
    assert!(m.joinable);
    assert_eq!((m.disc, m.sd, m.has_parts), (PartMatch::Same, Some(PartMatch::Same), true));
    assert_eq!(id_of(&m).as_deref(), Some("rex"));
}

#[test]
fn joins_with_another_sd_card_which_is_synced_first() {
    let builds = [with_parts("old", parts(disc(), None, Some(other_card())))];
    let m = match_room(&room(), &builds, None, None);
    assert!(m.joinable);
    assert_eq!((m.disc, m.sd), (PartMatch::Same, Some(PartMatch::Differs)));
}

#[test]
fn prefers_the_game_whose_card_is_the_room_s() {
    let builds = [with_parts("old", parts(disc(), None, Some(other_card()))), build("rex")];
    assert_eq!(id_of(&match_room(&room(), &builds, None, None)).as_deref(), Some("rex"));
}

#[test]
fn prefers_the_room_s_exact_build_when_no_card_is_the_room_s() {
    // Bug #28: another release of the mod on the same disc came first, its whole card to fetch.
    let final_ = with_parts("final", parts(disc(), None, Some(other_card())));
    let hotfix = ModBuild { hash: Some(room().hash), parts: parts(disc(), None, Some("7".repeat(64))), ..build("hotfix") };
    let builds = [final_, hotfix];
    let m = match_room(&room(), &builds, None, None);
    assert!(m.joinable);
    assert_eq!((m.disc, m.sd), (PartMatch::Same, Some(PartMatch::Differs)));
    assert_eq!(id_of(&m).as_deref(), Some("hotfix"));
}

#[test]
fn takes_brawl_online_s_own_p_last_the_player_s_rex_plays_a_rex_room() {
    let pplus = pplus(other_card());
    let rex = with_parts("rex", parts(disc(), None, Some("7".repeat(64))));
    assert_eq!(id_of(&match_room(&room(), &[pplus.clone(), rex.clone()], None, None)).as_deref(), Some("rex"));
    // P+ alone plays it, its card synced for the room.
    let alone = [pplus.clone()];
    let m = match_room(&room(), &alone, None, None);
    assert_eq!(id_of(&m).as_deref(), Some("pplus"));
    assert!(m.joinable);
    assert_eq!(m.sd, Some(PartMatch::Differs));
    // A P+ room: its card is P+'s.
    let p_room = ModRoomBuild { sd: Some(other_card()), ..room() };
    assert_eq!(id_of(&match_room(&p_room, &[rex, pplus], None, None)).as_deref(), Some("pplus"));
}

#[test]
fn lists_every_game_that_can_join_the_pick_first_and_is_sure_only_of_the_room_s_own() {
    let pplus = pplus(other_card());
    let cobalt = with_parts("cobalt", parts(disc(), Some("c".repeat(64)), Some("8".repeat(64))));
    let rex = with_parts("rex", parts(disc(), Some("r".repeat(64)), Some("7".repeat(64))));
    let vanilla = no_card("vanilla", disc());
    // None is the room's mod nor has its card: a guess, and Join asks.
    let all = [pplus.clone(), cobalt.clone(), rex.clone(), vanilla.clone()];
    let guess = match_room(&room(), &all, None, None);
    assert_eq!(id_of(&guess).as_deref(), Some("cobalt"));
    assert!(!guess.sure);
    // Without a card, vanilla cannot join a room with one; P+ comes last.
    assert_eq!(ids(&guess), ["cobalt", "rex", "pplus"]);
    // The player's pick plays it, and is sure.
    let picked = match_room(&room(), &all, None, Some("rex"));
    assert_eq!(id_of(&picked).as_deref(), Some("rex"));
    assert!(picked.joinable && picked.sure);
    assert_eq!(picked.sd, Some(PartMatch::Differs));
    assert_eq!(ids(&picked), ["rex", "cobalt", "pplus"]);
    // The room's own mod (its hash) is sure, and listed before the rest when another is picked.
    let own = ModBuild { hash: Some(room().hash), ..rex.clone() };
    let with_own = [pplus.clone(), cobalt.clone(), own];
    let m = match_room(&room(), &with_own, None, None);
    assert_eq!(id_of(&m).as_deref(), Some("rex"));
    assert!(m.sure);
    assert_eq!(ids(&match_room(&room(), &with_own, None, Some("pplus"))), ["pplus", "rex", "cobalt"]);
    // A pick that cannot join (no card), or is gone, leaves the launcher's own pick.
    assert_eq!(id_of(&match_room(&room(), &[cobalt.clone(), rex.clone(), vanilla], None, Some("vanilla"))).as_deref(), Some("cobalt"));
    assert_eq!(id_of(&match_room(&room(), &[cobalt, rex.clone()], None, Some("gone"))).as_deref(), Some("cobalt"));
    // One game: nothing to ask.
    let one = [rex.clone()];
    let m = match_room(&room(), &one, None, None);
    assert!(m.sure);
    assert_eq!(m.choices, vec![&rex]);
}

#[test]
fn does_not_join_with_another_disc_and_names_the_game_to_fix() {
    let rev2 = ModBuild { revision: Some(Some(2)), parts: parts(other_disc(), None, Some(card())), ..build("rev2") };
    let builds = [rev2];
    let m = match_room(&room(), &builds, None, None);
    assert!(!m.joinable);
    assert_eq!((m.disc, m.sd), (PartMatch::Wrong, Some(PartMatch::Same)));
    assert_eq!(id_of(&m).as_deref(), Some("rev2"));
}

#[test]
fn does_not_join_without_an_sd_card_when_the_room_has_one() {
    let builds = [no_card("vanilla", disc())];
    let m = match_room(&room(), &builds, None, None);
    assert!(!m.joinable);
    assert_eq!((m.disc, m.sd), (PartMatch::Same, Some(PartMatch::Wrong)));
}

#[test]
fn joins_a_room_without_a_card_with_a_game_without_one() {
    let builds = [build("rex"), no_card("vanilla", disc())];
    let m = match_room(&ModRoomBuild { sd: Some(String::new()), ..room() }, &builds, None, None);
    assert!(m.joinable);
    assert_eq!((m.disc, m.sd), (PartMatch::Same, None));
    assert_eq!(id_of(&m).as_deref(), Some("vanilla"));
}

#[test]
fn plays_a_room_of_the_plain_disc_with_the_disc_of_a_game_with_a_card_brawl_online_s_p() {
    let plain = ModRoomBuild { hash: "a".repeat(64), sd: Some(String::new()), ..room() };
    let plain_hash = plain.hash.clone();
    let disc_alone = move |d: &str| (d == disc()).then(|| plain_hash.clone());
    let pplus = pplus(card());
    let alone = [pplus.clone()];
    let m = match_room(&plain, &alone, Some(&disc_alone), None);
    assert_eq!(id_of(&m).as_deref(), Some("pplus"));
    assert!(m.joinable);
    assert_eq!((m.disc, m.sd, m.disc_only), (PartMatch::Same, None, Some(true)));
    // The plain disc in the list plays it itself.
    let vanilla = ModBuild { hash: Some(plain.hash.clone()), ..no_card("vanilla", disc()) };
    let both = [pplus.clone(), vanilla];
    let m = match_room(&plain, &both, Some(&disc_alone), None);
    assert_eq!(id_of(&m).as_deref(), Some("vanilla"));
    assert!(m.joinable);
    assert_eq!(m.disc_only, None);
    // A room of a mod's launcher without a card is not the disc alone.
    let m = match_room(&ModRoomBuild { hash: "b".repeat(64), ..plain.clone() }, &alone, Some(&disc_alone), None);
    assert!(!m.joinable);
    assert_eq!(m.sd, Some(PartMatch::Wrong));
}

#[test]
fn compares_build_hashes_for_a_room_from_an_older_launcher() {
    let rex = build("rex");
    let builds = [rex.clone()];
    let m = match_room(&ModRoomBuild { hash: rex.hash.clone().unwrap(), name: "REX".into(), ..Default::default() }, &builds, None, None);
    assert!(m.joinable && !m.has_parts);
    let m = match_room(&ModRoomBuild { hash: "x".repeat(64), name: "REX".into(), ..Default::default() }, &builds, None, None);
    assert!(!m.joinable && !m.has_parts);
    assert_eq!(m.build, None);
}

#[test]
fn joins_a_brawl_rev_2_room_with_a_rev_1_game_both_discs_are_ntsc_u_brawl() {
    let rev1 = ModBuild { revision: Some(Some(1)), parts: parts(BRAWL_NTSC_U_DISC.into(), None, Some(card())), ..build("rex-rev1") };
    let builds = [rev1.clone()];
    let r = ModRoomBuild { hash: "x".repeat(64), name: "REX".into(), disc: Some(BRAWL_NTSC_U_DISC.into()), disc_label: Some("RSBE01".into()), sd: Some(card()), ..Default::default() };
    let m = match_room(&r, &builds, None, None);
    assert_eq!(m.build, Some(&rev1));
    assert!(m.joinable);
    assert_eq!((m.disc, m.sd), (PartMatch::Same, Some(PartMatch::Same)));
}

#[test]
fn names_the_game_with_a_card_as_the_one_to_fix_when_no_game_is_on_the_room_s_disc() {
    // A plain Brawl disc listed before REX, both hashed by an older launcher (their disc parts another kind of
    // hash): the room's disc is REX's to fix, not "add an SD card" to the plain one.
    let builds = [no_card("vanilla", other_disc()), with_parts("rex", parts(other_disc(), None, Some(card())))];
    let m = match_room(&room(), &builds, None, None);
    assert!(!m.joinable);
    assert_eq!((m.disc, m.sd), (PartMatch::Wrong, Some(PartMatch::Same)));
    assert_eq!(id_of(&m).as_deref(), Some("rex"));
}

#[test]
fn has_nothing_to_offer_without_a_game_of_that_kind() {
    let zelda = ModBuild { game_id: Some(Some("RZDE01".into())), ..no_card("zelda", other_disc()) };
    let builds = [zelda];
    let m = match_room(&room(), &builds, None, None);
    assert_eq!(m.build, None);
    assert!(!m.joinable);
    assert_eq!(m.disc, PartMatch::Wrong);
}

// describe("discLabel")

#[test]
fn names_the_game_and_revision() {
    let b = |game_id: Option<&str>, revision: Option<i64>| ModBuild { game_id: Some(game_id.map(str::to_owned)), revision: revision.map(Some), ..Default::default() };
    assert_eq!(disc_label(&b(Some("RSBE01"), Some(2))), "RSBE01 Rev 2");
    assert_eq!(disc_label(&b(Some("RSBE01"), None)), "RSBE01 Rev 0");
    assert_eq!(disc_label(&b(None, None)), "");
}

#[test]
fn names_ntsc_u_brawl_without_its_revision_rev_1_and_rev_2_are_one_disc_in_rooms() {
    let p = Some(Some(ModBuildParts { disc: BRAWL_NTSC_U_DISC.into(), launcher: None, sd: false, ..Default::default() }));
    for revision in [1, 2] {
        let b = ModBuild { game_id: Some(Some("RSBE01".into())), revision: Some(Some(revision)), parts: p.clone(), ..Default::default() };
        assert_eq!(disc_label(&b), "RSBE01");
    }
}
