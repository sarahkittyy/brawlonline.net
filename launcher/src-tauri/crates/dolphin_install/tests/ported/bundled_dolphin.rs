//! bundled_dolphin.test.ts

use crate::support::{exists, join, read_text, resolve, write, Logs, TempDir};
use ppo_core::Platform;
use ppo_dolphin_install::bundled_dolphin::{
    bundle_totals, bundled_dolphin_source, in_one_drive_folder, install_bundled_dolphin, is_other_release_dolphin,
    other_release_dolphin_message, read_dolphin_manifest, BundleTotals, BundledAction, BundledDolphinSourceCtx, CopyFileFn,
    InstallBundledDolphin, PROGRESS_BYTES_PER_FILE,
};
use ppo_dolphin_install::{BoxFuture, InstallError, InstallResult};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The test file's `root`, `n` and `dest` (beforeEach: a new `user-<n>/netplay`).
struct Case {
    root: TempDir,
    n: u32,
    dest: String,
}

impl Case {
    fn new() -> Case {
        let root = TempDir::new("bundled-dolphin-");
        let dest = root.join(&["user-1", "netplay"]);
        Case { root, n: 1, dest }
    }

    /// Writes a bundle like .github/scripts/dolphin-manifest.sh makes.
    fn make_bundle(&self, version: &str, files: &[(&str, &str)]) -> String {
        let dir = self.root.join(&[&format!("bundle-{}-{version}", self.n)]);
        let mut size = 0;
        for (rel, content) in files {
            let mut parts = vec![dir.as_str()];
            parts.extend(rel.split('/'));
            write(&join(&parts), content);
            size += content.len();
        }
        let mut entries: Vec<&str> = Vec::new();
        for (rel, _) in files {
            let first = rel.split('/').next().unwrap();
            if !entries.contains(&first) {
                entries.push(first);
            }
        }
        entries.sort();
        let manifest = serde_json::json!({
            "version": version,
            "executable": "Dolphin.exe",
            "entries": entries,
            "files": files.len(),
            "size": size,
        });
        write(&join(&[&dir, "dolphin.json"]), serde_json::to_string(&manifest).unwrap());
        dir
    }

    fn read(&self, parts: &[&str]) -> String {
        let mut all = vec![self.dest.as_str()];
        all.extend(parts);
        read_text(&join(&all))
    }

    fn opts<'a>(&'a self, src: &'a str) -> InstallBundledDolphin<'a> {
        InstallBundledDolphin::new(src, &self.dest)
    }
}

type Progress = Arc<Mutex<Vec<(f64, f64)>>>;

fn recorder(progress: &Progress) -> impl FnMut(f64, f64) + Send + '_ {
    move |c, t| progress.lock().unwrap().push((c, t))
}

fn message_of<T: std::fmt::Debug>(result: InstallResult<T>) -> InstallError {
    result.expect_err("an error")
}

fn matches(text: &str, pattern: &str) -> bool {
    regex::Regex::new(pattern).unwrap().is_match(text)
}

// describe("installBundledDolphin")

#[tokio::test]
async fn installs_the_bundle_and_its_manifest_then_does_nothing_for_the_same_version() {
    let c = Case::new();
    let src = c.make_bundle("0.1.1", &[("Dolphin.exe", "exe-1"), ("Sys/GameSettings/RSBE01.ini", "ini-1")]);
    let progress: Progress = Arc::default();
    let mut on_progress = recorder(&progress);
    let first = install_bundled_dolphin(InstallBundledDolphin { on_progress: Some(&mut on_progress), ..c.opts(&src) }).await.unwrap();
    assert_eq!(first.action, BundledAction::Installed);
    assert_eq!(c.read(&["Dolphin.exe"]), "exe-1");
    assert_eq!(c.read(&["Sys", "GameSettings", "RSBE01.ini"]), "ini-1");
    assert_eq!(read_dolphin_manifest(&c.dest).await.map(|m| m.version).as_deref(), Some("0.1.1"));
    // Bytes plus a fixed share per file, monotonic up to the total.
    let total = 10.0 + 2.0 * PROGRESS_BYTES_PER_FILE;
    let seen = progress.lock().unwrap().clone();
    assert_eq!(seen[0], (0.0, total));
    assert_eq!(seen[seen.len() - 1], (total, total));
    for (i, (c, t)) in seen.iter().enumerate() {
        assert_eq!(*t, total);
        assert!(*c >= if i > 0 { seen[i - 1].0 } else { 0.0 });
    }

    progress.lock().unwrap().clear();
    let mut on_progress = recorder(&progress);
    let second = install_bundled_dolphin(InstallBundledDolphin { on_progress: Some(&mut on_progress), ..c.opts(&src) }).await.unwrap();
    assert_eq!(second.action, BundledAction::Unchanged);
    assert!(progress.lock().unwrap().is_empty());
}

