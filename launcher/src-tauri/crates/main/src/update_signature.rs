//! electron-updater's check that a downloaded Windows installer is signed
//! by us (its windowsExecutableCodeSignatureVerifier: the same PowerShell command, the same
//! verdicts), with longer waits and without blocking the launcher.
//!
//! electron-updater gives Get-AuthenticodeSignature 20 s, and when that fails it tests PowerShell
//! with a synchronous `ConvertTo-Json test` of up to 10 s, which blocks the launcher for that long.
//! On a PC where PowerShell got slow (bug report #434, Windows 11 26300: 2 s per
//! update in November, 19 s, 3 s and more than 20 s on 2026-12-02) the first attempt failed the
//! download (the 105 MB installer downloaded again) and a later one froze the launcher for 10 s at
//! 100% after 20 s with no change. The player closed it and opened it again.

use crate::error::{MainError, MainResult};
use crate::node_exec::{exec_shell, ExecOptions};
use futures::future::BoxFuture;
use ppo_common::js;
use ppo_dolphin_base::node_path::Flavor;
use ppo_settings::js_json;
use ppo_settings::js_value::JsValue;
use std::sync::Arc;

/// How long Get-AuthenticodeSignature gets (electron-updater: 20 s).
pub const SIGNATURE_TIMEOUT_MS: u64 = 2 * 60 * 1000;
/// How long the PowerShell test after a failed check gets (electron-updater: 10 s, blocking).
pub const POWERSHELL_TEST_TIMEOUT_MS: u64 = 30 * 1000;

pub type LogLine = Arc<dyn Fn(&str) + Send + Sync>;

/// `{ info, warn }`: where the check's lines go.
#[derive(Clone)]
pub struct SignatureLogger {
    pub info: LogLine,
    pub warn: LogLine,
}

/// What a [`ShellRunner`] resolves with: the error's message if any, stdout and stderr.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShellAnswer {
    pub error: Option<String>,
    pub stdout: String,
    pub stderr: String,
}

/// Runs a command in cmd (shell: true), as electron-updater does: `(executable, args, timeoutMs)`.
pub type ShellRunner = dyn Fn(String, Vec<String>, u64) -> BoxFuture<'static, ShellAnswer> + Send + Sync;

/// `execFile(executable, args, { shell: true, timeout, windowsHide: true })`. electron-updater
/// leaves windowsHide off, and a launcher has no console, so cmd.exe opened a console window of its
/// own over the game for as long as PowerShell took (bug report #786: a blank one for 8 s and
/// another for 1 s during a Ranked game, when an update finished downloading and its check failed).
pub fn run_in_shell(executable: String, args: Vec<String>, timeout_ms: u64) -> BoxFuture<'static, ShellAnswer> {
    Box::pin(async move {
        // Node joins the file and its arguments with spaces for the shell.
        let mut command = executable;
        for arg in &args {
            command.push(' ');
            command.push_str(arg);
        }
        // maxBuffer: execFile's own 1 MiB.
        let outcome = exec_shell(&command, ExecOptions { timeout_ms, max_buffer: 1024 * 1024, windows_hide: true }).await;
        ShellAnswer { error: outcome.error, stdout: outcome.stdout, stderr: outcome.stderr }
    })
}

/// electron-updater's PowerShell call (PSModulePath reset and chcp 65001 for its own bug reports).
fn power_shell(command: &str) -> (String, Vec<String>) {
    (
        "set \"PSModulePath=\" & chcp 65001 >NUL & powershell.exe".to_string(),
        ["-NoProfile", "-NonInteractive", "-InputFormat", "None", "-Command", command].iter().map(|s| s.to_string()).collect(),
    )
}

/// `parseInt(text, 16)` of at most two UTF-16 units.
fn parse_hex(units: &[u16]) -> Option<i32> {
    let mut at = 0;
    while at < units.len() && char::from_u32(units[at] as u32).is_some_and(js::is_white_space) {
        at += 1;
    }
    let mut negative = false;
    if at < units.len() && (units[at] == b'+' as u16 || units[at] == b'-' as u16) {
        negative = units[at] == b'-' as u16;
        at += 1;
    }
    if at + 1 < units.len() && units[at] == b'0' as u16 && (units[at + 1] == b'x' as u16 || units[at + 1] == b'X' as u16) {
        at += 2;
    }
    let mut value: Option<i32> = None;
    while at < units.len() {
        let Some(digit) = char::from_u32(units[at] as u32).and_then(|c| c.to_digit(16)) else { break };
        value = Some(value.unwrap_or(0) * 16 + digit as i32);
        at += 1;
    }
    value.map(|v| if negative { -v } else { v })
}

