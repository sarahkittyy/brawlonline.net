//! utils/download.ts.
//!
//! The TypeScript calls Node's `fetch`. Here the request goes through a [`Transport`]:
//! [`download`] uses `node_fetch::NodeFetch` (ppo-http's undici: Node's fetch, byte for byte, with its
//! error texts); [`download_with`] takes any, which is how the tests run the same answers the
//! TypeScript was given.

use crate::fetch_error::JsError;
use crate::file_exists::file_exists;
use crate::js;
use crate::js_number::JsNumber;
use crate::node_error::NodeError;
use serde::Serialize;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use tokio::io::AsyncWriteExt;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A response's body, read piece by piece (`response.body.getReader().read()`).
pub trait Body: Send {
    /// The next piece; `None` at the end; the error the read throws.
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Vec<u8>>, JsError>>;
}

/// What `fetch` answers, as far as `download` reads it.
pub struct FetchResponse {
    pub status: u16,
    /// `response.statusText`: the words the server sent after the status.
    pub status_text: String,
    /// The headers, names in lowercase.
    pub headers: Vec<(String, String)>,
    /// `response.body`: `None` where fetch has none (a 204, 205 or 304).
    pub body: Option<Box<dyn Body>>,
}

impl FetchResponse {
    /// `response.headers.get(name)` (`name` in lowercase): the values of that name joined with ", ".
    pub fn header(&self, name: &str) -> Option<String> {
        let values: Vec<&str> = self.headers.iter().filter(|(n, _)| n == name).map(|(_, v)| v.as_str()).collect();
        if values.is_empty() {
            None
        } else {
            Some(values.join(", "))
        }
    }

    /// `response.ok`.
    pub fn ok(&self) -> bool {
        (200..=299).contains(&self.status)
    }
}

/// `fetch(url, { headers })`.
pub trait Transport: Sync {
    /// `headers`: the request's own (`Range`), or none. The error is what fetch throws.
    fn fetch<'a>(&'a self, url: &'a str, headers: &'a [(&'static str, String)]) -> BoxFuture<'a, Result<FetchResponse, JsError>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub transferred_bytes: u64,
    /// The file's size as the server gave it, as a whole number of bytes: 0 when it gave none, or no number
    /// of bytes (see `total`).
    #[serde(skip)]
    pub total_bytes: u64,
    /// The original's `totalBytes`: `Number()` of the header (Content-Range's total on a resumed part,
    /// else Content-Length, `0` without one), so NaN for one that is not a number, and a fraction, a
    /// negative number or Infinity as written. Written as `totalBytes`.
    #[serde(rename = "totalBytes")]
    pub total: JsNumber,
}

// (NaN in `total` is not equal to itself; nothing keys on a progress report.)
impl Eq for DownloadProgress {}

pub struct DownloadOptions<'a> {
    pub url: &'a str,
    pub destination_file: &'a Path,
    pub on_progress: Option<&'a mut (dyn FnMut(DownloadProgress) + Send)>,
    pub overwrite: bool,
    pub resume: bool,
}

impl<'a> DownloadOptions<'a> {
    pub fn new(url: &'a str, destination_file: &'a Path) -> Self {
        DownloadOptions { url, destination_file, on_progress: None, overwrite: false, resume: false }
    }
}

/// Downloads `url` to `destination_file`. With `resume`, a `destination_file` left by an earlier,
/// interrupted download is continued with a Range request (or started over when the server answers
/// with the whole file), and a failed download keeps what it received for the next attempt.
pub async fn download(options: DownloadOptions<'_>) -> Result<(), JsError> {
    download_with(&crate::node_fetch::NodeFetch, options).await
}

/// [`download`] through `transport`.
pub async fn download_with(transport: &dyn Transport, mut options: DownloadOptions<'_>) -> Result<(), JsError> {
    // (the TypeScript calls itself again after a 416; this goes round)
    loop {
        let file = options.destination_file;
        if !options.overwrite && !options.resume && file_exists(file).await {
            return Err(JsError::error(format!("Could not download to {}. File already exists!", file.display())));
        }

        // Make sure the folder exists
        if let Some(folder) = file.parent().filter(|folder| !folder.as_os_str().is_empty()) {
            tokio::fs::create_dir_all(folder).await.map_err(|err| NodeError::from_io(&err, "mkdir", folder))?;
        }

        let have = if options.resume { tokio::fs::metadata(file).await.map_or(0, |s| s.len()) } else { 0 };
        match attempt(transport, &mut options, have).await {
            Ok(true) => return Ok(()),
            Ok(false) => continue,
            Err(err) => {
                if !options.resume {
                    let _ = tokio::fs::remove_file(file).await;
                }
                return Err(err);
            }
        }
    }
}

/// `Number(text)` as a count of bytes (0 for what is not a whole number of them).
fn byte_count(text: &str) -> u64 {
    let n = js::string_to_number(text);
    if n.is_finite() && n >= 0.0 {
        n as u64
    } else {
        0
    }
}

/// `/^bytes (\d+)-\d+\/(\d+)$/`: the first and the last number.
fn content_range(text: &str) -> Option<(&str, &str)> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (range, total) = text.strip_prefix("bytes ")?.split_once('/')?;
    let (from, to) = range.split_once('-')?;
    (digits(from) && digits(to) && digits(total)).then_some((from, total))
}