#[tokio::test]
async fn updates_to_a_new_version_removing_old_files_but_keeping_the_users_data() {
    let c = Case::new();
    let v1 = c.make_bundle("0.1.1", &[("Dolphin.exe", "exe-1"), ("Sys/old.txt", "old"), ("Old.dll", "dll")]);
    install_bundled_dolphin(c.opts(&v1)).await.unwrap();
    // What the user and the launcher keep in the install folder.
    write(&join(&[&c.dest, "User", "Wii", "sd.raw"]), "card");
    std::fs::create_dir_all(join(&[&c.dest, "pplus", "NetplaySave"])).unwrap();
    write(&join(&[&c.dest, "pponline-sd", "sd.raw"]), "patched");
    std::fs::create_dir_all(join(&[&c.dest, "Sys", "NetplaySave"])).unwrap();

    let v2 = c.make_bundle("0.1.2", &[("Dolphin.exe", "exe-2"), ("Sys/new.txt", "new")]);
    let result = install_bundled_dolphin(c.opts(&v2)).await.unwrap();
    assert_eq!(result.action, BundledAction::Installed);
    assert_eq!(c.read(&["Dolphin.exe"]), "exe-2");
    assert_eq!(c.read(&["Sys", "new.txt"]), "new");
    assert!(!exists(&join(&[&c.dest, "Sys", "old.txt"])));
    assert!(!exists(&join(&[&c.dest, "Old.dll"])));
    // Sys was replaced (the save template now lives in <User>/NetplaySave, see ensureNetplaySave).
    assert!(!exists(&join(&[&c.dest, "Sys", "NetplaySave"])));
    assert_eq!(c.read(&["User", "Wii", "sd.raw"]), "card");
    assert_eq!(c.read(&["pponline-sd", "sd.raw"]), "patched");
    assert!(exists(&join(&[&c.dest, "pplus", "NetplaySave"])));
    assert_eq!(read_dolphin_manifest(&c.dest).await.map(|m| m.version).as_deref(), Some("0.1.2"));
}

#[tokio::test]
async fn redoes_an_interrupted_install_no_manifest_written() {
    let c = Case::new();
    let src = c.make_bundle("0.1.3", &[("Dolphin.exe", "exe-3")]);
    write(&join(&[&c.dest, "Dolphin.exe"]), "half");
    assert_eq!(install_bundled_dolphin(c.opts(&src)).await.unwrap().action, BundledAction::Installed);
    assert_eq!(c.read(&["Dolphin.exe"]), "exe-3");
}

#[tokio::test]
async fn installs_the_same_version_again_when_a_file_went_missing_or_changed_size() {
    let c = Case::new();
    let src = c.make_bundle(
        "0.1.5",
        &[("Dolphin.exe", "exe-5"), ("Sys/Rollback/gp-v22.json", "{}"), ("Sys/GameSettings/RSBE01.ini", "ini-5")],
    );
    install_bundled_dolphin(c.opts(&src)).await.unwrap();
    // Extra files (a user's own) do not count.
    write(&join(&[&c.dest, "Sys", "extra.txt"]), "mine");
    assert_eq!(install_bundled_dolphin(c.opts(&src)).await.unwrap().action, BundledAction::Unchanged);

    std::fs::remove_file(join(&[&c.dest, "Sys", "Rollback", "gp-v22.json"])).unwrap();
    let logs = Logs::default();
    let sink = logs.sink();
    let again = install_bundled_dolphin(InstallBundledDolphin { log: Some(&sink), ..c.opts(&src) }).await.unwrap();
    assert_eq!(again.action, BundledAction::Installed);
    assert_eq!(c.read(&["Sys", "Rollback", "gp-v22.json"]), "{}");
    assert!(logs.lines()[0].contains(&join(&["Sys", "Rollback", "gp-v22.json"])));

    write(&join(&[&c.dest, "Sys", "GameSettings", "RSBE01.ini"]), "ini");
    assert_eq!(install_bundled_dolphin(c.opts(&src)).await.unwrap().action, BundledAction::Installed);
    assert_eq!(c.read(&["Sys", "GameSettings", "RSBE01.ini"]), "ini-5");
}

