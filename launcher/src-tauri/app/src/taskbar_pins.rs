//! The launcher's button on the taskbar (Windows) after an install or update.
//!
//! An update moves the program away for some seconds. A taskbar that looks for a pinned launcher's
//! icon meanwhile draws a blank white page, and keeps it. Saving the pin again and telling the
//! taskbar that it changed makes it read the icon anew. The installer does that as its last step
//! (installer.nsh refreshTaskbarPins), but a fraction of a second before the launcher starts, and the
//! blank page can outlast it: the update to 0.2.83 logged the refresh and the page stayed, until the
//! very same refresh was done with the launcher open. So the launcher does it too, once it is up.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// After the window is made. Twice, as how long the taskbar stays busy with the install isn't known.
const REFRESH_AFTER: [Duration; 2] = [Duration::from_secs(10), Duration::from_secs(60)];

/// Refreshes this launcher's pins if an install ran since they were last saved. Returns at once.
pub fn refresh_after_install(exe: PathBuf) {
    let spawned = std::thread::Builder::new().name("taskbar-pins".into()).spawn(move || {
        let installed = modified(&std::env::temp_dir().join(ppo_main::app_updater::installer_log_file()));
        let Some(folder) = pins_folder() else { return };
        let pins: Vec<PathBuf> = links_in(&folder).into_iter().filter(|pin| is_due(modified(pin), installed)).collect();
        if pins.is_empty() {
            return;
        }
        let started = std::time::Instant::now();
        for after in REFRESH_AFTER {
            std::thread::sleep(after.saturating_sub(started.elapsed()));
            for pin in &pins {
                match platform::refresh(pin, &exe) {
                    Ok(true) => log::info!("Refreshed the taskbar pin {}", pin.display()),
                    Ok(false) => {}
                    Err(err) => log::warn!("The taskbar pin {} could not be refreshed: {err}", pin.display()),
                }
            }
        }
    });
    if let Err(err) = spawned {
        log::warn!("The taskbar pins could not be refreshed: {err}");
    }
}

/// The installer saves a pin before its log's last line, so a pin older than the log was not saved
/// since that install: not by this launcher, and not by a player who pinned it anew.
fn is_due(pin: Option<SystemTime>, installed: Option<SystemTime>) -> bool {
    matches!((pin, installed), (Some(pin), Some(installed)) if pin <= installed)
}

fn modified(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).ok()?.modified().ok()
}

fn pins_folder() -> Option<PathBuf> {
    let roaming = std::env::var_os("APPDATA").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(roaming).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"))
}

fn links_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    entries.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))).collect()
}

mod platform {
    use std::path::Path;
    use windows::core::{Interface, Result, HSTRING, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READWRITE};
    use windows::Win32::UI::Shell::{IShellLinkW, SHChangeNotify, ShellLink, SHCNE_UPDATEITEM, SHCNF_FLUSHNOWAIT, SHCNF_PATHW};

    /// Saves `pin` again as it is and tells the taskbar, if it starts `exe`. False for another program's pin.
    pub fn refresh(pin: &Path, exe: &Path) -> Result<bool> {
        // SAFETY: COM is set up on this thread for as long as the objects `save` makes.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let saved = save(pin, exe);
            CoUninitialize();
            if saved? {
                let path = HSTRING::from(pin.as_os_str());
                // Not SHCNF_FLUSH, which waits for every window that listens (bug report #864).
                SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW | SHCNF_FLUSHNOWAIT, Some(path.as_ptr().cast()), None);
                return Ok(true);
            }
        }
        Ok(false)
    }

    unsafe fn save(pin: &Path, exe: &Path) -> Result<bool> {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = link.cast()?;
        file.Load(&HSTRING::from(pin.as_os_str()), STGM_READWRITE)?;
        let mut target = [0u16; 1024];
        link.GetPath(&mut target, std::ptr::null_mut(), 0)?;
        let length = target.iter().position(|unit| *unit == 0).unwrap_or(target.len());
        if !String::from_utf16_lossy(&target[..length]).eq_ignore_ascii_case(&exe.to_string_lossy()) {
            return Ok(false);
        }
        file.Save(PCWSTR::null(), true)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pin_is_due_until_it_is_saved_after_the_install() {
        let installed = SystemTime::now();
        let before = installed - Duration::from_millis(11);
        let after = installed + Duration::from_secs(10);
        assert!(is_due(Some(before), Some(installed)));
        assert!(!is_due(Some(after), Some(installed)));
        // No installer's log (a launcher installed long ago), or a pin that is gone.
        assert!(!is_due(Some(before), None));
        assert!(!is_due(None, Some(installed)));
    }

    /// On the real pin: `PPO_TRY_PIN=<the .lnk> PPO_TRY_EXE=<its program>`, with --ignored.
    #[test]
    #[ignore = "saves a real pin of the taskbar again"]
    fn saves_a_real_pin_again() {
        let pin = PathBuf::from(std::env::var_os("PPO_TRY_PIN").expect("PPO_TRY_PIN"));
        let exe = PathBuf::from(std::env::var_os("PPO_TRY_EXE").expect("PPO_TRY_EXE"));
        let (bytes, was) = (std::fs::read(&pin).unwrap(), modified(&pin));
        assert!(!platform::refresh(&pin, Path::new(r"C:\another program.exe")).unwrap());
        assert_eq!(modified(&pin), was);
        assert!(platform::refresh(&pin, &exe).unwrap());
        assert!(modified(&pin) > was);
        assert_eq!(std::fs::read(&pin).unwrap(), bytes);
    }
}
