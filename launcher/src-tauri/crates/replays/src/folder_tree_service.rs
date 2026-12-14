//! (launcher/src/replays/folder_tree_service.ts)

use std::sync::{Arc, Mutex};

use ppo_common::is_subdirectory::is_subdirectory;

use ppo_common::node_path;
use crate::streaming_folder_service::list_sub_folders_async;
use crate::types::FolderResult;

/// What `select` fails with: `new Error(message)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderTreeError(pub String);

impl std::fmt::Display for FolderTreeError {
    /// `String(err)`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Error: {}", self.0)
    }
}

impl std::error::Error for FolderTreeError {}

/// The Replays page's folder tree: the replay folders, each opened as far as the page went into it.
#[derive(Clone)]
pub struct FolderTreeService {
    tree: Arc<Mutex<Vec<FolderResult>>>,
    /// The launcher's locale: the alphabet a folder's subfolders are listed in.
    locale: Arc<str>,
}

impl FolderTreeService {
    pub fn new(locale: &str) -> Self {
        Self { tree: Arc::new(Mutex::new(Vec::new())), locale: locale.into() }
    }

    pub fn init(&self, root_folders: &[String]) -> Vec<FolderResult> {
        let tree: Vec<FolderResult> = root_folders
            .iter()
            .map(|full_path| {
                let name = node_path::basename(full_path);
                FolderResult { name, full_path: full_path.clone(), subdirectories: Vec::new(), collapsed: Some(false) }
            })
            .collect();
        *self.tree.lock().unwrap() = tree.clone();
        tree
    }

    /// Whether the tree has no folder (`select` then finds none without looking at what it is given).
    pub fn is_empty(&self) -> bool {
        self.tree.lock().unwrap().is_empty()
    }

    pub async fn select(&self, folder: &str) -> Result<Vec<FolderResult>, FolderTreeError> {
        let (this, folder) = (self.clone(), folder.to_string());
        tokio::task::spawn_blocking(move || this.select_blocking(&folder))
            .await
            .unwrap_or_else(|err| Err(FolderTreeError(err.to_string())))
    }

    /// [`FolderTreeService::select`] on this thread (it reads folders).
    pub fn select_blocking(&self, folder: &str) -> Result<Vec<FolderResult>, FolderTreeError> {
        let mut tree = self.tree.lock().unwrap();
        let child_node = find_child(folder, &mut tree, &self.locale)?;
        child_node.subdirectories = list_sub_folders_async(folder, &self.locale);
        Ok(tree.clone())
    }
}

fn find_child<'a>(folder: &str, nodes: &'a mut [FolderResult], locale: &str) -> Result<&'a mut FolderResult, FolderTreeError> {
    let res = nodes
        .iter_mut()
        .find(|node| node.full_path == folder || is_subdirectory(&node.full_path, folder))
        .ok_or_else(|| FolderTreeError(format!("Could not find folder {folder}")))?;

    if res.full_path == folder {
        // We're done
        return Ok(res);
    }

    // Expand the subdirectories if necessary
    if res.subdirectories.is_empty() {
        res.subdirectories = list_sub_folders_async(&res.full_path, locale);
    }

    find_child(folder, &mut res.subdirectories, locale)
}

/// Returns the tree structure of a folder.
#[deprecated(note = "Use list_sub_folders_async from streaming_folder_service directly")]
pub fn generate_sub_folder_tree(folder: &str, locale: &str) -> Vec<FolderResult> {
    crate::streaming_folder_service::console_write("stdout", format!("generating subfolder tree for folder: {folder}\n"));
    list_sub_folders_async(folder, locale)
}
