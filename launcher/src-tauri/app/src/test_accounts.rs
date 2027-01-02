//! Test mode only (staging; docs/staging.md "Being someone else"): every account of the staging
//! server, for the sidebar's one-click switch, and another launcher opened as one of them, beside
//! this one, so one person is several players at once, each in a window of their own.
//!
//! - `PPO_TEST_ACCOUNTS`: the file tools/staging/staging.py writes (`write_test_accounts`), each
//!   account with a session of its own, or else the password most of them share; the page has it,
//!   without the sessions, as `bootstrap.testAccounts`.
//! - `PPO_TEST_LOGIN` (`{"email", "password"}`): the account a launcher opened from another one's
//!   list logs in as at its start (renderer/initialize_app.ts); the page has it as
//!   `bootstrap.testLogin`.
//! - `PPO_TEST_PROFILES`: where the accounts' profile folders are (default: beside this one's).
//! - `PPO_TEST_PPLUS_ZIP`: P+'s kept release zip, linked into a new profile that gets no installed P+.

use ppo_common::fs_stat;
use ppo_dolphin_install::paths::{netplay_folder, project_plus_store_folder};
use ppo_dolphin_install::pplus_release::{launcher_dol_path, netplay_save_store, sd_card_path, PPLUS_LAUNCHER_DOL_ENTRIES};
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// One of `PPO_TEST_ACCOUNTS`' accounts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TestAccount {
    pub email: String,
    pub name: String,
    pub code: String,
    pub note: String,
    /// The account's id and a session token for it: no password is needed. None in a list without them.
    #[serde(skip)]
    pub session: Option<(String, String)>,
}

/// `PPO_TEST_ACCOUNTS`' file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TestAccounts {
    pub password: String,
    pub accounts: Vec<TestAccount>,
}

/// `PPO_TEST_LOGIN`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TestLogin {
    pub email: String,
    pub password: String,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// A list file's text read; None for anything that is not such a list. Accounts without a string
/// email and name are left out.
pub fn parse_test_accounts(text: &str) -> Option<TestAccounts> {
    let parsed: Value = serde_json::from_str(text).ok()?;
    let password = parsed.get("password")?.as_str()?.to_string();
    let accounts = parsed
        .get("accounts")?
        .as_array()?
        .iter()
        .filter_map(|a| {
            let text = |key: &str| match a.get(key) {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(s)) => s.clone(),
                Some(other) => other.to_string(),
            };
            Some(TestAccount {
                email: a.get("email")?.as_str()?.to_string(),
                name: a.get("name")?.as_str()?.to_string(),
                code: text("code"),
                note: text("note"),
                session: Some((text("uid"), text("token"))).filter(|(uid, token)| !uid.is_empty() && !token.is_empty()),
            })
        })
        .collect();
    Some(TestAccounts { password, accounts })
}

/// The file `PPO_TEST_ACCOUNTS` names, in test mode.
pub fn read_test_accounts(test_mode: bool) -> Option<TestAccounts> {
    let file = env("PPO_TEST_ACCOUNTS").filter(|_| test_mode)?;
    parse_test_accounts(&std::fs::read_to_string(file).ok()?)
}

/// `PPO_TEST_LOGIN`'s text read.
pub fn parse_test_login(text: &str) -> Option<TestLogin> {
    let parsed: Value = serde_json::from_str(text).ok()?;
    Some(TestLogin { email: parsed.get("email")?.as_str()?.to_string(), password: parsed.get("password")?.as_str()?.to_string() })
}

/// `PPO_TEST_LOGIN`, in test mode.
pub fn read_test_login(test_mode: bool) -> Option<TestLogin> {
    parse_test_login(&env("PPO_TEST_LOGIN").filter(|_| test_mode)?)
}

/// The page's bootstrap with the test accounts and login added, in test mode (the keys are left out
/// otherwise, as the page has them `undefined`).
pub fn add_to_bootstrap(bootstrap: &mut Value, test_mode: bool) {
    let Some(object) = bootstrap.as_object_mut() else {
        return;
    };
    if let Some(accounts) = read_test_accounts(test_mode) {
        object.insert("testAccounts".into(), serde_json::to_value(accounts).expect("the accounts are JSON"));
    }
    if let Some(login) = read_test_login(test_mode) {
        object.insert("testLogin".into(), serde_json::to_value(login).expect("the login is JSON"));
    }
}

