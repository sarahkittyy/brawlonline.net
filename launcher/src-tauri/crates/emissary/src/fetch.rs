//! `fetch` as the add-on uses it (its [`Fetch`] type): a GET or a HEAD, its own headers, a manual
//! redirect, a signal; the answer's status, headers, final URL and body. [`NodeLikeFetch`] is the
//! launcher's (Node's fetch: `ppo_common::node_fetch`, byte for byte, with its error texts); tests and `PPO_EMISSARY_RELEASES` ([`local_releases_fetch`]) give their own.

use ppo_common::fs_stat::PathStat as _;
use std::sync::Arc;

use futures::future::BoxFuture;
use ppo_common::download::Body;
use ppo_common::fetch_error::JsError;
use ppo_common::node_fetch::{HeadersInit, NodeFetch, Redirect, RequestInit};

use crate::abort::AbortSignal;

/// `init` of a fetch call.
#[derive(Clone, Default)]
pub struct FetchInit {
    /// "HEAD", or `None` for a GET.
    pub method: Option<&'static str>,
    /// `redirect: "manual"`.
    pub redirect_manual: bool,
    pub headers: Vec<(&'static str, String)>,
    pub signal: Option<AbortSignal>,
}

/// A `Response`, as far as the add-on reads it.
pub struct Response {
    pub status: u16,
    /// `res.url`: where the answer came from (after redirects).
    pub url: String,
    /// Names in lowercase.
    pub headers: Vec<(String, String)>,
    /// `res.body`, `None` when there is none.
    pub body: Option<Box<dyn Body>>,
}

impl Response {
    pub fn ok(&self) -> bool {
        (200..=299).contains(&self.status)
    }

    /// `res.headers.get(name)`.
    pub fn header(&self, name: &str) -> Option<String> {
        let values: Vec<&str> = self.headers.iter().filter(|(n, _)| n == name).map(|(_, v)| v.as_str()).collect();
        (!values.is_empty()).then(|| values.join(", "))
    }

    /// A plain answer (tests, the local release folder).
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Response { status, url: String::new(), headers: Vec::new(), body: Some(Box::new(BytesBody(Some(body.into())))) }
    }

    /// `await res.arrayBuffer()`.
    pub async fn bytes(&mut self) -> Result<Vec<u8>, JsError> {
        let mut out = Vec::new();
        if let Some(body) = self.body.as_mut() {
            while let Some(piece) = body.chunk().await? {
                out.extend(piece);
            }
        }
        Ok(out)
    }

    /// `await res.text()`: UTF-8 with a leading byte order mark left out, a bad byte U+FFFD.
    pub async fn text(&mut self) -> Result<String, JsError> {
        let bytes = self.bytes().await?;
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }
}

/// A body held whole.
pub struct BytesBody(pub Option<Vec<u8>>);

impl Body for BytesBody {
    fn chunk(&mut self) -> ppo_common::download::BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        let piece = self.0.take().filter(|p| !p.is_empty());
        Box::pin(async move { Ok(piece) })
    }
}

/// The add-on's `Fetch`.
pub trait Fetch: Send + Sync {
    fn fetch(&self, url: String, init: FetchInit) -> BoxFuture<'static, Result<Response, JsError>>;
}

/// What a fetch whose signal is aborted throws (a DOMException).
fn aborted_error() -> JsError {
    JsError::error("This operation was aborted").with_code("ABORT_ERR")
}

/// A body read that stops with the signal.
struct AbortableBody {
    inner: Box<dyn Body>,
    signal: Option<AbortSignal>,
}

impl Body for AbortableBody {
    fn chunk(&mut self) -> ppo_common::download::BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move {
            let Some(signal) = self.signal.clone() else {
                return self.inner.chunk().await;
            };
            if signal.aborted() {
                return Err(aborted_error());
            }
            tokio::select! {
                piece = self.inner.chunk() => piece,
                _ = signal.wait() => Err(aborted_error()),
            }
        })
    }
}

/// The launcher's fetch: Node's (`ppo_common::node_fetch`, ppo-http's undici: the request written as Node's
/// fetch writes it, `redirect: "manual"` handing the 3xx on).
pub struct NodeLikeFetch;

impl Fetch for NodeLikeFetch {
    fn fetch(&self, url: String, init: FetchInit) -> BoxFuture<'static, Result<Response, JsError>> {
        Box::pin(async move {
            if init.signal.as_ref().is_some_and(AbortSignal::aborted) {
                return Err(aborted_error());
            }
            let request = async {
                let request_init = RequestInit {
                    method: init.method.map(str::to_owned),
                    headers: HeadersInit::List(init.headers.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect()),
                    redirect: if init.redirect_manual { Redirect::Manual } else { Redirect::Follow },
                    ..RequestInit::default()
                };
                let answer = NodeFetch.request(&url, request_init).await?;
                Ok(Response { status: answer.status, url: answer.url, headers: answer.headers, body: answer.body })
            };
            let answer: Result<Response, JsError> = match init.signal.clone() {
                Some(signal) => tokio::select! {
                    answer = request => answer,
                    _ = signal.wait() => Err(aborted_error()),
                },
                None => request.await,
            };
            let mut answer = answer?;
            if let Some(body) = answer.body.take() {
                answer.body = Some(Box::new(AbortableBody { inner: body, signal: init.signal.clone() }));
            }
            Ok(answer)
        })
    }
}

