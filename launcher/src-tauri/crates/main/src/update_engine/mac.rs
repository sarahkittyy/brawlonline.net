//! The macOS install step: what electron-updater's MacUpdater hands to Squirrel.Mac, done by the
//! launcher itself (README.md, "The install step", macOS).
//!
//! MacUpdater downloads the feed's zip and serves it to Squirrel.Mac, which unpacks it, checks the
//! new app's code signature against the running app's designated requirement, and has its ShipIt
//! put the new bundle in the running one's place once the app has quit (and start it again when the
//! install was asked for with "Restart to update"). The Tauri launcher has no Squirrel; this does
//! the same steps:
//!
//! - [`stage`]: `ditto -x -k` the zip into `<updater cache>/installing/update.<n>`, find the one app
//!   bundle in it, refuse it unless `codesign --verify --deep --strict -R=<designated requirement of
//!   the running app>` accepts it (Squirrel's `SecStaticCodeCheckValidity` with the running code's
//!   requirement: same Team ID and bundle id for a Developer ID build; an ad-hoc signed launcher's
//!   requirement is its own hash, so it never updates itself, as with Squirrel).
//! - [`spawn_install`]: a detached `/bin/sh` that waits for the launcher's process to end, moves the
//!   running bundle aside, moves the staged one into its place, removes the old one and, for a
//!   restart, opens the new app (LaunchServices, as ShipIt does). It writes what it did to
//!   `<updater cache>/install.log`; if the new bundle cannot be moved in, the old one is put back.
//!
//! A launcher running from a read-only place (the DMG, or App Translocation of a quarantined app
//! left in Downloads) is refused with Squirrel's words, as Squirrel refuses it.

use ppo_common::fs_stat::PathStat as _;
use super::rules::CodedError;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The app bundle the launcher runs from: `<bundle>/Contents/Resources` is `process.resourcesPath`.
pub fn running_bundle(resources_path: &str) -> PathBuf {
    let resources = Path::new(resources_path);
    resources.parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_else(|| resources.to_path_buf())
}

/// MacUpdater's `isArm64Mac`: Rosetta (`sysctl sysctl.proc_translated`), `uname -a` naming ARM, or
/// `process.arch`. `info`/`warn`/`debug`: its logger's lines.
pub fn is_arm64_mac(arch: &str, info: &dyn Fn(&str), warn: &dyn Fn(&str), debug: &dyn Fn(&str)) -> bool {
    const KEY: &str = "sysctl.proc_translated";
    let mut is_rosetta = false;
    debug("Checking for macOS Rosetta environment");
    match exec_output("sysctl", &[KEY]) {
        Ok(text) => {
            is_rosetta = text.contains(&format!("{KEY}: 1"));
            info(&format!("Checked for macOS Rosetta environment (isRosetta={is_rosetta})"));
        }
        Err(e) => warn(&format!("sysctl shell command to check for macOS Rosetta environment failed: Error: {e}")),
    }
    let mut is_arm64_mac = false;
    debug("Checking for arm64 in uname");
    match exec_output("uname", &["-a"]) {
        Ok(text) => {
            let is_arm = text.contains("ARM");
            info(&format!("Checked 'uname -a': arm64={is_arm}"));
            is_arm64_mac = is_arm64_mac || is_arm;
        }
        Err(e) => warn(&format!("uname shell command to check for arm64 failed: Error: {e}")),
    }
    is_arm64_mac || arch == "arm64" || is_rosetta
}

/// This x64 launcher runs on an Apple silicon Mac (`sysctl.proc_translated`; an Intel Mac has no such name).
pub fn under_rosetta() -> bool {
    exec_output("sysctl", &["-n", "sysctl.proc_translated"]).is_ok_and(|text| text.trim() == "1")
}