#[tokio::test]
async fn refuses_a_bundle_short_of_its_manifests_files_and_keeps_a_complete_install_of_its_version() {
    // Bug report #111: an update that did not finish left the launcher's bundle without
    // Sys/Rollback/gp-v23.json; installing it copied the gap, and every match failed to start.
    let c = Case::new();
    let src = c.make_bundle("0.1.10", &[("Dolphin.exe", "exe-10"), ("Sys/Rollback/gp-v23.json", "{}"), ("Sys/a.ini", "ini")]);
    assert_eq!(bundle_totals(&src, &["Dolphin.exe".into(), "Sys".into()]).await.unwrap(), BundleTotals { files: 3.0, size: 11.0 });
    install_bundled_dolphin(c.opts(&src)).await.unwrap();

    std::fs::remove_file(join(&[&src, "Sys", "Rollback", "gp-v23.json"])).unwrap();
    let logs = Logs::default();
    let sink = logs.sink();
    // The installed copy is whole: it stays and plays.
    assert_eq!(
        install_bundled_dolphin(InstallBundledDolphin { log: Some(&sink), ..c.opts(&src) }).await.unwrap().action,
        BundledAction::Unchanged
    );
    assert!(logs.lines().join(" ").contains("2 of 3 files"));

    // The installed copy lacks it too (installed from the short bundle): no install, the error says
    // to reinstall the launcher, and nothing of the install folder is touched.
    std::fs::remove_file(join(&[&c.dest, "Sys", "Rollback", "gp-v23.json"])).unwrap();
    let err = message_of(install_bundled_dolphin(c.opts(&src)).await);
    assert!(matches(&err.message, r"copy of Dolphin 0\.1\.10 is incomplete \(2 of its 3 files\).*install it over this one"), "{}", err.message);
    assert_eq!(c.read(&["Dolphin.exe"]), "exe-10");
    assert_eq!(read_dolphin_manifest(&c.dest).await.map(|m| m.version).as_deref(), Some("0.1.10"));

    // A short bundle of a new version is never installed over an older build either.
    let v2 = c.make_bundle("0.1.11", &[("Dolphin.exe", "exe-11"), ("Sys/a.ini", "ini-11")]);
    write(&join(&[&v2, "Sys", "a.ini"]), "i");
    let err = message_of(install_bundled_dolphin(c.opts(&v2)).await);
    assert!(err.message.contains("is incomplete"), "{}", err.message);
    assert_eq!(c.read(&["Dolphin.exe"]), "exe-10");

    // Extra files in the bundle (macOS signing adds some) are fine.
    let v3 = c.make_bundle("0.1.12", &[("Dolphin.exe", "exe-12"), ("Sys/a.ini", "ini-12")]);
    write(&join(&[&v3, "Sys", "_CodeSignature"]), "x");
    assert_eq!(install_bundled_dolphin(c.opts(&v3)).await.unwrap().action, BundledAction::Installed);
}

#[tokio::test]
async fn names_the_antivirus_when_the_bundle_lost_its_dolphin_executable_or_windows_refuses_to_copy_a_file() {
    // Bug report #205: copying Dolphin.exe failed with UNKNOWN (Windows' "contains a virus"), then
    // the bundle had 1069 of 1070 files, short by Dolphin.exe, and installing the launcher again
    // did not bring it back.
    let c = Case::new();
    let src = c.make_bundle("0.1.13", &[("Dolphin.exe", "exe-13"), ("Sys/a.ini", "ini")]);
    // vi.spyOn(fs.promises, "copyFile").mockRejectedValueOnce(refused)
    let once = Arc::new(AtomicBool::new(false));
    let copy_file: Box<CopyFileFn> = Box::new(move |from: String, to: String| -> BoxFuture<'static, InstallResult<()>> {
        let refuse = !once.swap(true, Ordering::SeqCst);
        Box::pin(async move {
            if refuse {
                return Err(InstallError::new("UNKNOWN: unknown error, copyfile").with_code("UNKNOWN"));
            }
            tokio::fs::copy(&from, &to).await.map(|_| ()).map_err(|err| InstallError::io_dest(&err, "copyfile", &from, &to))
        })
    });
    let err = message_of(
        install_bundled_dolphin(InstallBundledDolphin { platform: Platform::Windows, copy_file: Some(&*copy_file), ..c.opts(&src) }).await,
    );
    assert!(
        matches(&err.message, r"Windows refused to copy .*Dolphin\.exe: an antivirus.*\(UNKNOWN: unknown error, copyfile\)"),
        "{}",
        err.message
    );

    std::fs::remove_file(join(&[&src, "Dolphin.exe"])).unwrap();
    let logs = Logs::default();
    let sink = logs.sink();
    let err =
        message_of(install_bundled_dolphin(InstallBundledDolphin { platform: Platform::Windows, log: Some(&sink), ..c.opts(&src) }).await);
    assert!(matches(&err.message, r"Your antivirus removed Dolphin\.exe .* Dolphin 0\.1\.13.*Protection history"), "{}", err.message);
    assert!(logs.lines().join(" ").contains("lacks Dolphin.exe"));
    // Another missing file is still an update that did not finish.
    write(&join(&[&src, "Dolphin.exe"]), "exe-13");
    std::fs::remove_file(join(&[&src, "Sys", "a.ini"])).unwrap();
    let err = message_of(install_bundled_dolphin(InstallBundledDolphin { platform: Platform::Windows, ..c.opts(&src) }).await);
    assert!(matches(&err.message, r"is incomplete \(1 of its 2 files\)"), "{}", err.message);
}

