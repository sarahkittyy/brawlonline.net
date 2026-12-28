//! electron-updater's and builder-util-runtime's rules that need no network: the staging id
//! (builder-util-runtime's `UUID`), the feed's file name and URLs (`util.js`, `Provider.js`), the
//! files of a feed (`resolveFiles`, `findFile`), the texts of errors (`createHttpError`,
//! `safeStringifyJson`), the notification and the progress events (`ProgressCallbackTransform`).

use super::js_value::{json_stringify, JsObject, JsValue};
use ppo_common::js;
use sha1::{Digest, Sha1};
use sha2::Sha256;
use url::Url;

// --- UUID --------------------------------------------------------------------------------------

/// `UUID.check(text)` is truthy: the text, lower-cased, is a UUID.
pub fn uuid_check(text: &str) -> bool {
    let lower = text.to_lowercase();
    let b = lower.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { *c == b'-' } else { c.is_ascii_digit() || (b'a'..=b'f').contains(c) })
}

/// `UUID.parse(text)`: two characters a byte, lower-case hex only (any other pair is 0).
pub fn uuid_parse(text: &str) -> [u8; 16] {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut out = [0u8; 16];
    let mut j = 0;
    let hex = |u: Option<&u16>| u.and_then(|u| char::from_u32(*u as u32)).filter(|c| c.is_ascii_digit() || ('a'..='f').contains(c)).and_then(|c| c.to_digit(16));
    for (i, byte) in out.iter_mut().enumerate() {
        let (a, b) = (hex(units.get(j)), hex(units.get(j + 1)));
        j += 2;
        *byte = match (a, b) {
            (Some(a), Some(b)) => (a * 16 + b) as u8,
            _ => 0,
        };
        if matches!(i, 3 | 5 | 7 | 9) {
            j += 1;
        }
    }
    out
}

/// `UUID.OID`.
const OID: [u8; 16] = [0x6b, 0xa7, 0xb8, 0x12, 0x9d, 0xad, 0x11, 0xd1, 0x80, 0xb4, 0x00, 0xc0, 0x4f, 0xd4, 0x30, 0xc8];

/// `UUID.v5(name, UUID.OID)` as text.
pub fn uuid_v5(name: &[u8]) -> String {
    let mut hash = Sha1::new();
    hash.update(OID);
    hash.update(name);
    let mut b: Vec<u8> = hash.finalize().to_vec();
    b[6] = (b[6] & 0x0f) | 0x50;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: Vec<String> = b[..16].iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", h[0..4].concat(), h[4..6].concat(), h[6..8].concat(), h[8..10].concat(), h[10..16].concat())
}

/// The id's share of the users, `UUID.parse(id).readUInt32BE(12) / 0xffffffff`.
pub fn staging_share(id: &str) -> f64 {
    let b = uuid_parse(id);
    u32::from_be_bytes([b[12], b[13], b[14], b[15]]) as f64 / 4294967295.0
}

/// `parseInt(value, 10)` (NaN as None).
pub fn parse_int(value: &JsValue) -> Option<f64> {
    let text = value.to_js_string();
    let t = js::trim_start(&text);
    let (sign, digits) = match t.as_bytes().first() {
        Some(b'-') => (-1.0, &t[1..]),
        Some(b'+') => (1.0, &t[1..]),
        _ => (1.0, t),
    };
    let end = digits.bytes().take_while(u8::is_ascii_digit).count();
    if end == 0 {
        return None;
    }
    Some(sign * digits[..end].parse::<f64>().ok()?)
}

// --- the feed's URLs ----------------------------------------------------------------------------

/// The feed file's name without `.yml` (GenericProvider's `channel` with no channel set).
pub fn channel_name(platform: &str, arch: &str) -> String {
    let suffix = match platform {
        "linux" => {
            if arch == "x64" {
                "-linux".to_string()
            } else {
                format!("-linux-{arch}")
            }
        }
        // Intel Macs have a build and a feed of their own (docs/intel-mac.md).
        "darwin" if arch == "x64" => "-mac-x64".to_string(),
        "darwin" => "-mac".to_string(),
        _ => String::new(),
    };
    format!("latest{suffix}")
}

