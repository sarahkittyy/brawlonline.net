//! Node's `fetch` (undici, as in the launcher's Electron 34 / Node 20.19) for `download` and the ports that
//! make requests: a thin form of `ppo_http::undici::Fetch`, which writes each request as undici writes it
//! (the request line, `host`, `connection`, the caller's headers in their order and case, then `accept: */*`,
//! `accept-language: *`, `sec-fetch-mode: cors`, `user-agent: node`, `accept-encoding`), follows redirects as
//! undici does (or hands a 3xx on, or fails, as `redirect` asks), unpacks gzip, deflate and brotli, and
//! throws its errors with its texts (crates/http/PORT_NOTES.md, proved byte for byte there against Node).
//! Not a file of the TypeScript: what `utils/download.ts` and the others get from the runtime.
//!
//! [`NodeFetch`] is `download`'s [`Transport`] (a GET with the caller's headers); [`NodeFetch::request`]
//! takes the whole `init` (method, body, `redirect`, `cache`, signal) and answers the final `url` and
//! `redirected` too. Both share one connection pool, as every fetch of a Node process shares the global
//! dispatcher's.
//!
//! Checked against that Node with a server on 127.0.0.1 (tests/golden/node_fetch.json): the request heads
//! byte for byte, a status's own words, a body that ends early, a port nothing listens on.

use crate::download::{Body, BoxFuture, FetchResponse, Transport};
use crate::fetch_error::JsError;
use ppo_http::undici::Fetch;
pub use ppo_http::undici::{Body as RequestBody, Cache, HeadersInit, Redirect, RequestInit};
pub use ppo_http::{AbortController, Signal};
use std::sync::OnceLock;

/// The process's one `fetch` (its pool is undici's global dispatcher's).
pub fn global() -> &'static Fetch {
    static FETCH: OnceLock<Fetch> = OnceLock::new();
    FETCH.get_or_init(Fetch::default)
}

/// `fetch` as Node's.
pub struct NodeFetch;

/// What `fetch(url, init)` answers.
pub struct NodeResponse {
    pub status: u16,
    /// `response.statusText`: the words the server sent after the status.
    pub status_text: String,
    /// `response.url`: the last address asked, without its fragment.
    pub url: String,
    /// `response.redirected`.
    pub redirected: bool,
    /// `[...response.headers]`: names in lowercase, sorted, repeats joined with ", " (each `set-cookie` on
    /// its own).
    pub headers: Vec<(String, String)>,
    /// `response.body`: `None` where fetch has none (a 101, 204, 205 or 304, or the answer to a HEAD).
    pub body: Option<Box<dyn Body>>,
}

impl NodeResponse {
    /// `response.headers.get(name)` (`name` in lowercase).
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

    /// The answer as `download`'s transports give it.
    pub fn into_fetch_response(self) -> FetchResponse {
        FetchResponse { status: self.status, status_text: self.status_text, headers: self.headers, body: self.body }
    }
}

struct ResponseBody(ppo_http::undici::Response);

impl Body for ResponseBody {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move { self.0.chunk().await.map_err(JsError::from) })
    }
}

impl NodeFetch {
    /// `fetch(url, init)`: the answer once its head is there, or what fetch throws.
    pub async fn request(&self, url: &str, init: RequestInit) -> Result<NodeResponse, JsError> {
        let response = global().fetch(url, init).await?;
        Ok(NodeResponse {
            status: response.status,
            status_text: response.status_text.clone(),
            url: response.url.clone(),
            redirected: response.redirected,
            headers: response.headers.clone(),
            body: if response.has_body() { Some(Box::new(ResponseBody(response))) } else { None },
        })
    }

    /// `fetch(url, { headers })`, the headers in the caller's order and case.
    pub fn get_with<'a>(&'a self, url: &'a str, headers: Vec<(String, String)>) -> BoxFuture<'a, Result<NodeResponse, JsError>> {
        Box::pin(async move {
            let headers = if headers.is_empty() { HeadersInit::None } else { HeadersInit::List(headers) };
            self.request(url, RequestInit { headers, ..RequestInit::default() }).await
        })
    }
}