#[tokio::test]
async fn updates_while_another_program_holds_the_old_dolphin_exe_open_and_deletes_it_on_a_later_start() {
    // prod 2026-10-13: Node opens files sharing delete, like the scanners and overlays that hold an
    // exe open; on Windows, deleting it in place left the name taken and every install failing.
    let c = Case::new();
    let v1 = c.make_bundle("0.1.6", &[("Dolphin.exe", "exe-6"), ("Sys/a.txt", "a")]);
    install_bundled_dolphin(c.opts(&v1)).await.unwrap();
    let v2 = c.make_bundle("0.1.7", &[("Dolphin.exe", "exe-7"), ("Sys/a.txt", "b")]);
    {
        let _held = open_like_node(&join(&[&c.dest, "Dolphin.exe"]));
        assert_eq!(install_bundled_dolphin(c.opts(&v2)).await.unwrap().action, BundledAction::Installed);
        assert_eq!(c.read(&["Dolphin.exe"]), "exe-7");
        assert_eq!(c.read(&["Sys", "a.txt"]), "b");
        assert_eq!(install_bundled_dolphin(c.opts(&v2)).await.unwrap().action, BundledAction::Unchanged);
    }
    assert_eq!(install_bundled_dolphin(c.opts(&v2)).await.unwrap().action, BundledAction::Unchanged);
    assert!(!exists(&join(&[&c.dest, ".old-dolphin"])));
}

/// `fs.promises.open(file, "r")`: libuv opens with every share mode, delete included.
fn open_like_node(file: &str) -> std::fs::File {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
        std::fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2 | 0x4).open(file).unwrap()
    }
    #[cfg(not(windows))]
    {
        std::fs::File::open(file).unwrap()
    }
}

/// `fs.promises.rm(file)` of the launcher's Node (libuv 1.46): the file is marked for deletion
/// (FileDispositionInfo), so its name stays taken while another handle is open. Rust's
/// `remove_file` deletes with POSIX semantics, which frees the name at once.
#[cfg(windows)]
fn unlink_like_node(file: &str) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FileDispositionInfo, SetFileInformationByHandle, DELETE, FILE_DISPOSITION_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    let wide: Vec<u16> = std::ffi::OsStr::new(file).encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: plain Win32 calls on buffers that outlive them.
    unsafe {
        let handle = CreateFileW(
            wide.as_ptr(),
            DELETE,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        assert_ne!(handle, INVALID_HANDLE_VALUE, "open for delete");
        let info = FILE_DISPOSITION_INFO { DeleteFile: true };
        let ok = SetFileInformationByHandle(
            handle,
            FileDispositionInfo,
            (&info as *const FILE_DISPOSITION_INFO).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        );
        CloseHandle(handle);
        assert_ne!(ok, 0, "mark for deletion");
    }
}