/// A later start in test mode takes the profile's single instance lock too when it has a seeder's
/// accounts, so an account's launcher opened twice comes to the front instead of running twice on
/// one profile.
pub fn wants_single_instance(test_mode: bool) -> bool {
    test_mode && env("PPO_TEST_ACCOUNTS").is_some()
}

/// A folder name for an account's own profile, from its email's name ("t-ember@staging.test" ->
/// "acct-t-ember").
pub fn profile_name_of(email: &str) -> String {
    let local = email.split('@').next().unwrap_or("").to_lowercase();
    // /[^a-z0-9-]+/g -> "-" makes one dash of each run; then the dashes at the ends go.
    let name = collapse_replaced_runs(&local);
    let name = name.trim_matches('-');
    format!("acct-{}", if name.is_empty() { "account" } else { name })
}

/// `local.replace(/[^a-z0-9-]+/g, "-")`: each run of other characters becomes one dash (a dash of
/// the name's own stays as it is).
fn collapse_replaced_runs(local: &str) -> String {
    let mut out = String::new();
    let mut in_run = false;
    for c in local.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
            out.push(c);
            in_run = false;
        } else if !in_run {
            out.push('-');
            in_run = true;
        }
    }
    out
}

/// `settings.gameFilesFolder` of a profile: where its netplay folder is when Settings moved it.
fn game_files_folder(user_data: &Path) -> Option<String> {
    let text = std::fs::read_to_string(user_data.join(ppo_settings::settings_file::FILE_NAME)).ok()?;
    let parsed: Value = serde_json::from_str(&text).ok()?;
    parsed.get("settings")?.get("gameFilesFolder")?.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    fs_stat::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn copy_any(from: &Path, to: &Path) -> std::io::Result<()> {
    if fs_stat::is_dir(from) {
        copy_dir(from, to)
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

/// A netplay folder's Dolphin User folder (the bundled Dolphin is portable: `<netplay>/User`).
fn user_folder_of(netplay: &str) -> String {
    Path::new(netplay).join("User").to_string_lossy().into_owned()
}

/// `pplus.json` there and holding a value (`null` in it is no marker), as the install reads it.
fn has_marker(store: &str) -> bool {
    std::fs::read_to_string(Path::new(store).join("pplus.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .is_some_and(|v| !v.is_null())
}

fn same_path(a: &Path, b: &Path) -> bool {
    std::path::absolute(a).ok() == std::path::absolute(b).ok()
}

/// Gives a new profile's netplay folder the Project+ that is installed in `from`'s, so its launcher
/// has nothing to verify or extract (a new profile with the release zip alone hashed it and unpacked
/// the 2 GB card, about a minute an account).
///
/// What an install puts there (dolphin_install's pplus_release.rs): the card `User/Wii/sd.raw`, the
/// launcher DOLs `User/Launcher/*.dol`, the save template `pplus/NetplaySave/`, and the marker
/// `pplus/pplus.json`, written last as the install does. The card is a hard link: 2 GB that nothing
/// writes in place (games run on the launcher's patched copy of it; a card update writes a new file
/// and renames it over), so it takes no time and no space; a copy where a link cannot be made
/// (another drive). Returns false, having done nothing the launcher would trust, when `from` has no
/// whole install or `to` has a card already.
pub fn share_project_plus(from: &str, to: &str) -> std::io::Result<bool> {
    let from_store = project_plus_store_folder(from);
    let to_store = project_plus_store_folder(to);
    let card = sd_card_path(&user_folder_of(from));
    let dols: Vec<String> = PPLUS_LAUNCHER_DOL_ENTRIES.iter().map(|entry| launcher_dol_path(&user_folder_of(from), entry)).collect();
    let whole = has_marker(&from_store) && fs_stat::exists(&card) && fs_stat::exists(netplay_save_store(&from_store)) && dols.iter().all(fs_stat::exists);
    let to_card = sd_card_path(&user_folder_of(to));
    if !whole || same_path(Path::new(from), Path::new(to)) || fs_stat::exists(&to_card) {
        return Ok(false);
    }
    if let Some(parent) = Path::new(&to_card).parent() {
        fs_stat::create_dir_all(parent)?;
    }
    if std::fs::hard_link(&card, &to_card).is_err() {
        std::fs::copy(&card, &to_card)?;
    }
    for entry in PPLUS_LAUNCHER_DOL_ENTRIES {
        let dest = launcher_dol_path(&user_folder_of(to), entry);
        if let Some(parent) = Path::new(&dest).parent() {
            fs_stat::create_dir_all(parent)?;
        }
        std::fs::copy(launcher_dol_path(&user_folder_of(from), entry), dest)?;
    }
    fs_stat::create_dir_all(&to_store)?;
    copy_dir(Path::new(&netplay_save_store(&from_store)), Path::new(&netplay_save_store(&to_store)))?;
    std::fs::copy(Path::new(&from_store).join("pplus.json"), Path::new(&to_store).join("pplus.json"))?;
    Ok(true)
}

/// Logs a profile in to an account with its session, as `staging.py win run` does (LOGIN_SCRIPT
/// there): Settings' accounts hold that one alone, and sessions.json its token as `plain:`. A
/// profile that has a session of the account already is left alone.
fn log_in_with_session(profile: &Path, account: &TestAccount, now_ms: f64) -> std::io::Result<()> {
    let Some((uid, token)) = &account.session else {
        return Ok(());
    };
    let read = |path: &Path| std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let sessions = profile.join("sessions.json");
    if read(&sessions).is_some_and(|s| s["sessions"][uid].is_string()) {
        return Ok(());
    }
    let settings_path = profile.join(ppo_settings::settings_file::FILE_NAME);
    let mut settings = read(&settings_path).and_then(|v| v.as_object().cloned()).unwrap_or_default();
    settings.insert(
        "accounts".into(),
        serde_json::json!({ "activeId": uid, "list": [{
            "id": uid, "email": account.email, "displayName": account.name, "displayPicture": "",
            "lastActive": ppo_common::js_json::date_to_iso_string(now_ms),
        }] }),
    );
    std::fs::write(&settings_path, serde_json::to_string_pretty(&Value::Object(settings)).expect("settings are JSON"))?;
    let text = serde_json::json!({ "version": 1, "sessions": { uid: format!("plain:{token}") } });
    std::fs::write(&sessions, serde_json::to_string_pretty(&text).expect("sessions are JSON"))
}

/// Opens another launcher as one of the test accounts. The account has its own profile folder
/// next to this launcher's (acct-<name>, in `PPO_TEST_PROFILES` when set). A new one starts from
/// this profile's settings without its logins and with a replay folder of its own, its extracted
/// game assets and its disc check, and gets the Project+ this profile has installed (the card as a
/// hard link), so its launcher downloads, verifies and extracts nothing; when this profile has none,
/// P+'s kept release zip is linked in instead (`PPO_TEST_PPLUS_ZIP`), and only the download is
/// saved. The new launcher is logged in by the account's session ([`log_in_with_session`]), or logs
/// in by itself with the shared password (`PPO_TEST_LOGIN`). A launcher already open on that
/// profile comes to the front instead (`wants_single_instance`).
pub fn open_test_account(email: &str, user_data: &Path, exe: &Path, argv: &[String], packaged: bool) -> Result<(), String> {
    let accounts = read_test_accounts(true);
    let found = accounts.as_ref().and_then(|list| Some((list, list.accounts.iter().find(|a| a.email == email)?)));
    let Some((accounts, account)) = found else {
        return Err("That is not one of the test accounts.".into());
    };
    let profiles = env("PPO_TEST_PROFILES").map(PathBuf::from).unwrap_or_else(|| user_data.parent().unwrap_or(user_data).to_path_buf());
    let profile = profiles.join(profile_name_of(email));
    if same_path(&profile, user_data) {
        return Ok(());
    }
    let settings_name = ppo_settings::settings_file::FILE_NAME;
    if !fs_stat::exists(profile.join(settings_name)) {
        fs_stat::create_dir_all(&profile).map_err(|err| format!("The profile folder could not be made: {err}"))?;
        let settings = std::fs::read_to_string(user_data.join(settings_name)).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
        match settings {
            Some(Value::Object(mut settings)) => {
                settings.remove("accounts");
                // Its own replay folder. With the default (Documents) every account on this PC saved
                // a game under the same file name into one folder, and the second Dolphin said "Your
                // replay folder refused the replay"; staging replays stay out of the real folder too.
                let mut inner = settings.remove("settings").and_then(|v| v.as_object().cloned()).unwrap_or_default();
                inner.insert("rootSlpPath".into(), Value::String(profile.join("Replays").to_string_lossy().into_owned()));
                settings.insert("settings".into(), Value::Object(inner));
                let text = serde_json::to_string_pretty(&Value::Object(settings)).expect("settings are JSON");
                if let Err(err) = std::fs::write(profile.join(settings_name), text) {
                    log::warn!("test account {email}: settings not written: {err}");
                }
            }
            _ => log::warn!("test account {email}: no settings to start from"),
        }
        for name in ["game-assets", "iso-verification.json"] {
            let own = user_data.join(name);
            if fs_stat::exists(&own) {
                if let Err(err) = copy_any(&own, &profile.join(name)) {
                    log::warn!("test account {email}: {name} not copied: {err}");
                }
            }
        }
    }
    // Project+ as this profile has it installed. Also for a profile made before, as long as it has
    // no card yet. (A profile's settings can put its game files elsewhere: the copied settings then
    // name the same folder for both, and there is nothing to give.)
    let moved = game_files_folder(user_data);
    let own = netplay_folder(&user_data.to_string_lossy(), moved.as_deref());
    let theirs = netplay_folder(&profile.to_string_lossy(), moved.as_deref());
    let shared = share_project_plus(&own, &theirs).unwrap_or_else(|err| {
        log::warn!("test account {email}: Project+ not taken from this profile: {err}");
        false
    });
    let installed = shared || fs_stat::exists(Path::new(&project_plus_store_folder(&theirs)).join("pplus.json"));
    if let Some(zip) = env("PPO_TEST_PPLUS_ZIP").filter(|zip| !installed && fs_stat::exists(zip)) {
        // This profile has no Project+ either: the kept release zip, so at least nothing is
        // downloaded. (The launcher deletes its download after the install: a link, so the kept zip
        // stays.)
        let downloads = Path::new(&project_plus_store_folder(&theirs)).join("downloads");
        let linked = fs_stat::create_dir_all(&downloads).and_then(|()| {
            let target = downloads.join(Path::new(&zip).file_name().unwrap_or_default());
            match std::fs::hard_link(&zip, target) {
                Err(err) if err.kind() != std::io::ErrorKind::AlreadyExists => Err(err),
                _ => Ok(()),
            }
        });
        if let Err(err) = linked {
            log::warn!("test account {email}: P+'s zip not linked (it will be downloaded): {err}");
        }
    }
    if let Err(err) = log_in_with_session(&profile, account, ppo_common::js::date_now()) {
        log::warn!("test account {email}: its session not written: {err}");
    }
    let login = serde_json::json!({ "email": email, "password": accounts.password }).to_string();
    let mut command = std::process::Command::new(exe);
    if !packaged {
        command.args(argv.iter().skip(1));
    }
    command
        .env("PPO_USER_DATA_DIR", &profile)
        .env("PPO_TEST_LOGIN", login)
        // (This launcher's own debugging port: a second one cannot have it.)
        .env_remove("PPO_REMOTE_DEBUGGING_PORT")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    log::info!("opening a launcher as {email} ({})", profile.display());
    command.spawn().map(|_| ()).map_err(|err| format!("The launcher could not be opened: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_profile_after_the_email() {
        assert_eq!(profile_name_of("t-ember@staging.test"), "acct-t-ember");
        assert_eq!(profile_name_of("Mr. Game&Watch@x"), "acct-mr-game-watch");
        assert_eq!(profile_name_of("__@x"), "acct-account");
        assert_eq!(profile_name_of("a--b@x"), "acct-a--b");
    }

    #[test]
    fn reads_the_seeders_list() {
        let text = r#"{"password":"pw","accounts":[{"email":"a@x","name":"A","code":12,"note":"TO"},{"email":"b@x"},{"email":"c@x","name":"C"}]}"#;
        let accounts = parse_test_accounts(text).unwrap();
        assert_eq!(accounts.password, "pw");
        assert_eq!(accounts.accounts.len(), 2);
        assert_eq!(accounts.accounts[0], TestAccount { email: "a@x".into(), name: "A".into(), code: "12".into(), note: "TO".into(), session: None });
        assert_eq!(accounts.accounts[1].code, "");
        assert!(parse_test_accounts(r#"{"accounts":[]}"#).is_none());
        assert!(parse_test_accounts("nope").is_none());
    }

    #[test]
    fn logs_in_with_the_accounts_session() {
        let text = r#"{"password":"pw","accounts":[{"uid":"u1","email":"a@x","name":"A","token":"t1"},{"uid":"u2","email":"b@x","name":"B"}]}"#;
        let list = parse_test_accounts(text).unwrap();
        // The page gets no sessions.
        assert!(!serde_json::to_string(&list).unwrap().contains("t1"));
        assert_eq!(list.accounts[1].session, None);
        let profile = std::env::temp_dir().join(format!("ppo-test-session-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&profile);
        fs_stat::create_dir_all(&profile).unwrap();
        let read = |name: &str| serde_json::from_str::<Value>(&std::fs::read_to_string(profile.join(name)).unwrap()).unwrap();
        let settings = ppo_settings::settings_file::FILE_NAME;
        std::fs::write(profile.join(settings), r#"{"settings":{"isoPath":"x"}}"#).unwrap();
        log_in_with_session(&profile, &list.accounts[1], 0.0).unwrap();
        assert!(!fs_stat::exists(profile.join("sessions.json")));
        log_in_with_session(&profile, &list.accounts[0], 0.0).unwrap();
        assert_eq!(read("sessions.json"), serde_json::json!({ "version": 1, "sessions": { "u1": "plain:t1" } }));
        assert_eq!(read(settings)["settings"]["isoPath"], "x");
        assert_eq!(read(settings)["accounts"]["activeId"], "u1");
        assert_eq!(read(settings)["accounts"]["list"][0]["lastActive"], "1970-01-01T00:00:00.000Z");
        // Logged in already: what the launcher keeps there stays.
        std::fs::write(profile.join("sessions.json"), r#"{"version":1,"sessions":{"u1":"enc:own"}}"#).unwrap();
        log_in_with_session(&profile, &list.accounts[0], 0.0).unwrap();
        assert_eq!(read("sessions.json")["sessions"]["u1"], "enc:own");
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn reads_the_login() {
        assert_eq!(parse_test_login(r#"{"email":"a@x","password":"pw"}"#), Some(TestLogin { email: "a@x".into(), password: "pw".into() }));
        assert!(parse_test_login(r#"{"email":"a@x"}"#).is_none());
    }

    #[test]
    fn shares_an_installed_project_plus() {
        let root = std::env::temp_dir().join(format!("ppo-share-pplus-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (from, to) = (root.join("a").to_string_lossy().into_owned(), root.join("b").to_string_lossy().into_owned());
        // Nothing installed: nothing given.
        assert!(!share_project_plus(&from, &to).unwrap());
        let write = |path: String, text: &str| {
            fs_stat::create_dir_all(Path::new(&path).parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let store = project_plus_store_folder(&from);
        write(sd_card_path(&user_folder_of(&from)), "card");
        for entry in PPLUS_LAUNCHER_DOL_ENTRIES {
            write(launcher_dol_path(&user_folder_of(&from), entry), "dol");
        }
        write(Path::new(&netplay_save_store(&store)).join("x.bin").to_string_lossy().into_owned(), "save");
        // No marker yet: not a whole install.
        assert!(!share_project_plus(&from, &to).unwrap());
        write(Path::new(&store).join("pplus.json").to_string_lossy().into_owned(), r#"{"version":"v3.2.1"}"#);
        assert!(share_project_plus(&from, &to).unwrap());
        assert_eq!(std::fs::read_to_string(sd_card_path(&user_folder_of(&to))).unwrap(), "card");
        assert!(has_marker(&project_plus_store_folder(&to)));
        assert!(fs_stat::exists(Path::new(&netplay_save_store(&project_plus_store_folder(&to))).join("x.bin")));
        // A card there already: left alone.
        assert!(!share_project_plus(&from, &to).unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }
}
