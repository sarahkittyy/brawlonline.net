//! launcher/src/dolphin/rosetta/install_rosetta.ts

use ppo_core::Platform;
use std::process::Stdio;

pub const INSTALL_ROSETTA_SCRIPT: &str = "
  do shell script \"/usr/sbin/softwareupdate --install-rosetta --agree-to-license\" with administrator privileges
";

/// osascript's exit code: 0 when Rosetta was installed, 1 when osascript could not be run or was
/// ended by a signal. (Not on macOS: 0, nothing is run.)
pub async fn install_rosetta_elevated() -> i32 {
    // This only makes sense on macOS
    if Platform::current() != Platform::Mac {
        return 0;
    }

    let output = tokio::process::Command::new("/usr/bin/osascript")
        .args(["-e", INSTALL_ROSETTA_SCRIPT])
        .stdin(Stdio::null())
        .output()
        .await;
    match output {
        Ok(output) if output.status.success() => 0,
        // `typeof err.code === "number" ? err.code : 1`
        Ok(output) => output.status.code().unwrap_or(1),
        Err(_) => 1,
    }
}
