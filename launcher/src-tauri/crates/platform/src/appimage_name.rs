//! Port of `main/appimage_name.ts`.

use ppo_core::Scope;
use std::path::PathBuf;

const LOG: Scope = Scope::new("");

/// The part of electron-updater's AppImageUpdater that an update's install goes through.
///
/// `installer_path` is the downloaded file (a getter on BaseUpdater). The original puts its own
/// value over that getter for the length of one install and removes it after;
/// `set_installer_path(Some(..))` and `set_installer_path(None)` are those two steps.
pub trait AppImageInstaller {
    type Options;
    fn installer_path(&self) -> Option<PathBuf>;
    fn set_installer_path(&mut self, path: Option<PathBuf>);
    fn do_install(&mut self, options: &Self::Options) -> bool;
}

/// Makes an AppImage update keep the file's name. electron-updater's AppImageUpdater moves the new
/// version over the running AppImage only when its name holds no version; otherwise it saves it under
/// the new version's name (Brawl-Online-0.2.5-x86_64.AppImage) and deletes the old file, which broke
/// every start menu entry and Steam shortcut to it at each update (the website's button linked the
/// versioned file until it linked BrawlOnline.AppImage). Giving the downloaded file the running
/// AppImage's name first makes electron-updater replace that file in place: same path, new version.
///
/// The original wraps `updater.doInstall`; here the wrapped call is this function: call it where
/// `doInstall` was called. `app_image` is `process.env.APPIMAGE`.
pub fn do_install_keeping_app_image_name<U: AppImageInstaller>(updater: &mut U, options: &U::Options, app_image: Option<&str>) -> bool {
    let running = app_image.filter(|v| !v.is_empty()).map(PathBuf::from);
    let downloaded = updater.installer_path().filter(|p| !p.as_os_str().is_empty());
    let (Some(running), Some(downloaded)) = (running, downloaded) else {
        return updater.do_install(options);
    };
    if downloaded.file_name() == running.file_name() {
        return updater.do_install(options);
    }
    let running_name = running.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let renamed = downloaded.parent().map(|dir| dir.join(&running_name)).unwrap_or_else(|| PathBuf::from(&running_name));
    if let Err(err) = std::fs::rename(&downloaded, &renamed) {
        // The original passes the Error as a second argument: the line ends with its stack, of which
        // the first line is this.
        LOG.warn(format!(
            "Could not give the update the AppImage's name {running_name}: Error: {}",
            crate::node_error::message(&err, "rename", &downloaded, Some(&renamed))
        ));
        return updater.do_install(options);
    }
    LOG.warn(format!("Installing the update as {}", running.display()));
    // installerPath is a getter on BaseUpdater (the downloaded file); this one answers for the install.
    updater.set_installer_path(Some(renamed));
    let installed = updater.do_install(options);
    updater.set_installer_path(None);
    installed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    // electron-updater's AppImageUpdater.doInstall, as far as the name goes: the running file is
    // replaced in place when the downloaded one has its name or its name holds no version, else the
    // new file goes next to it under the downloaded file's name.
    struct FakeUpdater {
        installed: Vec<PathBuf>,
        downloaded: Option<PathBuf>,
        over: Option<PathBuf>,
        app_image: PathBuf,
        /// `vi.spyOn(updater, "doInstall").mockReturnValue(..)`: the install does nothing and answers this.
        mock: Option<bool>,
        calls: usize,
    }

    impl FakeUpdater {
        fn new(downloaded: Option<PathBuf>, app_image: &Path) -> Self {
            Self { installed: vec![], downloaded, over: None, app_image: app_image.to_path_buf(), mock: None, calls: 0 }
        }
    }

    fn has_version(name: &str) -> bool {
        // /\d+\.\d+\.\d+/
        let bytes = name.as_bytes();
        (0..bytes.len()).any(|start| {
            let mut i = start;
            for part in 0..3 {
                let from = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i == from {
                    return false;
                }
                if part < 2 {
                    if bytes.get(i) != Some(&b'.') {
                        return false;
                    }
                    i += 1;
                }
            }
            true
        })
    }

    impl AppImageInstaller for FakeUpdater {
        type Options = ();

        fn installer_path(&self) -> Option<PathBuf> {
            self.over.clone().or_else(|| self.downloaded.clone())
        }

        fn set_installer_path(&mut self, path: Option<PathBuf>) {
            self.over = path;
        }

        fn do_install(&mut self, _options: &()) -> bool {
            self.calls += 1;
            if let Some(answer) = self.mock {
                return answer;
            }
            let from = self.installer_path().unwrap();
            let name = self.app_image.file_name().unwrap().to_string_lossy().into_owned();
            let destination = if from.file_name().unwrap().to_string_lossy() == name || !has_version(&name) {
                self.app_image.clone()
            } else {
                self.app_image.parent().unwrap().join(from.file_name().unwrap())
            };
            fs::remove_file(&self.app_image).unwrap();
            fs::write(&destination, fs::read(&from).unwrap()).unwrap();
            fs::remove_file(&from).unwrap();
            self.installed.push(destination);
            true
        }
    }

    struct Dirs {
        dir: PathBuf,
        apps: PathBuf,
        pending: PathBuf,
    }

    impl Dirs {
        fn new(case: &str) -> Self {
            let dir = crate::test_support::scratch(&format!("appimage-name-{case}"));
            let (apps, pending) = (dir.join("Applications"), dir.join("pending"));
            fs::create_dir(&apps).unwrap();
            fs::create_dir(&pending).unwrap();
            Self { dir, apps, pending }
        }
    }

    impl Drop for Dirs {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn replaces_a_versioned_appimage_under_its_own_name() {
        let d = Dirs::new("versioned");
        let running = d.apps.join("Brawl-Online-0.2.3-x86_64.AppImage");
        let downloaded = d.pending.join("Brawl-Online-0.2.5-x86_64.AppImage");
        fs::write(&running, "old").unwrap();
        fs::write(&downloaded, "new").unwrap();
        let mut updater = FakeUpdater::new(Some(downloaded.clone()), &running);

        assert!(do_install_keeping_app_image_name(&mut updater, &(), running.to_str()));

        assert_eq!(updater.installed, vec![running.clone()]);
        assert_eq!(fs::read_to_string(&running).unwrap(), "new");
        assert!(!d.apps.join("Brawl-Online-0.2.5-x86_64.AppImage").exists());
        // The getter answers again after the install.
        assert_eq!(updater.installer_path(), Some(downloaded));
    }

    #[test]
    fn leaves_a_name_without_a_version_as_electron_updater_does() {
        let d = Dirs::new("unversioned");
        let running = d.apps.join("BrawlOnline.AppImage");
        let downloaded = d.pending.join("Brawl-Online-0.2.5-x86_64.AppImage");
        fs::write(&running, "old").unwrap();
        fs::write(&downloaded, "new").unwrap();
        let mut updater = FakeUpdater::new(Some(downloaded), &running);

        do_install_keeping_app_image_name(&mut updater, &(), running.to_str());

        assert_eq!(updater.installed, vec![running.clone()]);
        assert_eq!(fs::read_to_string(&running).unwrap(), "new");
    }

    #[test]
    fn installs_as_before_when_the_download_cannot_be_renamed() {
        let d = Dirs::new("missing");
        let running = d.apps.join("Brawl-Online-0.2.3-x86_64.AppImage");
        let missing = d.pending.join("Brawl-Online-0.2.5-x86_64.AppImage");
        fs::write(&running, "old").unwrap();
        let mut updater = FakeUpdater::new(Some(missing.clone()), &running);
        updater.mock = Some(false);

        assert!(!do_install_keeping_app_image_name(&mut updater, &(), running.to_str()));
        assert_eq!(updater.calls, 1);
        assert_eq!(updater.installer_path(), Some(missing));
    }

    #[test]
    fn does_nothing_outside_an_appimage() {
        let d = Dirs::new("outside");
        let downloaded = d.pending.join("Brawl-Online-0.2.5-x86_64.AppImage");
        fs::write(&downloaded, "new").unwrap();
        let mut updater = FakeUpdater::new(Some(downloaded.clone()), &d.apps.join("x.AppImage"));
        updater.mock = Some(true);

        do_install_keeping_app_image_name(&mut updater, &(), None);

        assert_eq!(updater.calls, 1);
        assert!(downloaded.exists());
    }
}