/// `newBaseUrl(url)`.
pub fn new_base_url(url: &str) -> Result<Url, String> {
    let mut result = Url::parse(url).map_err(|_| "Invalid URL".to_string())?;
    if !result.path().ends_with('/') {
        let path = format!("{}/", result.path());
        result.set_path(&path);
    }
    Ok(result)
}

/// `Number.prototype.toString(32)` of a whole number.
pub fn to_base32(mut n: u64) -> String {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuv";
    if n == 0 {
        return "0".into();
    }
    let mut out = Vec::new();
    while n > 0 {
        out.push(DIGITS[(n % 32) as usize]);
        n /= 32;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// `newUrlFromBase(pathname, baseUrl, addRandomQueryToAvoidCaching)`; `now` is `Date.now()`.
pub fn new_url_from_base(pathname: &str, base: &Url, no_cache: bool, now: f64) -> Result<Url, String> {
    let mut result = base.join(pathname).map_err(|_| "Invalid URL".to_string())?;
    match base.query() {
        Some(q) if !q.is_empty() => result.set_query(Some(q)),
        _ if no_cache => result.set_query(Some(&format!("noCache={}", to_base32(now as u64)))),
        _ => {}
    }
    Ok(result)
}

// --- the files of a feed --------------------------------------------------------------------------

/// `ResolvedUpdateFileInfo`.
#[derive(Debug, Clone)]
pub struct ResolvedFile {
    pub url: Url,
    pub info: JsValue,
    /// The web installer's package (`packages` of the feed), with its `path` made absolute.
    pub package_info: Option<JsValue>,
}

/// An error electron-updater makes with `newError(message, code)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodedError {
    pub name: String,
    pub message: String,
    pub code: Option<String>,
}

impl CodedError {
    pub fn new(message: impl Into<String>, code: &str) -> Self {
        Self { name: "Error".into(), message: message.into(), code: Some(code.into()) }
    }

    pub fn plain(message: impl Into<String>) -> Self {
        Self { name: "Error".into(), message: message.into(), code: None }
    }

    pub fn type_error(message: impl Into<String>) -> Self {
        Self { name: "TypeError".into(), message: message.into(), code: None }
    }

    /// What stands for `err.stack`: `<name>: <message>` (no JavaScript frames).
    pub fn stack(&self) -> String {
        if self.message.is_empty() {
            self.name.clone()
        } else {
            format!("{}: {}", self.name, self.message)
        }
    }
}

/// `getFileList(updateInfo)`.
fn file_list(info: &JsValue) -> Result<Vec<JsValue>, CodedError> {
    match info.get("files") {
        JsValue::Array(files) if !files.is_empty() => return Ok(files.clone()),
        JsValue::String(s) if !s.is_empty() => return Err(CodedError::type_error("files.map is not a function")),
        _ => {}
    }
    if !info.get("path").is_nullish() {
        let mut o = JsObject::default();
        o.set("url", info.get("path").clone());
        o.set("sha2", info.get("sha2").clone());
        o.set("sha512", info.get("sha512").clone());
        return Ok(vec![JsValue::Object(o)]);
    }
    Err(CodedError::new(format!("No files provided: {}", safe_stringify_json(info)), "ERR_UPDATER_NO_FILES_PROVIDED"))
}

/// `resolveFiles(updateInfo, baseUrl)`; `arch` is `process.arch`.
pub fn resolve_files(info: &JsValue, base: &Url, arch: &str) -> Result<Vec<ResolvedFile>, CodedError> {
    let mut result = Vec::new();
    for file in file_list(info)? {
        if file.get("sha2").is_nullish() && file.get("sha512").is_nullish() {
            return Err(CodedError::new(
                format!("Update info doesn't contain nor sha256 neither sha512 checksum: {}", safe_stringify_json(&file)),
                "ERR_UPDATER_NO_CHECKSUM",
            ));
        }
        let url = new_url_from_base(&file.get("url").to_js_string(), base, false, 0.0).map_err(CodedError::type_error)?;
        result.push(ResolvedFile { url, info: file, package_info: None });
    }
    let packages = info.get("packages");
    if !packages.is_nullish() {
        let package = if packages.get(arch).truthy() { packages.get(arch) } else { packages.get("ia32") };
        if let JsValue::Object(p) = package {
            let mut p = p.clone();
            let path = new_url_from_base(&p.get("path").cloned().unwrap_or(JsValue::Undefined).to_js_string(), base, false, 0.0)
                .map_err(CodedError::type_error)?;
            p.set("path", JsValue::String(path.to_string()));
            if let Some(first) = result.first_mut() {
                first.package_info = Some(JsValue::Object(p));
            }
        }
    }
    Ok(result)
}

fn ends_with_ext(file: &ResolvedFile, ext: &str) -> bool {
    file.url.path().to_lowercase().ends_with(&format!(".{}", ext.to_lowercase()))
}

/// `findFile(files, extension, not)`; `arch` is `process.arch`.
pub fn find_file(files: &[ResolvedFile], extension: &str, not: Option<&[&str]>, arch: &str) -> Result<Option<ResolvedFile>, CodedError> {
    if files.is_empty() {
        return Err(CodedError::new("No files provided", "ERR_UPDATER_NO_FILES_PROVIDED"));
    }
    let filtered: Vec<&ResolvedFile> = files.iter().filter(|f| ends_with_ext(f, extension)).collect();
    let by_arch = filtered.iter().find(|f| f.url.path().contains(arch) || f.info.get("url").to_js_string().contains(arch));
    if let Some(f) = by_arch.or(filtered.first()) {
        return Ok(Some((*f).clone()));
    }
    match not {
        None => Ok(Some(files[0].clone())),
        Some(not) => Ok(files.iter().find(|f| !not.iter().any(|ext| ends_with_ext(f, ext))).cloned()),
    }
}

/// MacUpdater's `filterFilesForArch`.
pub fn filter_files_for_arch(files: &[ResolvedFile], is_arm64_mac: bool) -> Vec<ResolvedFile> {
    let is_arm = |f: &ResolvedFile| f.url.path().contains("arm64") || f.info.get("url").as_str().is_some_and(|u| u.contains("arm64"));
    if is_arm64_mac && files.iter().any(is_arm) {
        return files.iter().filter(|f| is_arm(f) == is_arm64_mac).cloned().collect();
    }
    files.iter().filter(|f| !is_arm(f)).cloned().collect()
}

// --- texts -----------------------------------------------------------------------------------------

fn normalize_name(name: &str) -> String {
    name.to_lowercase().replace(['-', '_'], "")
}

/// builder-util-runtime's `isSensitiveFieldName`.
pub fn is_sensitive_field_name(name: &str) -> bool {
    const PATTERNS: [&str; 8] = ["token", "password", "secret", "authorization", "credential", "apikey", "passphrase", "auth"];
    let n = normalize_name(name);
    PATTERNS.iter().any(|p| n.contains(p)) || n.ends_with("key")
}

/// `safeStringifyJson(data)`.
pub fn safe_stringify_json(data: &JsValue) -> String {
    json_stringify(data, "  ", &|key, value| {
        if !is_sensitive_field_name(key) {
            return None;
        }
        Some(match value {
            JsValue::String(s) => {
                let digest = Sha256::digest(s.as_bytes());
                JsValue::String(format!("{} (sha256 hash)", digest.iter().map(|b| format!("{b:02x}")).collect::<String>()))
            }
            _ => JsValue::String("<stripped sensitive data>".into()),
        })
    })
    .unwrap_or_else(|| "undefined".into())
}

/// `createHttpError(response, description)`: name "HttpError", code `HTTP_ERROR_<status>`.
pub fn create_http_error(status: u16, status_message: &str, headers: &JsValue, description: Option<&JsValue>) -> CodedError {
    let mut message = format!("{status} {status_message}");
    if let Some(d) = description {
        message.push('\n');
        message.push_str(&json_stringify(d, "  ", &|_, _| None).unwrap_or_else(|| "undefined".into()));
    }
    message.push_str("\nHeaders: ");
    message.push_str(&safe_stringify_json(headers));
    CodedError { name: "HttpError".into(), message, code: Some(format!("HTTP_ERROR_{status}")) }
}

/// `AppUpdater.formatDownloadNotification(version, appName)`: (title, body).
pub fn format_download_notification(version: &str, app_name: &str) -> (String, String) {
    // String.prototype.replace with a string: the first match, `$` patterns in the replacement.
    fn replace_first(text: &str, from: &str, to: &str) -> String {
        match text.find(from) {
            Some(i) => format!("{}{}{}", &text[..i], expand_dollars(to, from, &text[..i], &text[i + from.len()..]), &text[i + from.len()..]),
            None => text.to_string(),
        }
    }
    let title = "A new update is ready to install";
    let body = "{appName} version {version} has been downloaded and will be automatically installed on exit";
    let fill = |t: &str| replace_first(&replace_first(t, "{appName}", app_name), "{version}", version);
    (fill(title), fill(body))
}

/// GetSubstitution of `String.prototype.replace` for a string pattern.
fn expand_dollars(replacement: &str, matched: &str, before: &str, after: &str) -> String {
    let mut out = String::new();
    let mut chars = replacement.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '$' {
            out.push(c);
            continue;
        }
        match chars.peek() {
            Some('$') => {
                chars.next();
                out.push('$');
            }
            Some('&') => {
                chars.next();
                out.push_str(matched);
            }
            Some('`') => {
                chars.next();
                out.push_str(before);
            }
            Some('\'') => {
                chars.next();
                out.push_str(after);
            }
            _ => out.push('$'),
        }
    }
    out
}

