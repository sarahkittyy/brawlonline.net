//! Moves a userData folder left from an earlier product name to the current one.
//!
//! Electron names the userData folder after the app (`<appData>/<productName>`, or
//! `<productName>-dev` unpackaged, see main.ts), so renaming the product would otherwise start
//! everyone on an empty profile. This must run before anything reads userData (the log file,
//! settings, sessions, Dolphin User folders, Chromium's profile).
//!
//! SPDX-License-Identifier: GPL-3.0-or-later
//!
//! Port of `main/legacy_user_data.ts`.

use ppo_common::node_error::NodeError;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegacyUserDataResult {
    /// The current folder exists, or no legacy folder does: nothing to do.
    None,
    /// The legacy folder was renamed to the current one.
    Moved { from: PathBuf, to: PathBuf },
    /// The rename failed; the caller should use `from` for this run.
    Kept { from: PathBuf, to: PathBuf, error: String },
}

/// The three calls of Node's `fs` the original takes (`Pick<typeof fs, "existsSync" | "statSync" | "renameSync">`).
pub trait Fs {
    fn exists(&self, path: &Path) -> bool;
    fn is_directory(&self, path: &Path) -> bool;
    /// `renameSync`, failing with Node's error.
    fn rename(&self, from: &Path, to: &Path) -> Result<(), NodeError>;
}

/// The real file system.
pub struct RealFs;

impl Fs for RealFs {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn is_directory(&self, path: &Path) -> bool {
        std::fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false)
    }

    /// libuv's rename (ppo-common's `node_fs::rename_sync`: MoveFileExW on Windows).
    fn rename(&self, from: &Path, to: &Path) -> Result<(), NodeError> {
        ppo_common::node_fs::rename_sync(from, to)
    }
}

/// * `user_data_dir`: the current userData folder (`app.getPath("userData")`)
/// * `legacy_names`: folder names the product used before, newest first, in the same folder as
///   `user_data_dir` and with the same suffix (e.g. `-dev`)
pub fn migrate_legacy_user_data(user_data_dir: &Path, legacy_names: &[String]) -> LegacyUserDataResult {
    migrate_legacy_user_data_with(user_data_dir, legacy_names, &RealFs)
}

pub fn migrate_legacy_user_data_with(user_data_dir: &Path, legacy_names: &[String], fs_impl: &dyn Fs) -> LegacyUserDataResult {
    if fs_impl.exists(user_data_dir) {
        return LegacyUserDataResult::None;
    }
    let parent = user_data_dir.parent().unwrap_or(user_data_dir);
    for name in legacy_names {
        let from = parent.join(name);
        if resolve(&from) == resolve(user_data_dir) {
            continue;
        }
        if !fs_impl.is_directory(&from) {
            continue;
        }
        return match fs_impl.rename(&from, user_data_dir) {
            Ok(()) => LegacyUserDataResult::Moved { from, to: user_data_dir.to_path_buf() },
            Err(err) => LegacyUserDataResult::Kept {
                error: err.message,
                from,
                to: user_data_dir.to_path_buf(),
            },
        };
    }
    LegacyUserDataResult::None
}

/// `path.resolve(p)`: absolute, without asking the disk.
fn resolve(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The legacy folder names for a run: `<name>-dev` unpackaged, as main.ts names the current one.
pub fn legacy_user_data_names(legacy_product_names: &[&str], is_packaged: bool) -> Vec<String> {
    legacy_product_names.iter().map(|n| if is_packaged { n.to_string() } else { format!("{n}-dev") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Dirs {
        app_data: PathBuf,
    }

    impl Dirs {
        fn new(case: &str) -> Self {
            let app_data = crate::test_support::scratch(&format!("legacy-user-data-{case}"));
            Self { app_data }
        }
        fn current(&self) -> PathBuf {
            self.app_data.join("Brawl Online-dev")
        }
        fn legacy(&self) -> PathBuf {
            self.app_data.join("PlusOnline-dev")
        }
    }

    impl Drop for Dirs {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.app_data);
        }
    }

    fn names() -> Vec<String> {
        vec!["PlusOnline-dev".to_string()]
    }

    #[test]
    fn renames_the_legacy_folder_keeping_its_contents() {
        let d = Dirs::new("renames");
        fs::create_dir_all(d.legacy().join("netplay")).unwrap();
        fs::write(d.legacy().join("Settings"), "{}").unwrap();

        assert_eq!(
            migrate_legacy_user_data(&d.current(), &names()),
            LegacyUserDataResult::Moved { from: d.legacy(), to: d.current() }
        );
        assert!(!d.legacy().exists());
        assert_eq!(fs::read_to_string(d.current().join("Settings")).unwrap(), "{}");
        assert!(d.current().join("netplay").exists());
    }

    #[test]
    fn leaves_both_alone_when_the_current_folder_exists() {
        let d = Dirs::new("both");
        fs::create_dir(d.legacy()).unwrap();
        fs::create_dir(d.current()).unwrap();

        assert_eq!(migrate_legacy_user_data(&d.current(), &names()), LegacyUserDataResult::None);
        assert!(d.legacy().exists());
    }

    #[test]
    fn does_nothing_without_a_legacy_folder_or_when_the_legacy_name_is_a_file() {
        let d = Dirs::new("nothing");
        assert_eq!(migrate_legacy_user_data(&d.current(), &names()), LegacyUserDataResult::None);
        fs::write(d.legacy(), "not a folder").unwrap();
        assert_eq!(migrate_legacy_user_data(&d.current(), &names()), LegacyUserDataResult::None);
        assert!(!d.current().exists());
    }

    #[test]
    fn reports_a_failed_rename_so_the_caller_can_keep_using_the_legacy_folder() {
        let d = Dirs::new("failed");
        fs::create_dir(d.legacy()).unwrap();
        struct Failing;
        impl Fs for Failing {
            fn exists(&self, path: &Path) -> bool {
                RealFs.exists(path)
            }
            fn is_directory(&self, path: &Path) -> bool {
                RealFs.is_directory(path)
            }
            fn rename(&self, _: &Path, _: &Path) -> Result<(), NodeError> {
                // The original's fake throws `new Error("EBUSY: resource busy or locked")`: an error
                // whose message is taken as it is.
                Err(NodeError::plain("EBUSY: resource busy or locked"))
            }
        }

        assert_eq!(
            migrate_legacy_user_data_with(&d.current(), &names(), &Failing),
            LegacyUserDataResult::Kept {
                from: d.legacy(),
                to: d.current(),
                error: "EBUSY: resource busy or locked".to_string(),
            }
        );
        assert!(d.legacy().exists());
    }

    #[test]
    fn adds_main_ts_s_dev_suffix_when_unpackaged() {
        assert_eq!(legacy_user_data_names(&["PlusOnline"], false), vec!["PlusOnline-dev"]);
        assert_eq!(legacy_user_data_names(&["PlusOnline"], true), vec!["PlusOnline"]);
    }
}
