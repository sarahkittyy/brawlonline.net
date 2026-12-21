//! The skin catalog's calls (ppo-skins `sync::CatalogServer`) over the accounts client with the
//! signed-in player's session, and the sync's start (docs/design/skins-sync.md).

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_accounts::client::{AccountsHttpClient, Thrown};
use ppo_skins::sync::{CatalogItem, CatalogPage, CatalogServer, ServerError, SkinRequest};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::Arc;

/// The signed-in player's session token, if any.
pub type TokenFn = Arc<dyn Fn() -> BoxFuture<'static, Option<String>> + Send + Sync>;

pub struct AccountsCatalog {
    pub client: AccountsHttpClient,
    pub token: TokenFn,
}

fn server_error(e: Thrown) -> ServerError {
    match e.status() {
        Some(401) => ServerError::SignedOut,
        Some(404) => ServerError::Unknown,
        Some(410) => ServerError::Removed,
        Some(400) | Some(409) | Some(403) => ServerError::Refused(e.message().to_owned()),
        _ => ServerError::Other(e.message().to_owned()),
    }
}

fn parse<T: DeserializeOwned>(v: Option<Value>) -> Result<T, ServerError> {
    serde_json::from_value(v.unwrap_or(Value::Null)).map_err(|e| ServerError::Other(format!("an answer of another shape: {e}")))
}

impl AccountsCatalog {
    async fn token(&self) -> Result<String, ServerError> {
        (self.token)().await.ok_or(ServerError::SignedOut)
    }
}

impl CatalogServer for AccountsCatalog {
    fn list(&self, build: &str, fighter: Option<u8>, page: u32) -> BoxFuture<'_, Result<CatalogPage, ServerError>> {
        let build = build.to_owned();
        async move {
            let t = self.token().await?;
            parse(self.client.skin_catalog(&t, &build, fighter, page).await.map_err(server_error)?.0)
        }
        .boxed()
    }
    fn file(&self, sha256: &str) -> BoxFuture<'_, Result<Vec<u8>, ServerError>> {
        let sha256 = sha256.to_owned();
        async move {
            let t = self.token().await?;
            self.client.skin_file(&t, &sha256).await.map_err(server_error)
        }
        .boxed()
    }
    fn request(&self, url: &str, fighter: Option<u8>) -> BoxFuture<'_, Result<i64, ServerError>> {
        let url = url.to_owned();
        async move {
            let t = self.token().await?;
            let v: Value = parse(self.client.request_skin(&t, &url, fighter).await.map_err(server_error)?.0)?;
            v.get("id").and_then(Value::as_i64).ok_or_else(|| ServerError::Other("no request id".into()))
        }
        .boxed()
    }
    fn say_in_use(&self, build: &str, ids: &[u32]) -> BoxFuture<'_, Result<(), ServerError>> {
        let (build, ids) = (build.to_owned(), ids.to_vec());
        async move {
            let t = self.token().await?;
            self.client.say_skins_in_use(&t, &build, &ids).await.map_err(server_error)?;
            Ok(())
        }
        .boxed()
    }
    fn in_use(&self, build: &str) -> BoxFuture<'_, Result<Vec<(u32, u32)>, ServerError>> {
        let build = build.to_owned();
        async move {
            let t = self.token().await?;
            #[derive(serde::Deserialize)]
            struct Entry {
                id: u32,
                players: u32,
            }
            #[derive(serde::Deserialize)]
            struct Answer {
                items: Vec<Entry>,
            }
            let a: Answer = parse(self.client.skins_in_use(&t, &build).await.map_err(server_error)?.0)?;
            Ok(a.items.into_iter().map(|e| (e.id, e.players)).collect())
        }
        .boxed()
    }
    fn upload_file(&self, sha256: &str, kind: &str, bytes: Vec<u8>) -> BoxFuture<'_, Result<(), ServerError>> {
        let (sha256, kind) = (sha256.to_owned(), kind.to_owned());
        async move {
            let t = self.token().await?;
            self.client.upload_skin_file(&t, &sha256, &kind, bytes).await.map_err(server_error)
        }
        .boxed()
    }
    fn publish(&self, manifest: Value, request_id: Option<i64>) -> BoxFuture<'_, Result<CatalogItem, ServerError>> {
        async move {
            let t = self.token().await?;
            parse(self.client.publish_skin(&t, &manifest, request_id).await.map_err(server_error)?.0)
        }
        .boxed()
    }
    fn remove(&self, id: u32, reason: &str) -> BoxFuture<'_, Result<CatalogItem, ServerError>> {
        let reason = reason.to_owned();
        async move {
            let t = self.token().await?;
            parse(self.client.remove_catalog_skin(&t, i64::from(id), &reason).await.map_err(server_error)?.0)
        }
        .boxed()
    }
    fn restore(&self, id: u32) -> BoxFuture<'_, Result<CatalogItem, ServerError>> {
        async move {
            let t = self.token().await?;
            parse(self.client.restore_catalog_skin(&t, i64::from(id)).await.map_err(server_error)?.0)
        }
        .boxed()
    }
    fn requests(&self, status: &str) -> BoxFuture<'_, Result<Vec<SkinRequest>, ServerError>> {
        let status = status.to_owned();
        async move {
            let t = self.token().await?;
            parse(self.client.skin_requests(&t, &status).await.map_err(server_error)?.0)
        }
        .boxed()
    }
    fn reject(&self, id: i64) -> BoxFuture<'_, Result<(), ServerError>> {
        async move {
            let t = self.token().await?;
            self.client.reject_skin_request(&t, id).await.map_err(server_error)
        }
        .boxed()
    }
}
