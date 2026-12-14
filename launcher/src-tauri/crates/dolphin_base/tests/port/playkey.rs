//! playkey.ts (no tests in the original): the golden file of tests/golden/tools.golden.ts.

use crate::support::{exists, golden, read, TempDir};
use futures::future::BoxFuture;
use ppo_dolphin_base::config::config::{PartialSyncedDolphinSettings, SyncedDolphinSettings};
use ppo_dolphin_base::playkey::{delete_play_key_file, write_play_key_file};
use ppo_dolphin_base::types::{DolphinInstallation, DownloadAndInstallOptions, ValidateOptions};
use ppo_dolphin_base::DolphinResult;

/// An installation that only knows where its user.json is.
pub(crate) struct KeyOnly(pub(crate) String);

impl DolphinInstallation for KeyOnly {
    fn installation_folder(&self) -> &str {
        unimplemented!()
    }
    fn user_folder(&self) -> String {
        unimplemented!()
    }
    fn sys_folder(&self) -> String {
        unimplemented!()
    }
    fn find_dolphin_executable(&self) -> BoxFuture<'_, DolphinResult<String>> {
        unimplemented!()
    }
    fn clear_cache(&self) -> BoxFuture<'_, DolphinResult<()>> {
        unimplemented!()
    }
    fn import_config<'a>(&'a self, _from_path: &'a str) -> BoxFuture<'a, DolphinResult<()>> {
        unimplemented!()
    }
    fn validate<'a>(&'a self, _options: ValidateOptions<'a>) -> BoxFuture<'a, DolphinResult<()>> {
        unimplemented!()
    }
    fn download_and_install<'a>(&'a self, _options: DownloadAndInstallOptions<'a>) -> BoxFuture<'a, DolphinResult<()>> {
        unimplemented!()
    }
    fn add_game_path<'a>(&'a self, _game_dir: &'a str) -> BoxFuture<'a, DolphinResult<()>> {
        unimplemented!()
    }
    fn get_settings(&self) -> BoxFuture<'_, DolphinResult<SyncedDolphinSettings>> {
        unimplemented!()
    }
    fn update_settings(&self, _options: PartialSyncedDolphinSettings) -> BoxFuture<'_, DolphinResult<()>> {
        unimplemented!()
    }
    fn get_dolphin_version(&self) -> BoxFuture<'_, DolphinResult<Option<String>>> {
        unimplemented!()
    }
    fn find_play_key(&self) -> BoxFuture<'_, DolphinResult<String>> {
        Box::pin(async { Ok(self.0.clone()) })
    }
}

#[tokio::test]
async fn golden_user_json_is_what_the_page_sent_byte_for_byte() {
    let g = golden("tools");
    let tmp = TempDir::new("playkey-");
    let key_path = tmp.join(&["user.json"]);
    let installation = KeyOnly(key_path.clone());
    for case in g["playKeys"].as_array().unwrap() {
        let key: serde_json::Value = serde_json::from_str(case["key"].as_str().unwrap()).unwrap();
        write_play_key_file(&installation, &key).await.unwrap();
        assert_eq!(read(&key_path), case["text"].as_str().unwrap());
    }
    delete_play_key_file(&installation).await.unwrap();
    assert!(!exists(&key_path));
    // Nothing to delete: no error.
    delete_play_key_file(&installation).await.unwrap();
}