#[cfg(windows)]
#[tokio::test]
async fn says_another_program_has_dolphin_open_when_an_old_file_cannot_be_moved_or_deleted() {
    let c = Case::new();
    let v1 = c.make_bundle("0.1.8", &[("Dolphin.exe", "exe-8")]);
    install_bundled_dolphin(c.opts(&v1)).await.unwrap();
    let v2 = c.make_bundle("0.1.9", &[("Dolphin.exe", "exe-9")]);
    // Deleted while held open: the name stays taken until the handle closes.
    {
        let _held = open_like_node(&join(&[&c.dest, "Dolphin.exe"]));
        unlink_like_node(&join(&[&c.dest, "Dolphin.exe"]));
        std::fs::remove_file(join(&[&c.dest, "dolphin.json"])).unwrap();
        let err = message_of(install_bundled_dolphin(c.opts(&v2)).await);
        assert!(err.message.contains("another program still has the old Dolphin open"), "{}", err.message);
    }
    assert_eq!(install_bundled_dolphin(c.opts(&v2)).await.unwrap().action, BundledAction::Installed);
    assert_eq!(c.read(&["Dolphin.exe"]), "exe-9");
}

#[tokio::test]
async fn refuses_a_bundle_of_another_version_than_the_launchers_keeping_a_whole_install_of_its_own() {
    // Bug report #326: launcher 0.2.8, installed in a OneDrive folder, still had the bundle of
    // 0.1.129 (plus the new files of 0.2.8), so it installed a Dolphin the server refused.
    let c = Case::new();
    let old = c.make_bundle("0.1.129", &[("Dolphin.exe", "exe-129"), ("Sys/a.ini", "ini")]);
    install_bundled_dolphin(c.opts(&old)).await.unwrap();
    let logs = Logs::default();
    let sink = logs.sink();
    let err = message_of(
        install_bundled_dolphin(InstallBundledDolphin { launcher_version: Some("0.2.8"), log: Some(&sink), ..c.opts(&old) }).await,
    );
    assert!(matches(&err.message, r"copy of Dolphin is from version 0\.1\.129, not 0\.2\.8.*install it over this one"), "{}", err.message);
    assert!(logs.lines().join(" ").contains("is 0.1.129, not the launcher's 0.2.8"));
    assert_eq!(c.read(&["Dolphin.exe"]), "exe-129");

    // In a OneDrive folder, the error says to install outside it.
    let one_drive = c.root.join(&[&format!("od-{}", c.n), "OneDrive", "Desktop", "Brawl Online", "resources", "dolphin"]);
    ppo_common::node_fs::cp_recursive(&old, &one_drive).await.unwrap();
    let err = message_of(install_bundled_dolphin(InstallBundledDolphin { launcher_version: Some("0.2.8"), ..c.opts(&one_drive) }).await);
    assert!(matches(&err.message, r"Choose a folder outside OneDrive: .*Brawl Online is in one"), "{}", err.message);
    assert!(in_one_drive_folder("C:\\Users\\a\\OneDrive - Contoso\\Desktop\\x"));
    assert!(!in_one_drive_folder("C:\\Users\\a\\AppData\\Local\\Programs\\Brawl Online\\resources\\dolphin"));

    // The launcher's own version installs; a staging build's pre-release of it counts as its own.
    let own = c.make_bundle("0.2.8", &[("Dolphin.exe", "exe-208"), ("Sys/a.ini", "ini")]);
    assert_eq!(
        install_bundled_dolphin(InstallBundledDolphin { launcher_version: Some("0.2.8"), ..c.opts(&own) }).await.unwrap().action,
        BundledAction::Installed
    );
    let staging = c.make_bundle("0.1.0-staging.abcdef1234", &[("Dolphin.exe", "exe-s")]);
    let staging_dest = join(&[&c.dest, "..", "staging"]);
    assert_eq!(
        install_bundled_dolphin(InstallBundledDolphin { launcher_version: Some("0.1.0"), ..InstallBundledDolphin::new(&staging, &staging_dest) })
            .await
            .unwrap()
            .action,
        BundledAction::Installed
    );

    // An old bundle after that (OneDrive put the old files back) keeps the whole install of 0.2.8.
    let kept = install_bundled_dolphin(InstallBundledDolphin { launcher_version: Some("0.2.8"), ..c.opts(&old) }).await.unwrap();
    assert_eq!((kept.action, kept.manifest.version.as_str()), (BundledAction::Unchanged, "0.2.8"));
    assert_eq!(c.read(&["Dolphin.exe"]), "exe-208");
}

#[tokio::test]
async fn refuses_a_bundle_without_a_manifest_or_with_an_entry_that_would_replace_user_data() {
    let c = Case::new();
    let empty = c.root.join(&[&format!("empty-{}", c.n)]);
    std::fs::create_dir_all(&empty).unwrap();
    let err = message_of(install_bundled_dolphin(c.opts(&empty)).await);
    assert!(err.message.contains("Reinstall the launcher"), "{}", err.message);

    let bad = c.make_bundle("0.1.4", &[("Dolphin.exe", "x"), ("User/evil", "x")]);
    let err = message_of(install_bundled_dolphin(c.opts(&bad)).await);
    assert!(err.message.contains("Bad entry"), "{}", err.message);
}