/// A distinguished name's attributes in order, as UTF-16 units (a name can be cut inside a character).
pub type Dn = Vec<(Vec<u16>, Vec<u16>)>;

/// builder-util-runtime's `parseDn` (rfc2253Parser): a distinguished name's attributes in order,
/// a repeated key once with its last value.
pub fn parse_dn(seq: &str) -> Dn {
    const SPACE: u16 = b' ' as u16;
    let is = |unit: Option<&u16>, c: u8| unit == Some(&(c as u16));
    let seq: Vec<u16> = js::trim(seq).encode_utf16().collect();
    let mut result: Vec<(Vec<u16>, Vec<u16>)> = Vec::new();
    fn set(result: &mut Vec<(Vec<u16>, Vec<u16>)>, key: &[u16], token: &[u16]) {
        match result.iter_mut().find(|(k, _)| k == key) {
            Some(entry) => entry.1 = token.to_vec(),
            None => result.push((key.to_vec(), token.to_vec())),
        }
    }
    let mut quoted = false;
    let mut key: Option<Vec<u16>> = None;
    let mut token: Vec<u16> = Vec::new();
    let mut next_non_space = 0usize;
    let mut i = 0usize;
    while i <= seq.len() {
        if i == seq.len() {
            if let Some(key) = &key {
                set(&mut result, key, &token);
            }
            break;
        }
        let ch = seq[i];
        if quoted {
            if ch == b'"' as u16 {
                quoted = false;
                i += 1;
                continue;
            }
        } else {
            if ch == b'"' as u16 {
                quoted = true;
                i += 1;
                continue;
            }
            if ch == b'\\' as u16 {
                i += 1;
                match parse_hex(&seq[i.min(seq.len())..(i + 2).min(seq.len())]) {
                    // token += seq[i]: "undefined" past the end.
                    None => match seq.get(i) {
                        Some(unit) => token.push(*unit),
                        None => token.extend("undefined".encode_utf16()),
                    },
                    Some(ord) => {
                        i += 1;
                        // String.fromCharCode(ord)
                        token.push(ord as u16);
                    }
                }
                i += 1;
                continue;
            }
            if key.is_none() && ch == b'=' as u16 {
                key = Some(std::mem::take(&mut token));
                i += 1;
                continue;
            }
            if ch == b',' as u16 || ch == b';' as u16 || ch == b'+' as u16 {
                if let Some(key) = &key {
                    set(&mut result, key, &token);
                }
                key = None;
                token.clear();
                i += 1;
                continue;
            }
        }
        if ch == SPACE && !quoted {
            if token.is_empty() {
                i += 1;
                continue;
            }
            if i > next_non_space {
                let mut j = i;
                while seq.get(j) == Some(&SPACE) {
                    j += 1;
                }
                next_non_space = j;
            }
            let next = seq.get(next_non_space);
            if next_non_space >= seq.len() || is(next, b',') || is(next, b';') || (key.is_none() && is(next, b'=')) || (key.is_some() && is(next, b'+')) {
                i = next_non_space;
                continue;
            }
        }
        token.push(ch);
        i += 1;
    }
    result
}

fn dn_get<'a>(dn: &'a Dn, key: &[u16]) -> Option<&'a [u16]> {
    dn.iter().find(|(k, _)| k == key).map(|(_, value)| value.as_slice())
}

/// `JSON.stringify(value)` of what `JSON.parse` gave; `None` for undefined.
fn stringify(value: &JsValue) -> Option<String> {
    Some(match value {
        JsValue::Undefined => return None,
        JsValue::Null => "null".to_string(),
        JsValue::Bool(b) => b.to_string(),
        JsValue::Number(n) if n.is_finite() => js::number_to_string(*n),
        JsValue::Number(_) => "null".to_string(),
        JsValue::String(s) => js::json_string(s),
        JsValue::Array(items) => {
            format!("[{}]", items.iter().map(|item| stringify(item).unwrap_or_else(|| "null".to_string())).collect::<Vec<_>>().join(","))
        }
        JsValue::Object(object) => format!(
            "{{{}}}",
            object.iter().filter_map(|(key, value)| Some(format!("{}:{}", js::json_string(key), stringify(value)?))).collect::<Vec<_>>().join(",")
        ),
        // (JSON.parse gives none of these.)
        JsValue::Date(_) | JsValue::Other(_) => return None,
    })
}

