//! Notes the launcher version that runs, and whether its changelog is still to be shown.

use std::future::Future;

/// Whether this start is the first of a new launcher version on a computer that ran another one
/// (docs/design/changelog.md): then the page shows the newest changelog once (changelogPending,
/// lib/changelog). `last_run_version` is the version that ran before (absent before the release that
/// brought changelogs); a launcher with no settings at all is a new install, which shows none.
pub fn is_launcher_update(last_run_version: Option<&str>, version: &str, fresh_install: bool) -> bool {
    match last_run_version {
        None => !fresh_install,
        Some(last) => last != version,
    }
}

/// What [`note_launch_version`] takes of the settings manager (`@settings/settings_manager`).
pub trait LaunchVersionSettings {
    type Error;
    /// `settingsManager.get().lastRunVersion`
    fn last_run_version(&self) -> Option<String>;
    /// `settingsManager.freshInstall`
    fn fresh_install(&self) -> bool;
    /// `settingsManager.updateSetting("changelogPending", value)`
    fn set_changelog_pending(&self, value: bool) -> impl Future<Output = Result<(), Self::Error>>;
    /// `settingsManager.updateSetting("lastRunVersion", version)`
    fn set_last_run_version(&self, version: &str) -> impl Future<Output = Result<(), Self::Error>>;
}

/// Notes the version that runs now, and a pending changelog when it is an update. Before the window opens.
pub async fn note_launch_version<S: LaunchVersionSettings>(settings_manager: &S, version: &str) -> Result<(), S::Error> {
    let last_run_version = settings_manager.last_run_version();
    if is_launcher_update(last_run_version.as_deref(), version, settings_manager.fresh_install()) {
        settings_manager.set_changelog_pending(true).await?;
    }
    settings_manager.set_last_run_version(version).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn is_an_update_when_another_version_ran_last() {
        assert!(is_launcher_update(Some("0.2.8"), "0.2.9", false));
        // A downgrade too: the changelog's own dates decide what it shows.
        assert!(is_launcher_update(Some("0.3.0"), "0.2.9", false));
    }

    #[test]
    fn is_not_one_at_a_start_of_the_same_version() {
        assert!(!is_launcher_update(Some("0.2.9"), "0.2.9", false));
    }

    #[test]
    fn counts_the_first_start_after_the_release_with_changelogs_as_an_update() {
        assert!(is_launcher_update(None, "0.2.9", false));
    }

    #[test]
    fn shows_none_on_a_new_install() {
        assert!(!is_launcher_update(None, "0.2.9", true));
    }

    struct Settings {
        last: Option<String>,
        fresh: bool,
        writes: RefCell<Vec<String>>,
    }

    impl LaunchVersionSettings for Settings {
        type Error = ();
        fn last_run_version(&self) -> Option<String> {
            self.last.clone()
        }
        fn fresh_install(&self) -> bool {
            self.fresh
        }
        async fn set_changelog_pending(&self, value: bool) -> Result<(), ()> {
            self.writes.borrow_mut().push(format!("changelogPending={value}"));
            Ok(())
        }
        async fn set_last_run_version(&self, version: &str) -> Result<(), ()> {
            self.writes.borrow_mut().push(format!("lastRunVersion={version}"));
            Ok(())
        }
    }

    fn run(last: Option<&str>, fresh: bool) -> Vec<String> {
        let settings = Settings { last: last.map(String::from), fresh, writes: RefCell::new(vec![]) };
        let mut future = std::pin::pin!(note_launch_version(&settings, "0.2.9"));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(future.as_mut().poll(&mut context).is_ready());
        let writes = settings.writes.borrow().clone();
        writes
    }

    // This pins the order of noteLaunchVersion's two writes.
    #[test]
    fn notes_the_version_and_a_pending_changelog_first() {
        assert_eq!(run(Some("0.2.8"), false), ["changelogPending=true", "lastRunVersion=0.2.9"]);
        assert_eq!(run(Some("0.2.9"), false), ["lastRunVersion=0.2.9"]);
        assert_eq!(run(None, true), ["lastRunVersion=0.2.9"]);
    }
}
