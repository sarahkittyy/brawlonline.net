//! install.ts `removeAll`'s removeTree is libuv's delete (ppo-common's `remove_tree_node`, Node's
//! `rm(root, { recursive: true, force: true })` tried again while a held file gives an error): a file
//! another program holds open shared for delete is left pending, so the root's rmdir fails, then the
//! pending file's lstat (EPERM), and removeAll rejects after its tries, as in the original. Rust's
//! delete freed the file's name at once and the root went. Not in the original's tests.

#[cfg(windows)]
#[tokio::test]
async fn does_not_remove_brawlback_while_another_program_holds_a_file_of_it_open() {
    use ppo_brawlback::install::{remove_all, BrawlbackFiles};
    use std::os::windows::fs::OpenOptionsExt;

    let root = std::env::temp_dir().join(format!("ppo-brawlback-remove-held-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("User").join("Config")).unwrap();
    let held_file = root.join("User").join("Config").join("Dolphin.ini");
    std::fs::write(&held_file, "[Core]\n").unwrap();
    std::fs::write(root.join("sd.raw"), "card").unwrap();
    let root_text = root.to_string_lossy().into_owned();
    let files = BrawlbackFiles::new(root_text.clone(), format!("{root_text}\\Dolphin.exe"));

    // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
    let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2 | 4).open(&held_file).unwrap();
    let err = remove_all(&files).await.unwrap_err();
    // (The first try ends with ENOTEMPTY at the rmdir; the tries after it with EPERM at the pending file's lstat.)
    assert!(err.message.starts_with("EPERM: operation not permitted, lstat '"), "{}", err.message);
    assert!(root.exists());
    drop(held);
    remove_all(&files).await.unwrap();
    assert!(!root.exists());
}
