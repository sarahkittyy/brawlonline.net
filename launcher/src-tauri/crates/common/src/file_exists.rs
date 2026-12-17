//! Whether there is something at a path.

use std::path::Path;

/// `fs.access(filePath, F_OK)` without an error: there is something at the path (a file, a folder).
///
/// On Windows Node asks for the path's attributes, which a link has even when what it points to
/// is gone; elsewhere a link is followed.
pub async fn file_exists(file_path: impl AsRef<Path>) -> bool {
    let path = file_path.as_ref();
    if cfg!(windows) {
        crate::fs_stat::symlink_metadata_async(path).await.is_ok()
    } else {
        crate::fs_stat::metadata_async(path).await.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::file_exists;

    #[tokio::test]
    async fn a_file_or_folder_exists_and_a_missing_path_does_not() {
        let root = crate::test_support::temp_dir("file-exists");
        let file = root.join("f é.bin");
        std::fs::write(&file, b"x").unwrap();
        assert!(file_exists(&file).await);
        assert!(file_exists(&root).await);
        assert!(!file_exists(root.join("nope.bin")).await);
        assert!(!file_exists(root.join("nope").join("deeper.bin")).await);
        assert!(!file_exists("").await);
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_dir(&root).unwrap();
    }
}
