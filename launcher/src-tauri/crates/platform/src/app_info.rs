//! Who and where the app is: `ppo_core::AppInfo` as Electron's `app` reports it for this launcher.

use crate::paths::{self, SystemPaths};
use ppo_common::product::PRODUCT_NAME;
use ppo_core::{AppInfo, AppPaths, Platform};
use std::path::PathBuf;

/// What the binary knows of itself.
#[derive(Debug, Clone)]
pub struct AppIdentity {
    /// `app.isPackaged`: an installed launcher. (Electron: the executable is not named "electron".)
    pub packaged: bool,
    /// `app.getVersion()`: release/app/package.json's version, which the build gives the binary.
    pub version: String,
    /// `process.resourcesPath`, when it is not Electron's place for it (a development run, whose
    /// resources are in the checkout). `None`: `resources` beside the executable, or the bundle's.
    pub resources: Option<PathBuf>,
}

/// `app.getName()`: the product name; main.ts names an unpackaged run `<product>-dev`, so that it
/// has its own profile folder apart from an installed copy's.
pub fn app_name(packaged: bool) -> String {
    if packaged {
        PRODUCT_NAME.to_string()
    } else {
        format!("{PRODUCT_NAME}-dev")
    }
}

/// The AppInfo from the system's folders: userData is `<appData>/<name>` and logs Electron's default,
/// as before main.ts's test mode or anything else sets them.
pub fn app_info_from(identity: &AppIdentity, platform: Platform, system: SystemPaths, locale: String, cwd: PathBuf) -> AppInfo {
    let name = app_name(identity.packaged);
    let user_data = paths::default_user_data(&system.app_data, &name);
    let logs = paths::default_logs(platform, &system.home, &user_data, &name);
    let resources = identity.resources.clone().unwrap_or_else(|| paths::resources_path(platform, &system.exe));
    AppInfo {
        name,
        version: identity.version.clone(),
        packaged: identity.packaged,
        locale,
        platform,
        paths: AppPaths {
            user_data,
            app_data: system.app_data,
            logs,
            temp: system.temp,
            home: system.home,
            desktop: system.desktop,
            documents: system.documents,
            downloads: system.downloads,
            videos: system.videos,
            exe: system.exe,
            resources,
            cwd,
        },
    }
}

/// The AppInfo of this process on this system. Nothing is created on disk (Electron creates the
/// userData folder when it is first asked for: [`crate::startup`] does that at the same moment).
pub fn app_info(identity: &AppIdentity) -> AppInfo {
    app_info_from(
        identity,
        Platform::current(),
        paths::system_paths(),
        crate::locale::app_locale(),
        std::env::current_dir().unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn system(root: &Path) -> SystemPaths {
        SystemPaths {
            home: root.join("home"),
            app_data: root.join("home").join("AppData").join("Roaming"),
            temp: root.join("temp"),
            desktop: root.join("home").join("Desktop"),
            documents: root.join("home").join("Documents"),
            downloads: root.join("home").join("Downloads"),
            videos: root.join("home").join("Videos"),
            exe: root.join("install").join("Brawl Online.exe"),
        }
    }

    #[test]
    fn a_packaged_launcher_is_the_product_and_an_unpackaged_one_its_dev() {
        let root = Path::new("root");
        let packaged = AppIdentity { packaged: true, version: "0.2.48".into(), resources: None };
        let info = app_info_from(&packaged, Platform::Windows, system(root), "en-US".into(), root.join("cwd"));
        assert_eq!(info.name, "Brawl Online");
        assert_eq!(info.version, "0.2.48");
        assert!(info.packaged);
        assert_eq!(info.paths.user_data, root.join("home").join("AppData").join("Roaming").join("Brawl Online"));
        assert_eq!(info.paths.logs, info.paths.user_data.join("logs"));
        assert_eq!(info.paths.resources, root.join("install").join("resources"));
        assert_eq!(info.paths.cwd, root.join("cwd"));

        let dev = AppIdentity { packaged: false, version: "0.1.0".into(), resources: Some(root.join("checkout").join("resources")) };
        let info = app_info_from(&dev, Platform::Mac, system(root), "de".into(), root.join("cwd"));
        assert_eq!(info.name, "Brawl Online-dev");
        assert_eq!(info.paths.user_data, root.join("home").join("AppData").join("Roaming").join("Brawl Online-dev"));
        assert_eq!(info.paths.logs, root.join("home").join("Library").join("Logs").join("Brawl Online-dev"));
        assert_eq!(info.paths.resources, root.join("checkout").join("resources"));
        assert_eq!(info.locale, "de");
    }
}