impl Transport for NodeFetch {
    fn fetch<'a>(&'a self, url: &'a str, headers: &'a [(&'static str, String)]) -> BoxFuture<'a, Result<FetchResponse, JsError>> {
        Box::pin(async move {
            let headers = headers.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect();
            Ok(self.get_with(url, headers).await?.into_fetch_response())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::{download, DownloadOptions};
    use crate::fetch_error::{fetch_error_message, is_no_answer, Cause, ErrorClass};
    use crate::test_support::temp_dir;
    use serde_json::{json, Value};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    /// A listener on 127.0.0.1, or None where this PC refuses connections to itself (then the test has nothing to run).
    async fn loopback() -> Option<TcpListener> {
        let listener = TcpListener::bind("127.0.0.1:0").await.ok()?;
        let address = listener.local_addr().ok()?;
        let connect = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(address)).await;
        if !matches!(connect, Ok(Ok(_))) {
            eprintln!("node_fetch: SKIPPED, no connection to 127.0.0.1 can be made here");
            return None;
        }
        // (the probe's connection is taken off the queue)
        let _ = listener.accept().await;
        Some(listener)
    }

    /// fetch_error.test.ts, with this module's fetch for Node's.
    #[tokio::test]
    async fn says_why_nodes_fetch_got_no_answer_instead_of_only_fetch_failed() {
        let Some(listener) = loopback().await else {
            return;
        };
        // A port nothing listens on.
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let err = NodeFetch.fetch(&format!("http://127.0.0.1:{port}/"), &[]).await.err().expect("no answer");
        assert!(is_no_answer(&err));
        assert_eq!(fetch_error_message(&err), format!("fetch failed: connect ECONNREFUSED 127.0.0.1:{port}"));
    }

    /// An error as the golden file describes it (its `name` aside).
    fn described(err: &JsError, plain: &dyn Fn(&str) -> String) -> Value {
        let mut out = json!({ "class": if err.class == ErrorClass::TypeError { "TypeError" } else { "Error" }, "message": plain(err.message()) });
        if let Some(code) = &err.code {
            out["code"] = json!(code);
        }
        if let Cause::Object(cause) = &err.cause {
            out["cause"] = described(cause, plain);
        }
        out
    }

    fn without_names(v: &Value) -> Value {
        match v {
            Value::Object(o) => o.iter().filter(|(key, _)| *key != "name").map(|(key, value)| (key.clone(), without_names(value))).collect::<serde_json::Map<_, _>>().into(),
            other => other.clone(),
        }
    }

    /// Answers one request after the other as the scenario says; gives each request's head as it arrived. A
    /// connection that has not come after a minute is given up (this PC holds connections to 127.0.0.1 up at times):
    /// the heads so far are what the test compares.
    async fn serve(listener: &TcpListener, answers: &[Value]) -> Vec<String> {
        let mut asked = Vec::new();
        for answer in answers {
            let Ok(accepted) = tokio::time::timeout(Duration::from_secs(60), listener.accept()).await else {
                break;
            };
            let (mut socket, _) = accepted.unwrap();
            let mut head = Vec::new();
            let mut buffer = [0u8; 4096];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = socket.read(&mut buffer).await.unwrap();
                assert!(n > 0, "the request ended early");
                head.extend_from_slice(&buffer[..n]);
            }
            asked.push(head.iter().map(|b| *b as char).collect());
            let answer = answer.as_str().unwrap();
            let cut = answer.ends_with('!');
            let (top, body) = answer.trim_end_matches('!').split_once('|').unwrap();
            let body: Vec<u8> = match body.strip_prefix("hex:") {
                Some(hex) => (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect(),
                None => body.as_bytes().to_vec(),
            };
            socket.write_all(top.as_bytes()).await.unwrap();
            socket.write_all(&body).await.unwrap();
            if cut {
                tokio::time::sleep(Duration::from_millis(300)).await;
            } else {
                socket.shutdown().await.unwrap();
            }
        }
        asked
    }

    /// tests/golden/node_fetch.json: the TypeScript's `download` with Node's own fetch against a server on 127.0.0.1,
    /// and this one against a server that sends the same bytes: the same request heads byte for byte (the request
    /// line, every header's name, case, value and place), the same end (the error with its causes and codes) and
    /// the same file.
    #[tokio::test]
    async fn golden_node_fetch() {
        let Some(listener) = loopback().await else {
            return;
        };
        let port = listener.local_addr().unwrap().port();
        let spare = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed = spare.local_addr().unwrap().port();
        drop(spare);
        let plain = |text: &str| text.replace(&format!(":{port}"), ":<port>").replace(&format!(":{closed}"), ":<closed>");
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/node_fetch.json")).unwrap();
        let scenarios = golden["scenarios"].as_array().unwrap();
        let dir = temp_dir("node_fetch");
        for (i, case) in scenarios.iter().enumerate() {
            let name = case["name"].as_str().unwrap();
            let file = dir.join(format!("{i}.bin"));
            if let Some(before) = case["before"].as_str() {
                std::fs::write(&file, before).unwrap();
            }
            let to = if case["closed"] == true { closed } else { port };
            let url = format!("http://127.0.0.1:{to}{}", case["path"].as_str().unwrap());
            let options = DownloadOptions { resume: case["resume"] == true, ..DownloadOptions::new(&url, &file) };
            let (result, heads) = tokio::join!(download(options), serve(&listener, case["answers"].as_array().unwrap()));
            let heads: Vec<String> = heads.iter().map(|head| plain(head)).collect();
            crate::assert_json_eq!(json!(heads), case["heads"], "{name}");
            let error = result.err().map_or(Value::Null, |err| described(&err, &plain));
            crate::assert_json_eq!(error, without_names(&case["error"]), "{name}");
            let after = std::fs::read(&file).ok().map(|bytes| bytes.iter().map(|b| *b as char).collect::<String>());
            crate::assert_json_eq!(json!(after), case["after"], "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(scenarios.len() >= 10, "{}", scenarios.len());
    }

    /// What needs no connection: a text that is no URL, and a scheme fetch does not speak (the TypeScript's errors
    /// for both, read from the launcher's Node).
    #[tokio::test]
    async fn refuses_what_is_not_an_http_url() {
        let err = NodeFetch.fetch("not a url", &[]).await.err().unwrap();
        assert_eq!((err.message(), err.class), ("Failed to parse URL from not a url", ErrorClass::TypeError));
        assert_eq!(fetch_error_message(&err), "Failed to parse URL from not a url: Invalid URL (ERR_INVALID_URL)");
        let err = NodeFetch.fetch("ftp://127.0.0.1/file", &[]).await.err().unwrap();
        assert!(is_no_answer(&err));
        assert_eq!(fetch_error_message(&err), "fetch failed: unknown scheme");
    }

    /// `request`: a redirect followed gives the last address and `redirected`; `redirect: "manual"` hands the 3xx
    /// on with its `location`; `redirect: "error"` throws undici's `unexpected redirect`; a HEAD, its method as
    /// given (crates/http's golden files prove the bytes of each).
    #[tokio::test]
    async fn request_follows_hands_on_or_refuses_a_redirect() {
        let Some(listener) = loopback().await else {
            return;
        };
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let moved = "HTTP/1.1 302 Found\r\nlocation: /new?y=2#f\r\ncontent-length: 0\r\nconnection: close\r\n\r\n|";
        let fine = "HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\n|hello";

        let (old, old_fragment, head_url) = (format!("{base}/old"), format!("{base}/old#x"), format!("{base}/h"));
        let (answers_followed, answer_moved, answer_fine) = ([json!(moved), json!(fine)], [json!(moved)], [json!(fine)]);
        let (response, heads) = tokio::join!(NodeFetch.request(&old_fragment, RequestInit::default()), serve(&listener, &answers_followed));
        let mut response = response.unwrap();
        assert_eq!((response.status, response.url.as_str(), response.redirected), (200, format!("{base}/new?y=2").as_str(), true));
        assert_eq!(response.body.as_mut().unwrap().chunk().await.unwrap(), Some(b"hello".to_vec()));
        assert!(heads[1].starts_with("GET /new?y=2 HTTP/1.1\r\nhost: "), "{}", heads[1]);

        let init = RequestInit { redirect: Redirect::Manual, ..RequestInit::default() };
        let (response, _) = tokio::join!(NodeFetch.request(&old, init), serve(&listener, &answer_moved));
        let response = response.unwrap();
        assert_eq!((response.status, response.header("location").as_deref(), response.redirected), (302, Some("/new?y=2#f"), false));
        assert_eq!(response.url, format!("{base}/old"));

        let init = RequestInit { redirect: Redirect::Error, ..RequestInit::default() };
        let (err, _) = tokio::join!(NodeFetch.request(&old, init), serve(&listener, &answer_moved));
        let err = err.err().unwrap();
        assert!(is_no_answer(&err));
        assert_eq!(fetch_error_message(&err), "fetch failed: unexpected redirect");

        let init = RequestInit { method: Some("HEAD".into()), headers: HeadersInit::List(vec![("User-Agent".into(), "x".into())]), ..RequestInit::default() };
        let (response, heads) = tokio::join!(NodeFetch.request(&head_url, init), serve(&listener, &answer_fine));
        assert!(response.unwrap().body.is_none());
        assert_eq!(
            heads[0],
            format!("HEAD /h HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\nconnection: close\r\nUser-Agent: x\r\naccept: */*\r\naccept-language: *\r\nsec-fetch-mode: cors\r\naccept-encoding: gzip, deflate\r\n\r\n")
        );
    }
}
