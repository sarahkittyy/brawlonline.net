//! extract_dmg.ts. Based on: https://github.com/Richienb/extract-dmg/blob/4388bbbc806f7514f17d5a6d94556971cbf80096/index.js
//! The included typings for extract-dmg are wrong!! It's actually an async function that needs awaiting!
//! But the function is simple enough so let's just maintain it ourselves and fix the typing.
//!
//! `mountDmg`/`unmountDmg` are the npm `dmg` package's `mount`/`unmount` (0.1.0): `hdiutil` run
//! through `child_process.exec` (a shell). The commands and the reading of hdiutil's answer are
//! plain functions here, tested on every system; running them is macOS only and was never run.

use crate::error::{InstallError, InstallResult};
use crate::fsx;
use ppo_common::preconditions::Preconditions;

/// The `dmg` package's `/\/Volumes\/(.*)/m` (JavaScript's `.` stops at any line end).
fn volume_match(text: &str) -> Option<&str> {
    let start = text.find("/Volumes/")?;
    let rest = &text[start..];
    let end = rest.find(['\n', '\r', '\u{2028}', '\u{2029}']).unwrap_or(rest.len());
    Some(&rest[..end])
}

/// The command `mount` runs: `hdiutil mount -nobrowse "<path>"`.
pub fn mount_command(path: &str) -> String {
    ["hdiutil", "mount", "-nobrowse", &format!("\"{path}\"")].join(" ")
}

/// What `mount` answers for hdiutil's stdout: the mounted volume's path.
pub fn mount_result(stdout: &str) -> InstallResult<String> {
    volume_match(stdout)
        .map(str::to_owned)
        .ok_or_else(|| InstallError::new(format!("could not extract path out of mount result: {stdout}")))
}

/// The command `unmount` runs, or the error it throws for a path that is not a volume.
pub fn unmount_command(path: &str) -> InstallResult<String> {
    if volume_match(path).is_none() {
        return Err(InstallError::new("path must contain /Volumes/"));
    }
    Ok(["hdiutil", "unmount", &format!("\"{path}\"")].join(" "))
}

/// `child_process.exec(command)`'s error for a command that failed.
pub fn exec_failure_message(command: &str, stderr: &str) -> String {
    format!("Command failed: {command}\n{stderr}")
}

/// `child_process.exec(command, callback)` as the `dmg` package calls it: `/bin/sh -c <command>`
/// through Node's execFile (its pipes, the environment, a maxBuffer of 1 MiB, the error's text:
/// "Command failed: <command>\n<stderr>" for an exit other than 0); its stdout, or `err.message`.
#[cfg(unix)]
pub async fn exec(command: &str) -> InstallResult<String> {
    let options = ppo_common::node_exec::ExecOptions { max_buffer: 1024 * 1024, ..Default::default() };
    let outcome = ppo_common::node_exec::exec_shell(command, options).await;
    match outcome.error {
        Some(message) => Err(InstallError::new(message)),
        None => Ok(outcome.stdout),
    }
}

#[cfg(not(unix))]
pub async fn exec(command: &str) -> InstallResult<String> {
    // (hdiutil is macOS's: the macOS installer is never run on Windows.)
    Err(InstallError::new(exec_failure_message(command, "hdiutil: not found\n")))
}

pub async fn extract_dmg(filename: &str, destination: &str) -> InstallResult<Vec<String>> {
    Preconditions::check_state(filename.ends_with(".dmg"), &format!("Expected a dmg file, got {filename}"))?;

    let mount_path = mount_dmg(filename).await?;
    let files = fsx::readdir(&mount_path).await?;

    // Use fs-extra's copy() for macOS .app bundles.
    // Replacing this with fs.cp() has previously caused copied apps to fail
    // macOS code-signature validation ("app is damaged" errors).
    fsx::copy_tree(&mount_path, destination, false).await?;
    unmount_dmg(&mount_path).await?;
    Ok(files)
}

pub async fn mount_dmg(filename: &str) -> InstallResult<String> {
    mount_result(&exec(&mount_command(filename)).await?)
}

pub async fn unmount_dmg(mount_path: &str) -> InstallResult<()> {
    exec(&unmount_command(mount_path)?).await.map(|_| ())
}

/// The shell run as the `dmg` package runs it, with stand-in commands for hdiutil's (hdiutil itself
/// is never run here).
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn runs_the_command_in_the_shell_as_nodes_exec() {
        let out = exec("printf 'expected   CRC32 $1234\\n/dev/disk4s1\\tApple_HFS\\t/Volumes/Dolphin 1\\n'").await.unwrap();
        assert_eq!(mount_result(&out).unwrap(), "/Volumes/Dolphin 1");
        let err = exec("echo 'hdiutil: mount failed - no such file' >&2; exit 1").await.unwrap_err();
        assert_eq!(err.message, "Command failed: echo 'hdiutil: mount failed - no such file' >&2; exit 1\nhdiutil: mount failed - no such file\n");
        // What a system without hdiutil answers: the shell's own words, not a made-up line.
        let err = exec(&mount_command("/nowhere/a.dmg").replacen("hdiutil", "ppo-no-such-hdiutil", 1)).await.unwrap_err();
        assert!(err.message.starts_with("Command failed: ppo-no-such-hdiutil mount -nobrowse \"/nowhere/a.dmg\"\n"), "{}", err.message);
        assert!(err.message.contains("not found"), "{}", err.message);
    }
}
