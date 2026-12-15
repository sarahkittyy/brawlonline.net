//! main.ts' start clears `<userData>/temp` with `rm(tmpDir, { recursive: true, force: true })`, libuv's
//! calls (ppo-common's `node_fs::rm_blocking`): a file another program holds open shared for delete is
//! left pending, so the folder's rmdir fails with ENOTEMPTY and the call with it, as in the original.
//! Rust's delete freed the file's name at once and the folder was cleared. Not in the original's tests.

#[cfg(windows)]
#[test]
fn does_not_clear_the_temp_folder_while_another_program_holds_a_file_in_it_open() {
    use std::os::windows::fs::OpenOptionsExt;

    let user_data = std::env::temp_dir().join(format!("ppo-main-clear-temp-held-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&user_data);
    std::fs::create_dir_all(user_data.join("temp")).unwrap();
    let file = user_data.join("temp").join("held.bin");
    std::fs::write(&file, "held").unwrap();
    let user_data_text = user_data.to_string_lossy().into_owned();

    // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
    let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2 | 4).open(&file).unwrap();
    let err = ppo_main::setup::clear_temp_folder(&user_data_text).unwrap_err();
    assert!(err.message.starts_with("ENOTEMPTY: directory not empty, rmdir '"), "{}", err.message);
    assert_eq!(err.code.as_deref(), Some("ENOTEMPTY"));
    drop(held);
    ppo_main::setup::clear_temp_folder(&user_data_text).unwrap();
    assert_eq!(std::fs::read_dir(user_data.join("temp")).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(&user_data);
}
