//! `fetch` as emissary.ts uses it (its `Fetch` type): a GET or a HEAD, its own headers, a manual
//! redirect, a signal; the answer's status, headers, final URL and body. [`NodeLikeFetch`] is the
//! launcher's (Node's fetch: `ppo_common::node_fetch` for the GETs, with its headers and error
//! texts); tests and `PPO_EMISSARY_RELEASES` ([`local_releases_fetch`]) give their own.

use std::sync::{Arc, OnceLock};

use futures::future::BoxFuture;
use ppo_common::download::{Body, Transport};
use ppo_common::fetch_error::JsError;
use ppo_common::node_fetch::NodeFetch;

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

/// A `Response`, as far as emissary.ts reads it.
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

/// emissary.ts' `Fetch`.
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

/// The launcher's fetch: Node's (`ppo_common::node_fetch`) for a GET; a HEAD with a manual
/// redirect (the latest-release page) through a client of its own with Node's request headers.
pub struct NodeLikeFetch;

fn manual_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let mut headers = reqwest::header::HeaderMap::new();
        for (name, value) in [("connection", "keep-alive"), ("accept", "*/*"), ("accept-language", "*"), ("sec-fetch-mode", "cors"), ("user-agent", "node")] {
            headers.insert(name, reqwest::header::HeaderValue::from_static(value));
        }
        reqwest::Client::builder()
            .http1_only()
            .redirect(reqwest::redirect::Policy::none())
            .referer(false)
            .connect_timeout(std::time::Duration::from_secs(10))
            .default_headers(headers)
            .build()
            .expect("the HTTP client")
    })
}

impl Fetch for NodeLikeFetch {
    fn fetch(&self, url: String, init: FetchInit) -> BoxFuture<'static, Result<Response, JsError>> {
        Box::pin(async move {
            if init.signal.as_ref().is_some_and(AbortSignal::aborted) {
                return Err(aborted_error());
            }
            let request = async {
                if init.method.is_none() && !init.redirect_manual {
                    let answer = NodeFetch.fetch(&url, &init.headers).await?;
                    return Ok(Response { status: answer.status, url: url.clone(), headers: answer.headers, body: answer.body });
                }
                let mut request = manual_client().request(reqwest::Method::from_bytes(init.method.unwrap_or("GET").as_bytes()).unwrap(), &url);
                for (name, value) in &init.headers {
                    request = request.header(name.to_ascii_lowercase(), value);
                }
                let encoding = if url.starts_with("https:") { "br, gzip, deflate" } else { "gzip, deflate" };
                let response = request.header("accept-encoding", encoding).send().await.map_err(|err| {
                    // (Node's own texts for a request without an answer are node_fetch's; this one says reqwest's.)
                    let mut text = err.to_string();
                    let mut source = std::error::Error::source(&err);
                    while let Some(s) = source {
                        text = s.to_string();
                        source = s.source();
                    }
                    JsError::fetch_failed(JsError::error(text))
                })?;
                let headers = response.headers().iter().map(|(n, v)| (n.as_str().to_owned(), String::from_utf8_lossy(v.as_bytes()).into_owned())).collect();
                let status = response.status().as_u16();
                let final_url = response.url().to_string();
                let bytes = response.bytes().await.map(|b| b.to_vec()).unwrap_or_default();
                Ok(Response { status, url: final_url, headers, body: Some(Box::new(BytesBody(Some(bytes)))) })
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
        if let Ok(stat) = tokio::fs::metadata(join(&[dir, tag, &name])).await {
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
                let Some(tag) = tag.filter(|t| is_tag(t, 40) && std::path::Path::new(&join(&[&dir, t])).exists()) else {
                    return Ok(Response::new(404, Vec::new()));
                };
                let body = serde_json::to_vec(&release_of(&dir, &tag).await).unwrap();
                return Ok(Response::new(200, body));
            }
            if let Some(rest) = url.strip_prefix(DOWNLOAD_PREFIX) {
                let mut parts = rest.split('/');
                let (tag, name) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
                let file = join(&[&dir, &basename(tag), &basename(name)]);
                if !std::path::Path::new(&file).exists() {
                    return Ok(Response::new(404, Vec::new()));
                }
                let opened = tokio::fs::File::open(&file).await.map_err(|e| JsError::error(e.to_string()))?;
                return Ok(Response { status: 200, url, headers: Vec::new(), body: Some(Box::new(FileBody(Some(opened)))) });
            }
            Ok(Response::new(404, Vec::new()))
        })
    }
}
