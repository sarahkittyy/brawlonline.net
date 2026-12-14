//! Picks GTK's input method on SteamOS and in Steam's Gaming Mode (gamescope).
//!
//! There the GTK input module the session sets up sends each key to Chromium twice, so every letter
//! typed in chat came out doubled (staging feedback 2026-10-11, SteamOS; the player fixed it with
//! `GTK_IM_MODULE=simple %command%`). GTK's built-in "simple" module types plain keys and dead keys
//! only. Chromium creates its GTK input context when a text field first takes focus and GTK reads
//! GTK_IM_MODULE then, so setting it at startup is early enough. PPO_GTK_IM_MODULE picks another
//! module (e.g. `PPO_GTK_IM_MODULE=ibus %command%` for an IME), or "keep" leaves GTK_IM_MODULE as is.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later
//!
//! Port of `main/linux_input_method.ts`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputMethodChoice {
    /// Not SteamOS or gamescope, or PPO_GTK_IM_MODULE=keep: GTK_IM_MODULE is left alone.
    Unchanged,
    /// Set GTK_IM_MODULE to `module` (it was `previous`).
    Set { module: String, previous: Option<String> },
}

/// Whether /etc/os-release names SteamOS (`ID=steamos`, unquoted or quoted).
pub fn is_steam_os(os_release: Option<&str>) -> bool {
    // /^ID=["']?steamos["']?\s*$/m
    let Some(text) = os_release else { return false };
    // With the m flag `^` and `$` stand at JavaScript's line terminators; `\s*` may itself run over
    // them, so a line that ends the match can be followed by blank lines.
    text.split(['\n', '\r', '\u{2028}', '\u{2029}']).any(|line| {
        let Some(rest) = line.strip_prefix("ID=") else { return false };
        let rest = rest.strip_prefix(['"', '\'']).unwrap_or(rest);
        let Some(rest) = rest.strip_prefix("steamos") else { return false };
        let rest = rest.strip_prefix(['"', '\'']).unwrap_or(rest);
        rest.chars().all(ppo_common::js::is_white_space)
    })
}

/// Whether this runs in a gamescope session (Steam's Gaming Mode on SteamOS, Bazzite, ChimeraOS).
pub fn is_gamescope(env: &dyn Fn(&str) -> Option<String>) -> bool {
    env("XDG_CURRENT_DESKTOP").is_some_and(|v| v.to_lowercase() == "gamescope")
        || env("GAMESCOPE_WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

/// * `platform`: `process.platform` ("linux", "win32", "darwin")
/// * `env`: `process.env`
/// * `os_release`: the text of /etc/os-release, when there is one
pub fn choose_gtk_input_method(platform: &str, env: &dyn Fn(&str) -> Option<String>, os_release: Option<&str>) -> InputMethodChoice {
    if platform != "linux" || !(is_steam_os(os_release) || is_gamescope(env)) {
        return InputMethodChoice::Unchanged;
    }
    let wanted = env("PPO_GTK_IM_MODULE").filter(|v| !v.is_empty()).unwrap_or_else(|| "simple".to_string());
    let current = env("GTK_IM_MODULE");
    if wanted == "keep" || Some(&wanted) == current.as_ref() {
        return InputMethodChoice::Unchanged;
    }
    InputMethodChoice::Set { module: wanted, previous: current }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEAMOS: &str = "NAME=\"SteamOS\"\nPRETTY_NAME=\"SteamOS\"\nID=steamos\nID_LIKE=arch\n";
    const UBUNTU: &str = "NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\n";

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
    }

    #[test]
    fn reads_id_from_os_release() {
        assert!(is_steam_os(Some(STEAMOS)));
        assert!(is_steam_os(Some("ID=\"steamos\"\n")));
        assert!(!is_steam_os(Some(UBUNTU)));
        assert!(!is_steam_os(Some("ID_LIKE=steamos\n")));
        assert!(!is_steam_os(None));
    }

    #[test]
    fn uses_the_simple_module_on_steamos_in_desktop_mode_too() {
        assert_eq!(
            choose_gtk_input_method("linux", &env(&[("GTK_IM_MODULE", "ibus")]), Some(STEAMOS)),
            InputMethodChoice::Set { module: "simple".into(), previous: Some("ibus".into()) }
        );
        assert_eq!(
            choose_gtk_input_method("linux", &env(&[]), Some(STEAMOS)),
            InputMethodChoice::Set { module: "simple".into(), previous: None }
        );
    }

    #[test]
    fn uses_the_simple_module_in_any_gamescope_session() {
        assert!(matches!(
            choose_gtk_input_method("linux", &env(&[("XDG_CURRENT_DESKTOP", "gamescope")]), Some(UBUNTU)),
            InputMethodChoice::Set { .. }
        ));
        assert!(matches!(
            choose_gtk_input_method("linux", &env(&[("GAMESCOPE_WAYLAND_DISPLAY", "gamescope-0")]), None),
            InputMethodChoice::Set { .. }
        ));
    }

    #[test]
    fn leaves_other_linux_desktops_and_other_platforms_alone() {
        assert_eq!(
            choose_gtk_input_method("linux", &env(&[("GTK_IM_MODULE", "ibus"), ("XDG_CURRENT_DESKTOP", "KDE")]), Some(UBUNTU)),
            InputMethodChoice::Unchanged
        );
        assert_eq!(
            choose_gtk_input_method("win32", &env(&[("XDG_CURRENT_DESKTOP", "gamescope")]), Some(STEAMOS)),
            InputMethodChoice::Unchanged
        );
    }

    #[test]
    fn does_nothing_when_gtk_im_module_is_already_simple() {
        assert_eq!(
            choose_gtk_input_method("linux", &env(&[("GTK_IM_MODULE", "simple")]), Some(STEAMOS)),
            InputMethodChoice::Unchanged
        );
    }

    #[test]
    fn follows_ppo_gtk_im_module() {
        assert_eq!(
            choose_gtk_input_method("linux", &env(&[("PPO_GTK_IM_MODULE", "ibus"), ("GTK_IM_MODULE", "xim")]), Some(STEAMOS)),
            InputMethodChoice::Set { module: "ibus".into(), previous: Some("xim".into()) }
        );
        assert_eq!(
            choose_gtk_input_method("linux", &env(&[("PPO_GTK_IM_MODULE", "keep"), ("GTK_IM_MODULE", "ibus")]), Some(STEAMOS)),
            InputMethodChoice::Unchanged
        );
    }
}
