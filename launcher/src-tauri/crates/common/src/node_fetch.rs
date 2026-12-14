//! Node's `fetch` (undici, as in the launcher's Electron 34 / Node 20.19) for `download`: the
//! request headers it adds, its redirects, and its errors as [`JsError`]s with its texts. Not a
//! file of the TypeScript: what `utils/download.ts` gets from the runtime.
//!
//! From undici's source in that Electron (read out of the binary): every request has
//! `accept: */*`, `accept-language: *`, `sec-fetch-mode: cors`, `user-agent: node` and
//! `accept-encoding: gzip, deflate` (`br, gzip, deflate` over https; `identity` when the request
//! has a `Range`); HTTP/1.1 with `connection: keep-alive`; up to 20 redirects; no body for a 101,
//! 204, 205 or 304; gzip, deflate and brotli bodies are unpacked. No answer at all is
//! `TypeError: fetch failed` with the reason as its `cause`.
//!
//! Checked against that Node with a server on 127.0.0.1 (tests/golden/node_fetch.json): the
//! requests, a status's own words, a body that ends early, a port nothing listens on. A failed
//! name lookup's text was read from it too. Not checked: errors of TLS (a certificate Node would
//! refuse has OpenSSL's text and code there, rustls's text here) and names with several addresses.

use crate::download::{Body, BoxFuture, FetchResponse, Transport};
use crate::fetch_error::JsError;
use crate::node_error;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use std::error::Error as _;
use std::net::IpAddr;
use std::sync::OnceLock;
use std::time::Duration;

/// undici's connect timeout.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let mut headers = HeaderMap::new();
        headers.insert("connection", HeaderValue::from_static("keep-alive"));
        headers.insert("accept", HeaderValue::from_static("*/*"));
        headers.insert("accept-language", HeaderValue::from_static("*"));
        headers.insert("sec-fetch-mode", HeaderValue::from_static("cors"));
        headers.insert("user-agent", HeaderValue::from_static("node"));
        reqwest::Client::builder()
            .http1_only()
            .redirect(reqwest::redirect::Policy::limited(20))
            // (reqwest would name the page a redirect came from; Node's fetch does not)
            .referer(false)
            .connect_timeout(CONNECT_TIMEOUT)
            .default_headers(headers)
            .build()
            .expect("the HTTP client")
    })
}

/// `fetch` as Node's.
pub struct NodeFetch;

struct ResponseBody(reqwest::Response);

impl Body for ResponseBody {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move {
            match self.0.chunk().await {
                Ok(piece) => Ok(piece.map(|piece| piece.to_vec())),
                Err(err) => Err(terminated(&err)),
            }
        })
    }
}

/// The io error under a reqwest error, if one is.
fn io_error(err: &reqwest::Error) -> Option<&std::io::Error> {
    let mut source = err.source();
    while let Some(err) = source {
        if let Some(io) = err.downcast_ref::<std::io::Error>() {
            return Some(io);
        }
        source = err.source();
    }
    None
}

/// The last error's text under a reqwest error.
fn innermost(err: &reqwest::Error) -> String {
    let mut text = err.to_string();
    let mut source = err.source();
    while let Some(err) = source {
        text = err.to_string();
        source = err.source();
    }
    text
}

/// What reading a body throws when the connection ends early: `TypeError: terminated`, its cause undici's: the
/// socket's error (`read ECONNRESET`), a body shorter than its `content-length`, or the other side closing.
fn terminated(err: &reqwest::Error) -> JsError {
    let code = io_error(err).map(node_error::code_of).filter(|code| !matches!(*code, "" | "UNKNOWN" | "EOF"));
    let cause = if let Some(code) = code {
        JsError::error(format!("read {code}")).with_code(code)
    } else if innermost(err).contains("before message length reached") {
        JsError::error("Response body length does not match content-length header").with_code("UND_ERR_RES_CONTENT_LENGTH_MISMATCH")
    } else {
        JsError::error("other side closed").with_code("UND_ERR_SOCKET")
    };
    JsError::type_error("terminated").with_cause(cause)
}

/// Whether the name lookup is what failed.
fn is_lookup(err: &reqwest::Error) -> bool {
    let mut source = err.source();
    while let Some(err) = source {
        if err.to_string().contains("dns error") || err.to_string().contains("failed to lookup address") {
            return true;
        }
        source = err.source();
    }
    false
}

