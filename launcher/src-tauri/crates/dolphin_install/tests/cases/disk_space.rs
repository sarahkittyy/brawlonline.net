//! Free-space checks and disk-full messages.

use crate::support::join;
use ppo_common::disk_space::{disk_space_message, format_bytes, is_disk_space_error, without_ipc_prefix, DiskSpace};
use ppo_core::Platform;
use ppo_dolphin_install::disk_space::*;
use ppo_dolphin_install::{BoxFuture, InstallError};

fn enospc(p: Option<&str>) -> InstallError {
    let err = InstallError::new("ENOSPC: no space left on device, write").with_code("ENOSPC");
    match p {
        Some(p) => err.with_path(p),
        None => err,
    }
}

fn free(bytes: Option<f64>) -> impl Fn(&str) -> BoxFuture<'static, Option<f64>> + Send + Sync {
    move |_dir: &str| Box::pin(async move { bytes })
}

fn tmpdir() -> String {
    ppo_dolphin_base::node_fs::os_tmpdir()
}

// disk-full messages

#[test]
fn name_the_drive_what_needs_the_room_the_sizes_and_what_to_do() {
    assert_eq!(
        disk_space_message(DiskSpace { what: "Dolphin", place: "C:", need_bytes: Some(4.2e9), free_bytes: Some(1.25e9) }),
        "Not enough disk space on C: for Dolphin: 4.2 GB needed, 1.3 GB free. Free up space on C: and restart the launcher, or move your Brawl Online folder to another drive in Settings > Folders."
    );
    assert_eq!(
        disk_space_message(DiskSpace { what: "Dolphin's set-up", place: "C:", need_bytes: None, free_bytes: Some(12e6) }),
        "Not enough disk space on C: for Dolphin's set-up: the disk is full (12 MB free). Free up space on C: and restart the launcher, or move your Brawl Online folder to another drive in Settings > Folders."
    );
    assert_eq!(
        disk_space_message(DiskSpace { what: "the game", place: "D:", need_bytes: None, free_bytes: None }),
        "Not enough disk space on D: for the game: the disk is full. Free up space on D: and restart the launcher, or move your Brawl Online folder to another drive in Settings > Folders."
    );
}

#[test]
fn are_recognised_through_ipc_and_the_ipc_prefix_comes_off() {
    let ipc = "Error invoking remote method 'downloadDolphin': DiskSpaceError: Not enough disk space on C: for Dolphin: 1 GB needed";
    assert!(is_disk_space_error(ipc));
    assert!(!is_disk_space_error("Error invoking remote method 'downloadDolphin': Error: EPERM"));
    // (isDiskSpaceError(undefined): there is no message to ask about here)
    assert_eq!(without_ipc_prefix(ipc), "Not enough disk space on C: for Dolphin: 1 GB needed");
    assert_eq!(without_ipc_prefix("Error invoking remote method 'x': Error: No netplay Dolphin found"), "No netplay Dolphin found");
    assert_eq!(without_ipc_prefix("Dolphin is already open"), "Dolphin is already open");
    assert_eq!(format_bytes(2114556060.0), "2.1 GB");
}

// diskPlace

#[test]
fn is_the_drive_letter_on_windows_and_the_folders_disk_elsewhere() {
    assert_eq!(disk_place(r"C:\Users\p\AppData\Roaming\Brawl Online\netplay", Platform::Windows), "C:");
    assert_eq!(disk_place("e:/games/netplay", Platform::Windows), "E:");
    let share = r"\\server\share\netplay";
    assert_eq!(disk_place(share, Platform::Windows), format!("the disk of {share}"));
    assert_eq!(
        disk_place("/home/p/.config/Brawl Online/netplay", Platform::Linux),
        "the disk of /home/p/.config/Brawl Online/netplay"
    );
}

// ensureFreeSpace

#[tokio::test]
async fn refuses_below_the_need_plus_the_margin_and_passes_at_it_or_when_the_space_is_unknown() {
    let need = 1e9;
    let dir = "/x";
    let err = ensure_free_space(dir, need, "Dolphin", Some(&free(Some(need + DISK_SPACE_MARGIN - 1.0)))).await.unwrap_err();
    assert!(err.is_disk_space_error());
    assert_eq!(ensure_free_space(dir, need, "Dolphin", Some(&free(Some(need + DISK_SPACE_MARGIN)))).await, Ok(()));
    assert_eq!(ensure_free_space(dir, need, "Dolphin", Some(&free(None))).await, Ok(()));
    assert_eq!(ensure_free_space(dir, 0.0, "Dolphin", Some(&free(Some(0.0)))).await, Ok(()));
}

#[tokio::test]
async fn reads_the_free_space_of_a_folder_that_does_not_exist_yet_from_its_parent() {
    let missing = format!("no-such-{}", std::process::id());
    let free = free_disk_bytes(&join(&[&tmpdir(), &missing, "netplay", "User"])).await;
    assert!(free.unwrap() > 0.0);
    assert!(!std::path::Path::new(&join(&[&tmpdir(), &missing])).exists());
}

// asDiskSpaceError

#[tokio::test]
async fn words_enospc_for_the_player_and_leaves_other_errors_alone() {
    let free = free(Some(5e6));
    let dir = join(&[&tmpdir(), "netplay"]);
    let out = as_disk_space_error(enospc(None), &dir, "Dolphin's set-up", None, Some(&free)).await;
    assert!(out.is_disk_space_error());
    assert!(out.message.contains("for Dolphin's set-up: the disk is full (5 MB free)."));

    let sized =
        as_disk_space_error(enospc(Some(&join(&[&dir, "sd.raw.partial"]))), &dir, "the SD card copy", Some(2_097_152_000.0), Some(&free))
            .await;
    assert!(sized.message.contains(&format!("{} needed, 5 MB free", format_bytes(2_097_152_000.0 + DISK_SPACE_MARGIN))));

    let other = InstallError::new("EPERM: operation not permitted");
    assert_eq!(as_disk_space_error(other.clone(), &dir, "Dolphin", None, Some(&free)).await, other);
    // Already worded: kept, not wrapped again.
    let worded = disk_space_error("Not enough disk space on C: for Dolphin: 1 GB needed");
    assert_eq!(as_disk_space_error(worded.clone(), &dir, "the game", None, Some(&free)).await, worded);
}

#[test]
fn knows_enospc_by_its_code_or_its_message() {
    assert!(is_disk_full(&enospc(None)));
    assert!(is_disk_full(&InstallError::new("write ENOSPC")));
    assert!(!is_disk_full(&InstallError::new("EIO: i/o error, read")));
    // (isDiskFull(null): an error that is no error has no Rust form)
}
