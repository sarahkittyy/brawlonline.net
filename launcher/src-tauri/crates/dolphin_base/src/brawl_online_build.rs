//! Whether a Dolphin is Brawl Online's build, and of the launcher's release, from its `--version`.

/// What LocalInstallation.getDolphinVersion gives for a Dolphin that ran `--version` fine but printed
/// nothing: Project+ 3.2's own Windows build does (the card "Brawl Online accepts the P+ netplay
/// build off the website without errors"). Ours always prints its version.
pub const SILENT_DOLPHIN_VERSION: &str = "no version printed";

/// The first match of `/(\d+)\.(\d+)\.(\d+)/` in `text`: its three numbers' digits.
fn first_semver(text: &str) -> Option<[&str; 3]> {
    let b = text.as_bytes();
    let digits = |from: usize| -> usize {
        let mut i = from;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        i
    };
    for start in 0..b.len() {
        if !b[start].is_ascii_digit() {
            continue;
        }
        let a_end = digits(start);
        if b.get(a_end) != Some(&b'.') {
            continue;
        }
        let b_end = digits(a_end + 1);
        if b_end == a_end + 1 || b.get(b_end) != Some(&b'.') {
            continue;
        }
        let c_end = digits(b_end + 1);
        if c_end == b_end + 1 {
            continue;
        }
        return Some([&text[start..a_end], &text[a_end + 1..b_end], &text[b_end + 1..c_end]]);
    }
    None
}

/// Whether a Dolphin's version (LocalInstallation.getDolphinVersion: the semver in `--version`, else
/// its first line) is Brawl Online's build. Play and replays need it: other Dolphins boot the game
/// but never answer its online requests, so a search spins forever (bug report #15: Project+ 3.2's
/// Dolphin, "3.2.0").
///
/// Our releases print "Project+ Dolphin v0.<minor>.<n>" (docs/ci.md); Project+'s own builds are 2.x/3.x or print
/// nothing, and Slippi's 3.x. Our local builds print "Project+ Dolphin <commit>" (no semver), as do
/// old Project+ builds, which therefore pass. An unknown version (`--version` failed) is not judged.
pub fn is_brawl_online_dolphin_version(version: Option<&str>) -> bool {
    let Some(version) = version.filter(|v| !v.is_empty()) else {
        return true;
    };
    if version == SILENT_DOLPHIN_VERSION {
        return false;
    }
    if let Some(semver) = first_semver(version) {
        return semver[0] == "0";
    }
    version.starts_with("Project+ Dolphin")
}

/// Why Play, a replay or a room does not start the Dolphin Settings name (`version` not ours).
pub fn not_brawl_online_dolphin_message(executable: &str, version: &str) -> String {
    let shown = if version == SILENT_DOLPHIN_VERSION { String::new() } else { format!(" (version {version})") };
    format!(
        "The Dolphin set in Settings > Dolphin is not Brawl Online's: {executable}{shown}. \
         Other Dolphins, such as the one in Project+'s own download, show the online menus but cannot connect to anyone. \
         Press \"Use the default\" under it in Settings > Dolphin to play with Brawl Online's Dolphin."
    )
}

/// [major, minor, patch] of the first semver in `version`, `None` without one (a local build's commit).
fn semver_of(version: Option<&str>) -> Option<[f64; 3]> {
    let m = first_semver(version?)?;
    // (`Number(digits)`: a double.)
    Some([m[0].parse().ok()?, m[1].parse().ok()?, m[2].parse().ok()?])
}

/// `launcherVersion.trim().split(/[-+]/)[0]`.
fn release_of(launcher_version: &str) -> &str {
    let trimmed = crate::js::js_trim(launcher_version);
    trimmed.split(['-', '+']).next().unwrap_or("")
}

/// Whether a Dolphin set in Settings > Dolphin is one of our releases older than the launcher's (bug
/// report #643: launcher 0.2.46 starting a 0.2.36 copy). mm turns away every game older than the
/// newest build ("Close Dolphin and update to 0.2.46"), and that Dolphin never updates with the
/// launcher, so its rooms and searches retry forever. A version without a semver (a local build) is
/// not judged, nor a newer one (a test build).
pub fn is_older_release_dolphin(version: Option<&str>, launcher_version: &str) -> bool {
    let (Some(have), Some(want)) = (semver_of(version), semver_of(Some(release_of(launcher_version)))) else {
        return false;
    };
    if have[0] != 0.0 {
        return false;
    }
    for i in 0..3 {
        if have[i] != want[i] {
            return have[i] < want[i];
        }
    }
    false
}

/// Why a game does not start on the Dolphin Settings name when it is older than the launcher (#643).
pub fn older_release_dolphin_message(executable: &str, version: &str, launcher_version: &str) -> String {
    let release = release_of(launcher_version);
    format!(
        "The Dolphin set in Settings > Dolphin is version {version}, older than the launcher's {release}: \
         {executable}. The server only lets {release} play online. \
         Press \"Use the default\" under it in Settings > Dolphin to play with Brawl Online's Dolphin, which updates with the launcher."
    )
}