/// One request. `Ok(false)`: start over (a 416).
async fn attempt(transport: &dyn Transport, options: &mut DownloadOptions<'_>, have: u64) -> Result<bool, JsError> {
    let url = options.url;
    let file = options.destination_file;
    let headers = if have > 0 { vec![("Range", format!("bytes={have}-"))] } else { Vec::new() };
    let mut response = transport.fetch(url, &headers).await?;

    // 416: what we have is not a prefix of the file (it is as long or longer). Start over.
    if have > 0 && response.status == 416 {
        drop(response.body.take());
        tokio::fs::remove_file(file).await.map_err(|err| NodeError::from_io(&err, "unlink", file))?;
        return Ok(false);
    }

    if !response.ok() {
        return Err(JsError::error(format!("Failed to download {url}: HTTP {} {}", response.status, response.status_text)));
    }

    let Some(mut body) = response.body.take() else {
        return Err(JsError::error(format!("Failed to download {url}: Response body is empty")));
    };

    // 206 continues at `have` (Content-Range "bytes <have>-<end>/<total>"); anything else is the whole file.
    let content_range_header = response.header("content-range");
    let range = content_range(content_range_header.as_deref().unwrap_or(""));
    let continues = response.status == 206 && range.is_some_and(|(from, _)| js::string_to_number(from) == have as f64);
    if response.status == 206 && !continues {
        let got = content_range_header.as_deref().unwrap_or("null");
        return Err(JsError::error(format!("Failed to download {url}: unexpected range {got}")));
    }

    let mut transferred_bytes = if continues { have } else { 0 };
    let total_text = match range {
        Some((_, total)) if continues => total.to_owned(),
        _ => response.header("content-length").unwrap_or_else(|| "0".to_owned()),
    };
    let total_bytes = byte_count(&total_text);
    let total = JsNumber(js::string_to_number(&total_text));

    let mut open = tokio::fs::OpenOptions::new();
    if continues {
        open.append(true).create(true);
    } else {
        open.write(true).create(true).truncate(true);
    }
    let mut out = open.open(file).await.map_err(|err| NodeError::from_io(&err, "open", file))?;

    let received = async {
        while let Some(value) = body.chunk().await? {
            transferred_bytes += value.len() as u64;
            if let Some(on_progress) = options.on_progress.as_mut() {
                on_progress(DownloadProgress { transferred_bytes, total_bytes, total });
            }
            out.write_all(&value).await.map_err(|err| NodeError::from_io_call(&err, "write"))?;
        }
        Ok::<(), JsError>(())
    }
    .await;
    // Let what was received reach the file before it is kept or deleted.
    let flushed = out.flush().await.map_err(|err| JsError::from(NodeError::from_io_call(&err, "write")));
    drop(out);
    received.and(flushed).map(|()| true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch_error::tests::error_of;
    use crate::test_support::temp_dir;
    use serde_json::{json, Value};
    use std::sync::Mutex;

    /// The answers of the golden file's scenario, in turn, and what was asked.
    struct Scripted<'a> {
        answers: Mutex<std::slice::Iter<'a, Value>>,
        asked: Mutex<Vec<Value>>,
        body: &'a [u8],
    }

    struct Pieces {
        pieces: std::vec::IntoIter<Vec<u8>>,
        fails: Option<JsError>,
    }

    impl Body for Pieces {
        fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
            Box::pin(async move {
                match self.pieces.next() {
                    Some(piece) => Ok(Some(piece)),
                    None => self.fails.take().map_or(Ok(None), Err),
                }
            })
        }
    }

    impl Transport for Scripted<'_> {
        fn fetch<'a>(&'a self, url: &'a str, headers: &'a [(&'static str, String)]) -> BoxFuture<'a, Result<FetchResponse, JsError>> {
            Box::pin(async move {
                let headers: Vec<Value> = headers.iter().map(|(name, value)| json!([name, value])).collect();
                self.asked.lock().unwrap().push(json!({ "url": url, "headers": headers }));
                let answer = self.answers.lock().unwrap().next().expect("an answer for each request");
                if let Some(err) = answer.get("throws") {
                    return Err(error_of(err));
                }
                // The body: slices of the pattern, [from, to] each.
                let body = answer.get("body").filter(|body| !body.is_null()).map(|body| {
                    let slices = body["pieces"].as_array().unwrap().iter();
                    let pieces: Vec<Vec<u8>> = slices.map(|p| self.body[p[0].as_u64().unwrap() as usize..p[1].as_u64().unwrap() as usize].to_vec()).collect();
                    Box::new(Pieces { pieces: pieces.into_iter(), fails: body.get("fails").map(error_of) }) as Box<dyn Body>
                });
                let pairs = answer["headers"].as_array().unwrap().iter();
                Ok(FetchResponse {
                    status: answer["status"].as_u64().unwrap() as u16,
                    status_text: answer["statusText"].as_str().unwrap().to_owned(),
                    headers: pairs.map(|h| (h[0].as_str().unwrap().to_owned(), h[1].as_str().unwrap().to_owned())).collect(),
                    body,
                })
            })
        }
    }

    /// tests/golden/download.json: the TypeScript's `download` with a scripted `fetch` in place of Node's (what it is
    /// asked, what it answers: statuses, headers, bodies in pieces, bodies that fail part way, fetches that throw).
    /// For each scenario: the requests made, how the call ended, every progress report and the file afterwards.
    #[tokio::test]
    async fn golden_download() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/download.json")).unwrap();
        let size = golden["constants"][0]["BODY_SIZE"].as_u64().unwrap() as usize;
        let body: Vec<u8> = (0..size).map(|i| ((i * 7 + (i >> 8)) & 0xff) as u8).collect();
        let scenarios = golden["scenarios"].as_array().unwrap();
        let dir = temp_dir("download");
        for (i, case) in scenarios.iter().enumerate() {
            let name = case["name"].as_str().unwrap();
            let file = dir.join(i.to_string()).join(case["file"].as_str().unwrap());
            let plain = |text: &str| text.replace(&dir.join(i.to_string()).display().to_string(), "<dir>");
            match &case["before"] {
                Value::Null => {}
                before => {
                    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                    let bytes = before.as_u64().map_or(&b"not a body"[..], |n| &body[..n as usize]);
                    std::fs::write(&file, bytes).unwrap();
                }
            }
            let transport = Scripted { answers: Mutex::new(case["answers"].as_array().unwrap().iter()), asked: Mutex::new(Vec::new()), body: &body };
            let mut reports: Vec<Value> = Vec::new();
            let mut on_progress = |p: DownloadProgress| reports.push(json!(p));
            let options = DownloadOptions {
                url: case["url"].as_str().unwrap(),
                destination_file: &file,
                on_progress: Some(&mut on_progress),
                overwrite: case["overwrite"].as_bool().unwrap_or(false),
                resume: case["resume"].as_bool().unwrap_or(false),
            };
            let result = download_with(&transport, options).await;
            let error = match &result {
                Ok(()) => Value::Null,
                Err(err) => json!({ "name": ppo_ipc::IpcError::from(err.clone()).name, "message": plain(err.message()) }),
            };
            // The golden file was made on Windows: a message naming a path in the scenario's folder has
            // Windows' separator in it, which is not this system's answer (UNIX_BUILD.md lists it).
            let windows_answer = cfg!(not(windows)) && case["error"]["message"].as_str().is_some_and(|m| m.contains("<dir>\\"));
            if !windows_answer {
                crate::assert_json_eq!(error, case["error"], "{name}");
            }
            crate::assert_json_eq!(json!(*transport.asked.lock().unwrap()), case["requests"], "{name}");
            crate::assert_json_eq!(json!(reports), case["progress"], "{name}");
            let after = std::fs::read(&file).ok();
            let expected = &case["after"];
            match after {
                None => assert!(expected.is_null(), "{name}: no file"),
                Some(bytes) => {
                    crate::assert_json_eq!(json!(bytes.len()), expected["size"], "{name}");
                    crate::assert_json_eq!(json!(bytes == body), expected["isBody"], "{name}");
                    crate::assert_json_eq!(json!(bytes[..] == body[..bytes.len().min(body.len())]), expected["isBodyStart"], "{name}");
                }
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(scenarios.len() >= 30, "{}", scenarios.len());
    }
}
