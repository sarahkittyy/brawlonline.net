//! spawn_refused.test.ts

use ppo_core::Platform;
use ppo_dolphin_base::spawn_refused::{spawn_refused_error, SpawnFailure};

fn spawn_error(code: &str) -> SpawnFailure {
    SpawnFailure { code: Some(code.to_string()), message: format!("spawn {code}") }
}

const EXE: &str = "C:\\Users\\p\\AppData\\Roaming\\Brawl Online\\netplay\\Dolphin.exe";

fn message(code: &str, executable: &str, platform: Platform) -> String {
    spawn_refused_error(&spawn_error(code), executable, platform).expect("an error to show").message
}

// describe("spawnRefusedError")

#[test]
fn names_the_antivirus_for_eperm_on_windows_keeping_the_code_and_path() {
    let message = message("EPERM", EXE, Platform::Windows);
    assert!(message.contains("antivirus"));
    assert!(message.contains("Dolphin.exe"));
    assert!(message.contains(EXE));
    assert!(message.contains("spawn EPERM"));
}

#[test]
fn names_the_antivirus_for_unknown_on_windows() {
    assert!(message("UNKNOWN", EXE, Platform::Windows).contains("antivirus"));
}

#[test]
fn names_the_administrator_setting_for_eacces_on_windows() {
    assert!(message("EACCES", EXE, Platform::Windows).contains("administrator"));
}

#[test]
fn says_not_executable_for_eacces_elsewhere() {
    assert!(message("EACCES", "/opt/dolphin", Platform::Linux).contains("not executable"));
}

#[test]
fn leaves_other_errors_alone() {
    assert!(spawn_refused_error(&spawn_error("ENOENT"), EXE, Platform::Windows).is_none());
    assert!(spawn_refused_error(&spawn_error("EPERM"), "/opt/dolphin", Platform::Mac).is_none());
    // A thrown value that is no error ("text"): no code.
    let text = SpawnFailure { code: None, message: "text".to_string() };
    assert!(spawn_refused_error(&text, EXE, Platform::Windows).is_none());
}
