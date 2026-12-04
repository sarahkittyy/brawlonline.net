//! Which kind of device a player's game runs on. Everyone plays everyone, except that a player can
//! turn off "Match with mobile players" (the launcher's setting, a ticket's `matchMobile`): their
//! Unranked, Ranked and 2v2 matches then have no phones or tablets in them. Direct and rooms are
//! the players' own choice and pair any two. Chat shows a phone by a mobile player's name
//! (`chat-group`'s `mobile`).
//!
//! The game says it as `device` (`desktop`, `mobile`) in mm's `hello` and tickets. Builds before
//! the field leave it out: their `platform` says it (`android` and `ios` are mobile; every build
//! before the field that is not Android is a computer).

/// A computer: Windows, macOS, Linux.
pub const DESKTOP: &str = "desktop";
/// A phone or tablet: Android, iOS.
pub const MOBILE: &str = "mobile";

/// The platforms that are only phones and tablets.
const MOBILE_PLATFORMS: [&str; 2] = ["android", "ios"];

/// The device class a game is matched as: its `device` when it is one of the two, else what its
/// `platform` is (peer-controlled, so anything else falls back the same way).
pub fn class(device: &str, platform: &str) -> &'static str {
    match device.trim().to_ascii_lowercase().as_str() {
        DESKTOP => DESKTOP,
        MOBILE => MOBILE,
        _ if MOBILE_PLATFORMS.contains(&platform.trim().to_ascii_lowercase().as_str()) => MOBILE,
        _ => DESKTOP,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_says_it_and_older_builds_go_by_platform() {
        assert_eq!(class("mobile", "android"), MOBILE);
        assert_eq!(class("MOBILE", "win"), MOBILE);
        assert_eq!(class("desktop", "android"), DESKTOP);
        assert_eq!(class("", "android"), MOBILE);
        assert_eq!(class("", "ios"), MOBILE);
        assert_eq!(class("", "win"), DESKTOP);
        assert_eq!(class("", "mac"), DESKTOP);
        assert_eq!(class("", ""), DESKTOP);
        assert_eq!(class("toaster", "android"), MOBILE);
        assert_eq!(class("toaster", "linux"), DESKTOP);
    }
}