#[tokio::test]
async fn refuses_to_copy_without_room_for_the_build_and_installs_it_once_there_is_room() {
    let c = Case::new();
    let src = c.make_bundle("0.1.5", &[("Dolphin.exe", "exe-5"), ("Sys/a.ini", "ini")]);
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let asked_in = asked.clone();
    let full = move |dir: &str| -> BoxFuture<'static, Option<f64>> {
        asked_in.lock().unwrap().push(dir.to_owned());
        Box::pin(async { Some(50.0 * 1024.0 * 1024.0) })
    };
    let err = message_of(install_bundled_dolphin(InstallBundledDolphin { free_bytes: Some(&full), ..c.opts(&src) }).await);
    assert!(err.is_disk_space_error());
    assert!(matches(&err.message, r"^Not enough disk space on .+ for Dolphin: \d+ MB needed, 52 MB free\. "), "{}", err.message);
    assert_eq!(*asked.lock().unwrap(), vec![c.dest.clone()]);
    assert!(!exists(&join(&[&c.dest, "Dolphin.exe"])));
    assert!(read_dolphin_manifest(&c.dest).await.is_none());

    let roomy = |_: &str| -> BoxFuture<'static, Option<f64>> { Box::pin(async { Some(10.0 * 1024.0 * 1024.0 * 1024.0) }) };
    assert_eq!(
        install_bundled_dolphin(InstallBundledDolphin { free_bytes: Some(&roomy), ..c.opts(&src) }).await.unwrap().action,
        BundledAction::Installed
    );
    assert_eq!(c.read(&["Dolphin.exe"]), "exe-5");
}

// describe("bundledDolphinSource")

#[test]
fn uses_resources_dolphin_when_packaged_ppo_bundled_dolphin_if_set_and_nothing_in_development() {
    let resources_path = resolve(&["/app/resources"]);
    let none = HashMap::new();
    let env = |vars: &HashMap<&str, &str>, name: &str| vars.get(name).map(|v| (*v).to_owned());
    assert_eq!(
        bundled_dolphin_source(&BundledDolphinSourceCtx { env: &|name| env(&none, name), is_packaged: true, resources_path: &resources_path })
            .as_deref(),
        Some(join(&[&resources_path, "dolphin"]).as_str())
    );
    assert_eq!(
        bundled_dolphin_source(&BundledDolphinSourceCtx { env: &|name| env(&none, name), is_packaged: false, resources_path: &resources_path }),
        None
    );
    let set = HashMap::from([("PPO_BUNDLED_DOLPHIN", " /b ")]);
    assert_eq!(
        bundled_dolphin_source(&BundledDolphinSourceCtx { env: &|name| env(&set, name), is_packaged: false, resources_path: &resources_path })
            .as_deref(),
        Some("/b")
    );
}

// describe("isOtherReleaseDolphin")
// Bug report #448: launcher 0.2.30 whose update left the Dolphin of 0.2.26 in its bundle.

#[test]
fn judges_the_semver_version_printed_against_the_launchers_release() {
    assert!(is_other_release_dolphin(Some("0.2.26"), "0.2.30"));
    assert!(!is_other_release_dolphin(Some("0.2.30"), "0.2.30"));
    assert!(!is_other_release_dolphin(Some("0.2.30"), "0.2.30-staging.abc"));
    assert!(is_other_release_dolphin(Some("0.2.31"), "0.2.30"));
}

#[test]
fn does_not_judge_a_version_without_a_semver_or_none() {
    assert!(!is_other_release_dolphin(Some("Project+ Dolphin 2332460493"), "0.2.30"));
    assert!(!is_other_release_dolphin(None, "0.2.30"));
}

#[test]
fn tells_the_player_to_install_the_launcher_over_the_folder_it_is_in() {
    let source = join(&[&resolve(&["/games/Brawl Online"]), "resources", "dolphin"]);
    let message = other_release_dolphin_message(&source, "0.2.26", "0.2.30");
    assert!(message.contains("version 0.2.26, not 0.2.30"));
    assert!(message.contains(&resolve(&["/games/Brawl Online"])));
    assert!(!message.contains("OneDrive"));
}