/// `execFileSync(cmd, args, { encoding: "utf8" })`: its output, or the failure's text.
fn exec_output(cmd: &str, args: &[&str]) -> Result<String, String> {
    match Command::new(cmd).args(args).output() {
        Ok(out) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        Ok(out) => Err(format!("Command failed: {cmd} {}\n{}", args.join(" "), String::from_utf8_lossy(&out.stderr))),
        Err(e) => Err(format!("spawnSync {cmd} {}", ppo_common::node_error::code_of(&e))),
    }
}

/// A new app bundle unpacked and checked, waiting for the launcher to quit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staged {
    /// The new `<name>.app`.
    pub app: PathBuf,
    /// The bundle it replaces (the running one).
    pub target: PathBuf,
}

/// Squirrel.Mac's refusal of an app on a read-only volume (SQRLUpdater).
pub const READ_ONLY_VOLUME: &str = "Cannot update while running on a read-only volume. The application is on a read-only volume. Please move the application and try again. If you're on macOS Sierra or later, you'll need to move the application out of the Downloads directory. See https://github.com/Squirrel/Squirrel.Mac/issues/182 for more information.";

fn error(message: impl Into<String>) -> CodedError {
    CodedError::plain(message)
}

/// The running bundle's place can take the new one: not translocated, not on a read-only volume, its
/// folder writable (the bundle is moved aside and the new one moved in there).
pub fn check_target(target: &Path) -> Result<(), CodedError> {
    let text = target.to_string_lossy();
    if text.contains("/AppTranslocation/") {
        return Err(error(READ_ONLY_VOLUME));
    }
    let Some(parent) = target.parent() else {
        return Err(error(format!("The running application has no folder: {text}")));
    };
    let probe = parent.join(format!(".ppo-update-probe-{}", std::process::id()));
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(e) if e.raw_os_error() == Some(30) => Err(error(READ_ONLY_VOLUME)),
        Err(e) => Err(error(format!("The application's folder {} cannot be written to: {e}", parent.display()))),
    }
}

/// `codesign -d -r- <bundle>`: the bundle's designated requirement (the text after "designated => ").
pub fn designated_requirement(bundle: &Path) -> Result<String, CodedError> {
    let out = Command::new("/usr/bin/codesign")
        .args(["-d", "-r-"])
        .arg(bundle)
        .output()
        .map_err(|e| error(format!("Could not run codesign: {e}")))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    match text.lines().find_map(|line| line.strip_prefix("designated => ").or_else(|| line.strip_prefix("# designated => "))) {
        Some(requirement) if out.status.success() => Ok(requirement.trim().to_string()),
        _ => Err(error(format!("Could not get code signature for running application: {}", text.trim()))),
    }
}

/// `codesign --verify --deep --strict -R=<requirement> <app>`: Squirrel's check of the update.
pub fn verify(app: &Path, requirement: &str) -> Result<(), CodedError> {
    let out = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(format!("-R={requirement}"))
        .arg(app)
        .output()
        .map_err(|e| error(format!("Could not run codesign: {e}")))?;
    if out.status.success() {
        return Ok(());
    }
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    Err(error(format!("Code signature at URL {} did not pass validation: {}", file_url(app), text.trim())))
}

fn file_url(path: &Path) -> String {
    format!("file://{}/", percent_path(&path.to_string_lossy()))
}