/// `None` when `file` is signed by one of `publisher_names` (a CN, or a whole DN), or when
/// PowerShell cannot run the check at all (electron-updater lets the update through then); else why
/// not. An error when the check failed though PowerShell works: the download is then tried again.
/// `now`: `Date.now`.
pub async fn verify_update_signature(
    publisher_names: &[String],
    file: &str,
    logger: &SignatureLogger,
    run: &ShellRunner,
    now: &(dyn Fn() -> f64 + Send + Sync),
) -> MainResult<Option<String>> {
    verify_update_signature_in(publisher_names, file, logger, run, now, Flavor::current()).await
}

/// [`verify_update_signature`] with `path` given (Windows' where the check is made).
pub async fn verify_update_signature_in(
    publisher_names: &[String],
    file: &str,
    logger: &SignatureLogger,
    run: &ShellRunner,
    now: &(dyn Fn() -> f64 + Send + Sync),
    path: Flavor,
) -> MainResult<Option<String>> {
    let fail = |message: String| MainError { message, code: None };
    // Quotes doubled: the path goes into a single-quoted PowerShell string.
    let quoted = file.replace('\'', "''");
    (logger.info)(&format!("Verifying signature {quoted}"));
    let started = now();
    let (executable, args) = power_shell(&format!("\"Get-AuthenticodeSignature -LiteralPath '{quoted}' | ConvertTo-Json -Compress\""));
    let check = run(executable, args, SIGNATURE_TIMEOUT_MS).await;
    let seconds = js::to_fixed((now() - started) / 1000.0, 1);

    let mut data = JsValue::Undefined;
    let failure: Option<String> = if check.error.is_some() || !check.stderr.is_empty() {
        Some(check.error.unwrap_or_else(|| format!("Cannot execute Get-AuthenticodeSignature, stderr: {}", check.stderr)))
    } else {
        match js_json::parse(&check.stdout) {
            Ok(value) => {
                data = value;
                None
            }
            Err(message) => Some(message),
        }
    };
    if let Some(failure) = failure {
        (logger.warn)(&format!("The update's signature check failed after {seconds} s: {failure}"));
        let (executable, args) = power_shell("ConvertTo-Json test");
        let test = run(executable, args, POWERSHELL_TEST_TIMEOUT_MS).await;
        if let Some(error) = test.error {
            (logger.warn)(&format!(
                "PowerShell does not run ({error}): the update is not checked for its signature, as electron-updater does"
            ));
            return Ok(None);
        }
        return Err(fail(failure));
    }
    if now() - started > 10.0 * 1000.0 {
        (logger.warn)(&format!("The update's signature check took {seconds} s"));
    }

    // data.Status of null
    if matches!(data, JsValue::Null) {
        return Err(fail("Cannot read properties of null (reading 'Status')".to_string()));
    }
    let undefined = JsValue::Undefined;
    let member = |value: &JsValue, key: &str| -> JsValue {
        match value {
            JsValue::Object(object) => object.get(key).cloned().unwrap_or(JsValue::Undefined),
            _ => JsValue::Undefined,
        }
    };
    let status = member(&data, "Status");
    // data.SignerCertificate?.Subject
    let subject_value = match member(&data, "SignerCertificate") {
        JsValue::Null | JsValue::Undefined => undefined.clone(),
        certificate => member(&certificate, "Subject"),
    };
    if matches!(status, JsValue::Number(n) if n == 0.0) {
        if let JsValue::String(checked) = member(&data, "Path") {
            if path.normalize(&checked) != path.normalize(file) {
                return Err(fail(format!("LiteralPath of {} is different than {}", path.normalize(&checked), path.normalize(file))));
            }
        }
        // parseDn(data.SignerCertificate?.Subject ?? "")
        let subject = match &subject_value {
            JsValue::Null | JsValue::Undefined => Dn::new(),
            JsValue::String(text) => parse_dn(text),
            _ => return Err(fail("seq.trim is not a function".to_string())),
        };
        for name in publisher_names {
            let dn = parse_dn(name);
            let matches = if dn.is_empty() {
                Some(name.encode_utf16().collect::<Vec<u16>>().as_slice()) == dn_get(&subject, &[b'C' as u16, b'N' as u16])
            } else {
                dn.iter().all(|(key, value)| Some(value.as_slice()) == dn_get(&subject, key))
            };
            if matches {
                return Ok(None);
            }
        }
    }
    let shown: Vec<String> = [("Status", &status), ("StatusMessage", &member(&data, "StatusMessage")), ("Subject", &subject_value)]
        .iter()
        .filter_map(|(key, value)| Some(format!("{}:{}", js::json_string(key), stringify(value)?)))
        .collect();
    let result = format!("publisherNames: {}, raw info: {{{}}}", publisher_names.join(" | "), shown.join(","));
    (logger.warn)(&format!("Sign verification failed, installer signed with incorrect certificate: {result}"));
    Ok(Some(result))
}