/// A file's body, read 64 KB at a time (`Readable.toWeb(fs.createReadStream(file))`).
struct FileBody(Option<tokio::fs::File>);

impl Body for FileBody {
    fn chunk(&mut self) -> ppo_common::download::BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move {
            use tokio::io::AsyncReadExt;
            let Some(file) = self.0.as_mut() else { return Ok(None) };
            let mut buffer = vec![0u8; 64 * 1024];
            let n = file.read(&mut buffer).await.map_err(|e| JsError::error(e.to_string()))?;
            if n == 0 {
                self.0 = None;
                return Ok(None);
            }
            buffer.truncate(n);
            Ok(Some(buffer))
        })
    }
}

/// `localReleasesFetch(dir)`: a release feed from a folder, for testing (`PPO_EMISSARY_RELEASES`):
/// `<dir>/<tag>/` holds a release's assets (`EmissaryRecomp-<tag>-Windows.zip`, `manifest.json`).
/// Answers GitHub's API (`/releases/latest`: the highest tag; `/releases/tags/<tag>`) and its
/// download URLs, so the add-on installs and updates from it exactly as from GitHub.
pub fn local_releases_fetch(dir: &str) -> Arc<dyn Fetch> {
    Arc::new(LocalReleases(dir.to_owned()))
}

struct LocalReleases(String);

async fn release_of(dir: &str, tag: &str) -> serde_json::Value {
    use ppo_common::node_path::join;
    let mut names = Vec::new();
    if let Ok(mut entries) = tokio::fs::read_dir(join(&[dir, tag])).await {
        while let Ok(Some(e)) = entries.next_entry().await {
            names.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    ppo_common::node_fs::sort_as_readdir(&mut names, |n| n);
    let mut assets = Vec::new();
    for name in names {
        if let Ok(stat) = ppo_common::fs_stat::metadata_async(join(&[dir, tag, &name])).await {
            if stat.is_file() {
                assets.push(serde_json::json!({
                    "name": name,
                    "size": stat.len(),
                    "browser_download_url": format!("{}{tag}/{name}", crate::emissary::DOWNLOAD_PREFIX),
                }));
            }
        }
    }
    serde_json::json!({ "tag_name": tag, "assets": assets })
}

impl Fetch for LocalReleases {
    fn fetch(&self, url: String, _init: FetchInit) -> BoxFuture<'static, Result<Response, JsError>> {
        let dir = self.0.clone();
        Box::pin(async move {
            use crate::emissary::{compare_tags, decode_uri_component, is_tag, DOWNLOAD_PREFIX, EMISSARY_API};
            use ppo_common::node_path::{basename, join};
            let latest = format!("{EMISSARY_API}/latest");
            let tags = format!("{EMISSARY_API}/tags/");
            if url == latest || url.starts_with(&tags) {
                let mut tag = if url.starts_with(&tags) {
                    // (decodeURIComponent throws on a bad escape: the fetch rejects.)
                    Some(decode_uri_component(&url[tags.len()..]).map_err(JsError::error)?).filter(|t| !t.is_empty())
                } else {
                    None
                };
                if tag.is_none() {
                    let mut dirs = Vec::new();
                    if let Ok(mut entries) = tokio::fs::read_dir(&dir).await {
                        while let Ok(Some(e)) = entries.next_entry().await {
                            if e.file_type().await.is_ok_and(|t| t.is_dir()) {
                                dirs.push(e.file_name().to_string_lossy().into_owned());
                            }
                        }
                    }
                    ppo_common::node_fs::sort_as_readdir(&mut dirs, |n| n);
                    ppo_common::js::sort_by_number(&mut dirs, |a, b| compare_tags(a, b));
                    tag = dirs.pop();
                }
                let Some(tag) = tag.filter(|t| is_tag(t, 40) && std::path::Path::new(&join(&[&dir, t])).fs_exists()) else {
                    return Ok(Response::new(404, Vec::new()));
                };
                let body = serde_json::to_vec(&release_of(&dir, &tag).await).unwrap();
                return Ok(Response::new(200, body));
            }
            if let Some(rest) = url.strip_prefix(DOWNLOAD_PREFIX) {
                let mut parts = rest.split('/');
                let (tag, name) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
                let file = join(&[&dir, &basename(tag), &basename(name)]);
                if !std::path::Path::new(&file).fs_exists() {
                    return Ok(Response::new(404, Vec::new()));
                }
                let opened = tokio::fs::File::open(&file).await.map_err(|e| JsError::error(e.to_string()))?;
                return Ok(Response { status: 200, url, headers: Vec::new(), body: Some(Box::new(FileBody(Some(opened)))) });
            }
            Ok(Response::new(404, Vec::new()))
        })
    }
}