// --- progress ----------------------------------------------------------------------------------

/// electron-updater's `ProgressInfo`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DownloadProgress {
    pub total: f64,
    pub delta: f64,
    pub transferred: f64,
    pub percent: f64,
    pub bytes_per_second: f64,
}

/// builder-util-runtime's `ProgressCallbackTransform`: at most one event a second while data
/// comes, and one at the end.
pub struct ProgressCallbackTransform {
    total: f64,
    start: f64,
    transferred: f64,
    delta: f64,
    next_update: f64,
}

impl ProgressCallbackTransform {
    /// `now` is `Date.now()` when the response came.
    pub fn new(total: f64, now: f64) -> Self {
        Self { total, start: now, transferred: 0.0, delta: 0.0, next_update: now + 1000.0 }
    }

    /// A chunk of `len` bytes at `now`.
    pub fn transform(&mut self, len: usize, now: f64) -> Option<DownloadProgress> {
        self.transferred += len as f64;
        self.delta += len as f64;
        if now >= self.next_update && self.transferred != self.total {
            self.next_update = now + 1000.0;
            let p = DownloadProgress {
                total: self.total,
                delta: self.delta,
                transferred: self.transferred,
                percent: (self.transferred / self.total) * 100.0,
                bytes_per_second: js::math_round(self.transferred / ((now - self.start) / 1000.0)),
            };
            self.delta = 0.0;
            return Some(p);
        }
        None
    }

    /// The end of the data at `now`.
    pub fn flush(&mut self, now: f64) -> DownloadProgress {
        let p = DownloadProgress {
            total: self.total,
            delta: self.delta,
            transferred: self.total,
            percent: 100.0,
            bytes_per_second: js::math_round(self.transferred / ((now - self.start) / 1000.0)),
        };
        self.delta = 0.0;
        p
    }
}
