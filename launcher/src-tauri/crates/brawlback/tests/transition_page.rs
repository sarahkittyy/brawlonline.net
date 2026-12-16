//! The hand-over window's page (transition_page.rs), case by case ("whether Brawlback's Dolphin has to
//! wait for our game to be gone" is in controls.rs).
use ppo_brawlback::transition_page::{
    transition_html, transition_opponents, transition_phase_text, transition_words, TRANSITION_DEFAULT_COLOR,
};
use ppo_brawlback::types::MatchPhase;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn says_what_the_sidebar_s_brawlback_match_box_says_the_name_the_opponents_what_it_waits_on() {
    let page = transition_html(&names(&["Zigs", "Kim"]), MatchPhase::Closing, None);
    assert!(page.contains(">Brawlback<"));
    assert!(page.contains(">vs Zigs &amp; Kim<"));
    assert!(page.contains(&format!(">{}<", transition_words::OPENING)));
    assert!(transition_html(&names(&["Zigs"]), MatchPhase::Synchronizing, None).contains(">Connecting...<"));
    assert_eq!(transition_opponents(&[]), "");
    assert_eq!(
        [MatchPhase::Closing, MatchPhase::Starting].map(transition_phase_text),
        ["Starting Dolphin\u{2026}", "Starting Dolphin\u{2026}"]
    );
    assert_eq!(transition_phase_text(MatchPhase::Connecting), "Connecting...");
}

#[test]
fn is_a_page_that_loads_and_runs_nothing_with_a_name_from_brawlback_s_server_shown_as_text() {
    let page = transition_html(&names(&["<img src=x onerror=\"alert(1)\">"]), MatchPhase::Starting, None);
    assert!(!page.contains("<img"));
    assert!(page.contains("&lt;img src=x onerror=&quot;alert(1)&quot;&gt;"));
    assert!(!page.contains("<script") && !page.contains("http://") && !page.contains("https://"));
    assert!(page.contains("default-src 'none'"));
}

#[test]
fn takes_the_launcher_s_theme_color_and_the_default_for_anything_that_is_not_a_colour() {
    assert!(transition_html(&[], MatchPhase::Starting, Some("#ff8800")).contains("border: 2px solid #ff8800"));
    for bad in [None, Some(""), Some("red; background: url(x)")] {
        assert!(transition_html(&[], MatchPhase::Starting, bad)
            .contains(&format!("border: 2px solid {TRANSITION_DEFAULT_COLOR}")));
    }
}
