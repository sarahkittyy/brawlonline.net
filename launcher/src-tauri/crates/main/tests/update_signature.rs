//! The cases of main/update_signature.test.ts under the same names, and the answers of
//! tests/golden/update_signature.json, which the TypeScript gave.

mod common;

use futures::FutureExt;
use ppo_dolphin_base::node_path::{self, Flavor};
use ppo_main::node_exec::{exec_shell, ExecOptions};
use ppo_main::update_signature::{
    parse_dn, verify_update_signature, verify_update_signature_in, ShellAnswer, ShellRunner, SignatureLogger, POWERSHELL_TEST_TIMEOUT_MS,
    SIGNATURE_TIMEOUT_MS,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const SUBJECT: &str = "CN=Sarah Ohlin, O=Sarah Ohlin, L=Stockholm, C=SE";

fn file() -> String {
    node_path::resolve(&["pending", "temp-Brawl-Online-Setup-0.2.26.exe"])
}

type Calls = Arc<Mutex<Vec<(String, u64)>>>;

/// A runner answering Get-AuthenticodeSignature with `signature` and the PowerShell test with `test`.
fn runner(signature: ShellAnswer, test: ShellAnswer) -> (Box<ShellRunner>, Calls) {
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let run = move |_executable: String, args: Vec<String>, timeout_ms: u64| {
        let command = args.last().cloned().unwrap_or_default();
        let answer = if command.contains("Get-AuthenticodeSignature") { signature.clone() } else { test.clone() };
        seen.lock().unwrap().push((command, timeout_ms));
        async move { answer }.boxed()
    };
    (Box::new(run), calls)
}

fn stdout(text: String) -> ShellAnswer {
    ShellAnswer { stdout: text, ..Default::default() }
}

fn error(message: &str) -> ShellAnswer {
    ShellAnswer { error: Some(message.to_string()), ..Default::default() }
}

fn signed_as(subject: &str, status: i64, file: &str) -> ShellAnswer {
    stdout(json!({ "Status": status, "Path": file, "SignerCertificate": { "Subject": subject } }).to_string())
}

fn signed(subject: &str) -> ShellAnswer {
    signed_as(subject, 0, &file())
}

fn logger() -> SignatureLogger {
    SignatureLogger { info: Arc::new(|_| ()), warn: Arc::new(|_| ()) }
}

async fn verify(names: &[&str], file: &str, signature: ShellAnswer, test: ShellAnswer) -> (Result<Option<String>, String>, Vec<(String, u64)>) {
    let (run, calls) = runner(signature, test);
    let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    let result = verify_update_signature(&names, file, &logger(), &*run, &ppo_common::js::date_now).await.map_err(|e| e.message);
    let calls = calls.lock().unwrap().clone();
    (result, calls)
}

#[tokio::test]
async fn accepts_our_signature_by_cn_with_electron_updaters_command_and_a_longer_wait() {
    let (result, calls) = verify(&["Sarah Ohlin"], &file(), signed(SUBJECT), ShellAnswer::default()).await;
    assert_eq!(result, Ok(None));
    assert_eq!(calls, vec![(format!("\"Get-AuthenticodeSignature -LiteralPath '{}' | ConvertTo-Json -Compress\"", file()), SIGNATURE_TIMEOUT_MS)]);
    assert!(SIGNATURE_TIMEOUT_MS > 20 * 1000);
}

#[tokio::test]
async fn accepts_a_whole_dn_that_matches_refuses_one_that_does_not() {
    assert_eq!(verify(&["CN=Sarah Ohlin, C=SE"], &file(), signed(SUBJECT), ShellAnswer::default()).await.0, Ok(None));
    let refused = verify(&["CN=Sarah Ohlin, C=US"], &file(), signed(SUBJECT), ShellAnswer::default()).await.0.unwrap().unwrap();
    assert!(refused.starts_with("publisherNames: CN=Sarah Ohlin, C=US, raw info: "), "{refused}");
}

#[tokio::test]
async fn refuses_another_signer_and_a_signature_that_is_not_valid() {
    let other = verify(&["Sarah Ohlin"], &file(), signed("CN=Someone Else"), ShellAnswer::default()).await.0.unwrap().unwrap();
    assert!(other.contains("Someone Else"));
    let invalid = verify(&["Sarah Ohlin"], &file(), signed_as(SUBJECT, 2, &file()), ShellAnswer::default()).await.0.unwrap().unwrap();
    assert!(invalid.contains("\"Status\":2"));
}

#[tokio::test]
async fn fails_when_powershell_checked_another_file() {
    let elsewhere = node_path::resolve(&["elsewhere.exe"]);
    let result = verify(&["Sarah Ohlin"], &file(), signed_as(SUBJECT, 0, &elsewhere), ShellAnswer::default()).await.0;
    assert!(result.unwrap_err().contains("is different than"));
}

#[tokio::test]
async fn fails_a_check_that_failed_while_powershell_works_the_download_is_tried_again() {
    let (result, calls) = verify(&["Sarah Ohlin"], &file(), error("Command failed"), ShellAnswer::default()).await;
    assert_eq!(result, Err("Command failed".to_string()));
    assert_eq!(calls[1], ("ConvertTo-Json test".to_string(), POWERSHELL_TEST_TIMEOUT_MS));

    let failed = ShellAnswer { stderr: "some error".to_string(), ..Default::default() };
    let result = verify(&["Sarah Ohlin"], &file(), failed, ShellAnswer::default()).await.0;
    assert!(result.unwrap_err().contains("stderr: some error"));
}

#[tokio::test]
async fn lets_the_update_through_when_powershell_does_not_run_as_electron_updater_does() {
    let result = verify(&["Sarah Ohlin"], &file(), error("timed out"), error("spawn ETIMEDOUT")).await.0;
    assert_eq!(result, Ok(None));
}

#[tokio::test]
async fn doubles_single_quotes_in_the_path() {
    let file = node_path::resolve(&["it's", "setup.exe"]);
    let (result, calls) = verify(&["Sarah Ohlin"], &file, signed_as(SUBJECT, 0, &file), ShellAnswer::default()).await;
    assert_eq!(result, Ok(None));
    assert!(calls[0].0.contains(&format!("'{}'", file.replace('\'', "''"))));
}

// tests/golden/update_signature.json

#[test]
fn golden_parse_dn() {
    let golden = common::golden("update_signature");
    let cases = golden["dn"].as_array().unwrap();
    assert!(cases.len() > 300);
    for case in cases {
        let ours: Vec<Value> = parse_dn(case[0].as_str().unwrap()).into_iter().map(|(key, value)| json!([key, value])).collect();
        ppo_common::assert_json_eq!(json!(ours), case[1], "{}", case[0]);
    }
}

#[tokio::test]
async fn golden_verify() {
    let golden = common::golden("update_signature");
    let cases = golden["verify"].as_array().unwrap();
    assert!(cases.len() > 100);
    for case in cases {
        let answer = |value: &Value| {
            (
                ShellAnswer {
                    error: value["error"].as_str().map(str::to_string),
                    stdout: value["stdout"].as_str().unwrap_or("").to_string(),
                    stderr: value["stderr"].as_str().unwrap_or("").to_string(),
                },
                value["takesMs"].as_f64().unwrap_or(0.0),
            )
        };
        let (signature, test) = (answer(&case["signature"]), answer(&case["test"]));
        let now = Arc::new(Mutex::new(1_700_000_000_000f64));
        let calls = Arc::new(Mutex::new(Vec::<Value>::new()));
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let (clock, seen) = (now.clone(), calls.clone());
        let run = move |executable: String, args: Vec<String>, timeout_ms: u64| {
            let (answer, takes) = if args.last().is_some_and(|c| c.contains("Get-AuthenticodeSignature")) { signature.clone() } else { test.clone() };
            seen.lock().unwrap().push(json!([executable, args, timeout_ms]));
            *clock.lock().unwrap() += takes;
            async move { answer }.boxed()
        };
        let line = |level: &'static str| -> Arc<dyn Fn(&str) + Send + Sync> {
            let lines = lines.clone();
            Arc::new(move |m: &str| lines.lock().unwrap().push(format!("{level} {m}")))
        };
        let logger = SignatureLogger { info: line("info"), warn: line("warn") };
        let names: Vec<String> = case["names"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect();
        let clock = now.clone();
        let read = move || *clock.lock().unwrap();
        let result = verify_update_signature_in(&names, case["file"].as_str().unwrap(), &logger, &run, &read, Flavor::Win32).await;
        let outcome = match result {
            Ok(result) => json!({ "result": result }),
            Err(err) => json!({ "error": err.message }),
        };
        let shown = json!({ "names": case["names"], "signature": case["signature"], "test": case["test"] });
        ppo_common::assert_json_eq!(outcome, case["outcome"], "{shown}");
        ppo_common::assert_json_eq!(json!(*calls.lock().unwrap()), case["calls"], "{shown}");
        ppo_common::assert_json_eq!(json!(*lines.lock().unwrap()), case["lines"], "{shown}");
    }
}

// Beside Node itself.

#[tokio::test]
async fn a_command_is_run_in_the_shell_and_its_failure_told_as_node_does() {
    let commands: Vec<(&str, u64)> = if cfg!(windows) {
        vec![
            ("set \"PPO_X=\" & echo \"quoted text\" 'single' & echo done", 0),
            ("echo out& echo err 1>&2& exit 2", 5000),
            ("ppo-main-no-such-program -a \"b c\"", 5000),
            ("set \"PSModulePath=\" & chcp 65001 >NUL & echo -Command \"Get-X -LiteralPath 'C:\\a b\\it''s.exe' | ConvertTo-Json -Compress\"", 5000),
        ]
    } else {
        vec![("X= echo \"quoted text\" 'single'; echo done", 0), ("echo out; echo err 1>&2; exit 2", 5000), ("ppo-main-no-such-program -a \"b c\"", 5000)]
    };
    let shown: Vec<Value> = commands.iter().map(|(command, timeout)| json!([command, timeout])).collect();
    // The command as update_signature.ts gives it: a file and arguments, joined by Node.
    let script = "const { execFile } = require('child_process'); const cases = JSON.parse(process.argv[1]); const out = []; \
                  const next = (i) => { if (i === cases.length) { process.stdout.write(JSON.stringify(out)); return; } \
                  const [command, timeout] = cases[i]; const [file, ...args] = command.split(' '); \
                  execFile(file, args, { shell: true, timeout }, \
                  (err, stdout, stderr) => { out.push([err ? err.message : null, String(stdout), String(stderr)]); next(i + 1); }); }; next(0);";
    let Some(output) = common::node_eval(script, &[&serde_json::to_string(&shown).unwrap()]) else { return };
    let node: Vec<(Option<String>, String, String)> = serde_json::from_str(&output).unwrap();
    for ((command, timeout_ms), expected) in commands.into_iter().zip(node) {
        let ours = exec_shell(command, ExecOptions { timeout_ms, max_buffer: 1024 * 1024, windows_hide: false }).await;
        assert_eq!((ours.error, ours.stdout, ours.stderr), expected, "{command}");
    }
}
