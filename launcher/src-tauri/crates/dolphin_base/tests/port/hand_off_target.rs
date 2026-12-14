//! hand_off_target.test.ts

use ppo_dolphin_base::hand_off_target::correct_room_code;

// describe("correctRoomCode")

#[test]
fn reads_an_o_or_a_0_as_the_q_a_room_code_has_bug_report_643() {
    assert_eq!(correct_room_code("SKON"), "SKQN");
    assert_eq!(correct_room_code("SK0N"), "SKQN");
}

#[test]
fn leaves_what_does_not_become_a_room_code_as_it_was() {
    assert_eq!(correct_room_code("SKQN"), "SKQN");
    assert_eq!(correct_room_code("SKO"), "SKO");
    assert_eq!(correct_room_code("SOAN"), "SOAN");
    assert_eq!(correct_room_code("MODROOM1"), "MODROOM1");
}