/// `TypeError: fetch failed` for a request that got no answer, with the cause Node gives:
/// `getaddrinfo ENOTFOUND <host>`; `connect ECONNREFUSED <address>:<port>` (one error for each
/// address of the name when it has several); `Connect Timeout Error`; else the error's own text.
async fn fetch_failed(err: &reqwest::Error, url: &reqwest::Url) -> JsError {
    let host = url.host_str().unwrap_or("");
    let port = url.port_or_known_default().unwrap_or(80);
    let cause = if err.is_connect() && is_lookup(err) {
        JsError::error(format!("getaddrinfo ENOTFOUND {host}")).with_code("ENOTFOUND")
    } else if err.is_connect() && err.is_timeout() {
        JsError::error("Connect Timeout Error").with_code("UND_ERR_CONNECT_TIMEOUT")
    } else if let Some(code) = io_error(err).filter(|_| err.is_connect()).map(node_error::code_of) {
        let literal = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>().ok();
        let addresses: Vec<IpAddr> = match literal {
            Some(address) => vec![address],
            None => tokio::net::lookup_host((host, port)).await.map(|found| found.map(|a| a.ip()).collect()).unwrap_or_default(),
        };
        let one = |address: &IpAddr| JsError::error(format!("connect {code} {address}:{port}")).with_code(code);
        match addresses.as_slice() {
            [] => JsError::error(format!("connect {code} {host}:{port}")).with_code(code),
            [address] => one(address),
            several => JsError::aggregate(several.iter().map(one).collect()).with_code(code),
        }
    } else {
        JsError::error(innermost(err))
    };
    JsError::fetch_failed(cause)
}

impl Transport for NodeFetch {
    fn fetch<'a>(&'a self, url: &'a str, headers: &'a [(&'static str, String)]) -> BoxFuture<'a, Result<FetchResponse, JsError>> {
        Box::pin(async move {
            let Ok(parsed) = reqwest::Url::parse(url) else {
                let cause = JsError::type_error("Invalid URL").with_code("ERR_INVALID_URL");
                return Err(JsError::type_error(format!("Failed to parse URL from {url}")).with_cause(cause));
            };
            if !matches!(parsed.scheme(), "http" | "https") {
                return Err(JsError::fetch_failed(JsError::error("unknown scheme")));
            }
            let mut request = client().get(parsed.clone());
            let mut ranged = false;
            for (name, value) in headers {
                let name = HeaderName::from_bytes(name.to_ascii_lowercase().as_bytes()).map_err(|_| JsError::type_error(format!("Header name must be a valid HTTP token [\"{name}\"]")))?;
                let value = HeaderValue::from_str(value).map_err(|_| JsError::type_error(format!("Invalid value \"{value}\" for header \"{name}\"")))?;
                ranged |= name == "range";
                request = request.header(name, value);
            }
            let encodings = match (ranged, parsed.scheme()) {
                (true, _) => "identity",
                (false, "https") => "br, gzip, deflate",
                (false, _) => "gzip, deflate",
            };
            let sent = request.header("accept-encoding", encodings).send().await;
            let response = match sent {
                Ok(response) => response,
                Err(err) => return Err(fetch_failed(&err, &parsed).await),
            };
            let status = response.status();
            // The words the server sent; hyper keeps them only when they are not the usual ones.
            let status_text = match response.extensions().get::<hyper::ext::ReasonPhrase>() {
                Some(reason) => String::from_utf8_lossy(reason.as_bytes()).into_owned(),
                None => status.canonical_reason().unwrap_or("").to_owned(),
            };
            let headers = response.headers().iter().map(|(name, value)| (name.as_str().to_owned(), String::from_utf8_lossy(value.as_bytes()).into_owned())).collect();
            let no_body = matches!(status.as_u16(), 101 | 204 | 205 | 304);
            Ok(FetchResponse {
                status: status.as_u16(),
                status_text,
                headers,
                body: if no_body { None } else { Some(Box::new(ResponseBody(response))) },
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::{download, DownloadOptions};
    use crate::fetch_error::{fetch_error_message, is_no_answer, Cause, ErrorClass};
    use serde_json::{json, Value};
    use crate::test_support::temp_dir;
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

    /// Answers one request after the other as the scenario says; gives each request's lines (lowercase, headers sorted).
    async fn serve(listener: &TcpListener, answers: &[Value]) -> Vec<Vec<String>> {
        let mut asked = Vec::new();
        for answer in answers {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            let mut buffer = [0u8; 4096];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = socket.read(&mut buffer).await.unwrap();
                assert!(n > 0, "the request ended early");
                head.extend_from_slice(&buffer[..n]);
            }
            let text = String::from_utf8(head).unwrap();
            let mut lines: Vec<String> = text.trim_end().split("\r\n").map(str::to_ascii_lowercase).collect();
            lines[1..].sort();
            asked.push(lines);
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
    /// and this one against a server that sends the same bytes: the same requests (the request line and every
    /// header), the same end (the error with its causes and codes) and the same file.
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
            let (result, asked) = tokio::join!(download(options), serve(&listener, case["answers"].as_array().unwrap()));
            let asked: Vec<Vec<String>> = asked.iter().map(|lines| lines.iter().map(|line| plain(line)).collect()).collect();
            assert_eq!(json!(asked), case["asked"], "{name}");
            let error = result.err().map_or(Value::Null, |err| described(&err, &plain));
            assert_eq!(error, without_names(&case["error"]), "{name}");
            let after = std::fs::read(&file).ok().map(|bytes| bytes.iter().map(|b| *b as char).collect::<String>());
            assert_eq!(json!(after), case["after"], "{name}");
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
}
