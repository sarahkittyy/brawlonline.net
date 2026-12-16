//! Cases of src/online_release.rs.

use ppo_dolphin_mods::online_release::{catalog_games_first, on_newest_release, CatalogNewest};
use ppo_dolphin_mods::types::{ModBuild, ModBuildParts};

fn newest() -> CatalogNewest {
    CatalogNewest { release: "1.35.1".to_owned(), older_roots: vec!["a".repeat(64)] }
}

fn catalog(id: &str, release: &str) -> ModBuild {
    ModBuild { catalog_id: Some(id.to_owned()), catalog_release: Some(release.to_owned()), ..ModBuild::default() }
}

fn own(sd_card: Option<String>) -> ModBuild {
    ModBuild {
        parts: Some(Some(ModBuildParts { disc: String::new(), launcher: None, sd: true, sd_card: sd_card.map(Some), codes: None })),
        ..ModBuild::default()
    }
}

// describe("a mod online on its catalog game's newest release")
#[test]
fn takes_the_catalogs_download_of_the_newest_release_only() {
    assert!(on_newest_release(&catalog("cobalt-x", "1.35.1"), "cobalt-x", Some(&newest())));
    assert!(!on_newest_release(&catalog("cobalt-x", "1.35"), "cobalt-x", Some(&newest())));
}

#[test]
fn takes_a_players_own_copy_unless_its_card_is_an_older_releases() {
    assert!(on_newest_release(&own(Some("b".repeat(64))), "cobalt-x", Some(&newest())));
    assert!(on_newest_release(&own(None), "cobalt-x", Some(&newest())));
    assert!(!on_newest_release(&own(Some("a".repeat(64))), "cobalt-x", Some(&newest())));
}

#[test]
fn takes_whatever_is_here_when_the_catalog_cannot_say() {
    assert!(on_newest_release(&catalog("cobalt-x", "1.35"), "cobalt-x", None));
}

// describe("the player's games in the order Play takes a mod's card from")
#[test]
fn puts_the_catalogs_downloads_before_the_games_the_player_added_each_in_the_lists_order() {
    let builds: Vec<(&str, Option<&str>)> = vec![("own REX", None), ("Cobalt", Some("cobalt-x")), ("own Cobalt", None), ("REX", Some("rex"))];
    let order: Vec<&str> = catalog_games_first(&builds, |b| b.1).iter().map(|b| b.0).collect();
    assert_eq!(order, ["Cobalt", "REX", "own REX", "own Cobalt"]);
}
