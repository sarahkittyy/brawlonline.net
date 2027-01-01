//! The tournaments call's own check of its path (client.rs `is_tournament_path`): the page reaches
//! the tournaments and links routes through it and nothing else.

use ppo_accounts::client::is_tournament_path;

#[test]
fn takes_the_tournaments_and_links_routes() {
    for path in [
        "/v1/tournaments",
        "/v1/tournaments/ABCDEF",
        "/v1/tournaments/ABCDEF/events/1/sets/12",
        "/v1/tournaments?mine=1&limit=20",
        "/v1/admin/tournaments/ABCDEF/featured",
        "/v1/me/links",
        "/v1/me/links/requests/3",
        "/v1/me/links/parry/reset",
        "/v1/me/links/startgg",
        "/v1/tournaments/ABCDEF/platform/check",
    ] {
        assert!(is_tournament_path(path), "{path}");
    }
}

#[test]
fn refuses_anything_else() {
    for path in [
        "",
        "/v1/tournamentsX",
        "/v1/tournaments/",
        "/v1/tournaments//x",
        "/v1/tournaments/../me",
        "/v1/tournaments/a.b",
        "/v1/me",
        "/v1/me/linksX",
        "/v1/me/profile",
        "/v1/auth/login",
        "/v1/me/links/../rename",
        "/v1/admin/users",
        "https://brawlonline.net/v1/tournaments",
        "/v1/tournaments?q=a b",
        "/v1/tournaments?q=%2e",
        "/v1/tournaments?a=1?b=2",
    ] {
        assert!(!is_tournament_path(path), "{path}");
    }
}