fn percent_path(path: &str) -> String {
    path.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Unpacks `zip` (the feed's zip, already checked against its sha512) under `cache_dir` and checks the
/// app in it against `target`'s designated requirement. Blocking: run it off the event loop.
pub fn stage(zip: &Path, cache_dir: &Path, target: &Path) -> Result<Staged, CodedError> {
    check_target(target)?;
    let requirement = designated_requirement(target)?;
    let installing = cache_dir.join("installing");
    // Whatever an earlier run left there (a staged update never installed) goes.
    let _ = std::fs::remove_dir_all(&installing);
    let dir = installing.join(format!("update.{}", std::process::id()));
    ppo_common::fs_stat::create_dir_all(&dir).map_err(|e| error(format!("Could not make {}: {e}", dir.display())))?;
    let out = Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(zip)
        .arg(&dir)
        .output()
        .map_err(|e| error(format!("Could not run ditto: {e}")))?;
    if !out.status.success() {
        return Err(error(format!("Could not unpack {}: {}", zip.display(), String::from_utf8_lossy(&out.stderr).trim())));
    }
    let apps: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| error(format!("Could not read {}: {e}", dir.display())))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "app") && path.fs_is_dir())
        .collect();
    let [app] = apps.as_slice() else {
        return Err(error(format!("Could not find an application bundle in {} ({} found)", zip.display(), apps.len())));
    };
    verify(app, &requirement)?;
    Ok(Staged { app: app.clone(), target: target.to_path_buf() })
}

/// What the detached installer runs: `sh -c <this> ppo-update-install <pid> <target> <update> <relaunch> <log>`.
pub const INSTALL_SCRIPT: &str = r#"
pid=$1 target=$2 update=$3 relaunch=$4 log=$5
exec >>"$log" 2>&1
say() { printf '%s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$*"; }
say "installing $update over $target once process $pid has ended (relaunch: $relaunch)"
n=0
while kill -0 "$pid" 2>/dev/null; do
  n=$((n + 1))
  if [ "$n" -gt 3000 ]; then say "process $pid did not end in 10 minutes: not installed"; exit 1; fi
  sleep 0.2
done
old="$(dirname "$target")/.$(basename "$target").old.$$"
if ! mv "$target" "$old"; then say "could not move $target aside: not installed"; exit 1; fi
if ! mv "$update" "$target"; then
  say "could not move the update into place: the old application is put back"
  if [ -e "$target" ]; then rm -rf "$target"; fi
  mv "$old" "$target"
  if [ "$relaunch" = 1 ]; then /usr/bin/open "$target"; fi
  exit 1
fi
rm -rf "$old"
rmdir "$(dirname "$update")" 2>/dev/null
say "installed $target"
if [ "$relaunch" = 1 ]; then
  if /usr/bin/open "$target"; then say "launched $target"; else say "could not launch $target"; fi
fi
exit 0
"#;

/// The installer's arguments for `/bin/sh` (see [`INSTALL_SCRIPT`]).
pub fn install_args(pid: u32, staged: &Staged, relaunch: bool, log: &Path) -> Vec<String> {
    vec![
        "-c".into(),
        INSTALL_SCRIPT.into(),
        "ppo-update-install".into(),
        pid.to_string(),
        staged.target.to_string_lossy().into_owned(),
        staged.app.to_string_lossy().into_owned(),
        if relaunch { "1".into() } else { "0".into() },
        log.to_string_lossy().into_owned(),
    ]
}

/// Starts the installer, detached: it outlives the launcher, whose end it waits for.
pub fn spawn_install(ops: &dyn super::install::InstallOps, staged: &Staged, relaunch: bool, cache_dir: &Path) -> Result<(), CodedError> {
    let log = cache_dir.join("install.log");
    ops.spawn_detached("/bin/sh", &install_args(std::process::id(), staged, relaunch, &log), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_running_bundle_is_two_folders_above_its_resources() {
        assert_eq!(running_bundle("/Applications/Brawl Online.app/Contents/Resources"), PathBuf::from("/Applications/Brawl Online.app"));
    }

    #[test]
    fn a_translocated_app_is_refused_with_squirrels_words() {
        let err = check_target(Path::new("/private/var/folders/x/AppTranslocation/ABC/d/Brawl Online.app")).unwrap_err();
        assert_eq!(err.message, READ_ONLY_VOLUME);
    }

    #[test]
    fn file_urls_escape_spaces() {
        assert_eq!(file_url(Path::new("/a b/C.app")), "file:///a%20b/C.app/");
    }
}
