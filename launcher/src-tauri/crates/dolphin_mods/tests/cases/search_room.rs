//! Cases of src/search_room.rs.

use ppo_dolphin_mods::search_room::*;
use ppo_dolphin_mods::types::ModRoomBuild;

fn disc() -> String {
    "d".repeat(40)
}
fn hash() -> String {
    "a".repeat(64)
}

fn build(hash: &str, disc: Option<&str>, sd: Option<&str>) -> ModRoomBuild {
    ModRoomBuild { hash: hash.into(), disc: disc.map(Into::into), sd: sd.map(Into::into), ..ModRoomBuild::default() }
}

fn room(code: &str, players: f64, open: f64, sd: &str, h: &str) -> SearchRoom {
    SearchRoom { code: code.into(), build: build(h, Some(&disc()), Some(sd)), players, open }
}

fn r(code: &str, players: f64, open: f64) -> SearchRoom {
    room(code, players, open, "card", &hash())
}

fn id(sd: &str) -> SearchIdentity {
    SearchIdentity { hash: hash(), sd: sd.into() }
}

// describe("a search's rooms")
#[test]
fn match_only_the_very_same_build_and_card() {
    assert!(room_is_exact(&build(&hash(), Some(&disc()), Some("card")), &id("card")));
    assert!(!room_is_exact(&build(&hash(), Some(&disc()), Some("other")), &id("card")));
    assert!(!room_is_exact(&build(&"b".repeat(64), Some(&disc()), Some("card")), &id("card")));
    assert!(room_is_exact(&build(&hash(), Some(&disc()), Some("")), &id("")));
    // A room from a launcher that does not say its parts.
    assert!(!room_is_exact(&build(&hash(), None, None), &id("")));
}

#[test]
fn are_the_rooms_for_two_a_player_waits_in_alone() {
    assert!(is_lone_search_room(1.0, 2.0));
    assert!(!is_lone_search_room(2.0, 2.0));
    assert!(!is_lone_search_room(1.0, 4.0));
    assert!(!is_lone_search_room(1.0, 3.0));
}

#[test]
fn make_two_searches_waiting_alone_one_room_the_one_with_the_later_code_moves() {
    let (a, b) = (r("AAAA", 1.0, 2.0), r("BBBB", 1.0, 2.0));
    assert_eq!(search_move_target(&b, &[a.clone(), b.clone()]).map(|x| x.code.as_str()), Some("AAAA"));
    assert_eq!(search_move_target(&a, &[a.clone(), b.clone()]), None);
    let c = r("CCCC", 1.0, 2.0);
    assert_eq!(search_move_target(&c, &[b, c.clone(), a]).map(|x| x.code.as_str()), Some("AAAA"));
}

#[test]
fn move_only_to_another_searchs_room_of_exactly_their_game_waiting_alone() {
    let own = r("ZZZZ", 1.0, 2.0);
    assert_eq!(search_move_target(&own, &[room("AAAA", 1.0, 2.0, "another-card", &hash())]), None);
    assert_eq!(search_move_target(&own, &[room("AAAA", 1.0, 2.0, "card", &"b".repeat(64))]), None);
    assert_eq!(search_move_target(&own, &[r("AAAA", 2.0, 2.0)]), None);
    assert_eq!(search_move_target(&own, &[r("AAAA", 1.0, 4.0)]), None);
    assert_eq!(search_move_target(&r("ZZZZ", 2.0, 2.0), &[r("AAAA", 1.0, 2.0)]), None);
    assert_eq!(search_move_target(&r("ZZZZ", 1.0, 4.0), &[r("AAAA", 1.0, 2.0)]), None);
}
