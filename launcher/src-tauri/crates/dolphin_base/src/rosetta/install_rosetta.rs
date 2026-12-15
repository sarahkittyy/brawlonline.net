//! launcher/src/dolphin/rosetta/install_rosetta.ts

use ppo_common::node_exec::{exec_file_node, ErrorCode, ExecFileOptions};
use ppo_core::Platform;

pub const INSTALL_ROSETTA_SCRIPT: &str = "
  do shell script \"/usr/sbin/softwareupdate --install-rosetta --agree-to-license\" with administrator privileges
";

/// The program the original runs. Never run by a test: it asks for an administrator's password.
pub const OSASCRIPT: &str = "/usr/bin/osascript";

/// osascript's exit code: 0 when Rosetta was installed, 1 when osascript could not be run or was
/// ended by a signal. (Not on macOS: 0, nothing is run.)
pub async fn install_rosetta_elevated() -> i32 {
    // This only makes sense on macOS
    if Platform::current() != Platform::Mac {
        return 0;
    }

    run_elevated(OSASCRIPT).await
}

/// `execFile(program, ["-e", INSTALL_ROSETTA_SCRIPT], (err) => ...)` as Node runs it (its pipes,
/// the environment, a maxBuffer of 1 MiB): 0 without an error, `err.code` when it is a number (the
/// exit code), else 1 (a start that failed, a signal, too much output). A program other than
/// osascript is a test's stand-in.
pub async fn run_elevated(program: &str) -> i32 {
    let args = ["-e".to_string(), INSTALL_ROSETTA_SCRIPT.to_string()];
    match exec_file_node(program, &args, &ExecFileOptions::default()).await {
        Ok(result) => match result.error {
            None => 0,
            // `typeof err.code === "number" ? err.code : 1`
            Some(err) => match err.code {
                Some(ErrorCode::Number(code)) => code as i32,
                _ => 1,
            },
        },
        // execFile threw inside the Promise's executor: the original's promise rejects there,
        // which an exit code cannot say (no such start on macOS but a broken system's).
        Err(_) => 1,
    }
}

/// Stand-ins for osascript (shell scripts): the real one is never run here.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn stand_in(dir: &std::path::Path, name: &str, body: &str) -> String {
        let file = dir.join(name);
        std::fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        file.to_string_lossy().into_owned()
    }

    /// A scratch folder in the system's temp folder, removed when dropped.
    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn answers_the_installers_exit_code_and_1_when_it_cannot_say() {
        let dir = Scratch(std::env::temp_dir().join(format!("ppo-rosetta-{}", std::process::id())));
        std::fs::create_dir_all(&dir.0).unwrap();
        let dir = dir.0.as_path();
        let seen = dir.join("args");
        let ok = stand_in(dir, "ok", &format!("printf '%s\\n' \"$@\" > '{}'", seen.display()));
        assert_eq!(run_elevated(&ok).await, 0);
        // The script reached the program as one argument after -e.
        assert_eq!(std::fs::read_to_string(&seen).unwrap(), format!("-e\n{INSTALL_ROSETTA_SCRIPT}\n"));
        assert_eq!(run_elevated(&stand_in(dir, "refused", "echo 'User canceled.' >&2; exit 3")).await, 3);
        assert_eq!(run_elevated(&stand_in(dir, "killed", "kill -9 $$")).await, 1);
        assert_eq!(run_elevated(&dir.join("missing").to_string_lossy()).await, 1);
    }

    /// Off macOS nothing is run and the answer is 0.
    #[cfg(not(target_os = "macos"))]
    #[tokio::test]
    async fn runs_nothing_off_macos() {
        assert_eq!(install_rosetta_elevated().await, 0);
    }
}
