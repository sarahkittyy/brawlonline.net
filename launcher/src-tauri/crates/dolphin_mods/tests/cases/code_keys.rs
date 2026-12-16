//! Cases of src/code_keys.rs.

use ppo_dolphin_mods::code_keys::*;
use ppo_dolphin_mods::types::{ModCode, ModCodeKind};

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| (*x).to_owned()).collect()
}

fn unlock() -> ModCode {
    ModCode { name: "Unlock All".into(), kind: ModCodeKind::Gecko, lines: s(&["04001234 00000001", "04001238 00000002"]), author: None, notes: None }
}

fn ar() -> ModCode {
    ModCode { name: "Moon Jump".into(), kind: ModCodeKind::Ar, lines: s(&["ABCD-EFGH-IJKLM"]), author: None, notes: None }
}

#[test]
fn are_the_kind_and_lines_not_the_name() {
    let k = code_key_of(&unlock());
    assert!(k.len() == 64 && k.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    assert_eq!(code_key_of(&ModCode { name: "Something else".into(), ..unlock() }), k);
    assert_ne!(code_key_of(&ModCode { kind: ModCodeKind::Ar, ..unlock() }), k);
    let mut reversed = unlock().lines;
    reversed.reverse();
    assert_ne!(code_key(ModCodeKind::Gecko, &reversed), k);
    assert_ne!(code_key(ModCodeKind::Gecko, &s(&["04001234 00000001 04001238 00000002"])), k);
}

#[test]
fn find_the_rooms_codes_in_the_players_own_lists_in_the_rooms_order_and_under_its_names() {
    let codes = room_codes_from_codes(Some(&s(&["Host's AR", "Host's unlock"])), Some(&[code_key_of(&ar()), code_key_of(&unlock())]), &[unlock(), ar()]);
    assert_eq!(
        codes,
        Some(vec![
            RoomCode { name: "Host's AR".into(), kind: ModCodeKind::Ar, lines: ar().lines },
            RoomCode { name: "Host's unlock".into(), kind: ModCodeKind::Gecko, lines: unlock().lines },
        ])
    );
    assert_eq!(room_codes_from_codes(None, None, &[]), Some(vec![]));
}

#[test]
fn are_not_found_when_one_is_missing_or_the_room_sent_no_key_for_a_name() {
    assert_eq!(room_codes_from_codes(Some(&s(&["A", "B"])), Some(&[code_key_of(&unlock()), code_key_of(&ar())]), &[unlock()]), None);
    assert_eq!(room_codes_from_codes(Some(&s(&["A"])), Some(&[]), &[unlock()]), None);
    // A code changed in the player's list (another line) is another code.
    let changed = ModCode { lines: s(&["04001234 00000009"]), ..unlock() };
    assert_eq!(room_codes_from_codes(Some(&s(&["A"])), Some(&[code_key_of(&unlock())]), &[changed]), None);
}
