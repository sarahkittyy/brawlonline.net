//! The player's play key file (where the installation finds it): written and deleted.

use crate::error::{DolphinError, DolphinResult};
use crate::from_others::file_exists;
use crate::js::json_stringify_value_pretty;
use crate::types::DolphinInstallation;
use serde_json::Value;

/// `play_key`: the `PlayKey` (types.rs) as the page sent it. It is written as it came, with its
/// fields in the page's order (`JSON.stringify(playKey, null, 2)`), not through the Rust type, which
/// would leave out a field the page adds and write the others in its own order.
pub async fn write_play_key_file(installation: &dyn DolphinInstallation, play_key: &Value) -> DolphinResult<()> {
    let key_path = installation.find_play_key().await?;
    let contents = json_stringify_value_pretty(play_key, 2);
    tokio::fs::write(&key_path, contents).await.map_err(|e| DolphinError::fs(&e, "open", &key_path))?;
    Ok(())
}

pub async fn delete_play_key_file(installation: &dyn DolphinInstallation) -> DolphinResult<()> {
    let key_path = installation.find_play_key().await?;
    let play_key_exists = file_exists(&key_path).await;
    if play_key_exists {
        ppo_common::node_fs::unlink_path(&key_path).await.map_err(DolphinError::from)?;
    }
    Ok(())
}
