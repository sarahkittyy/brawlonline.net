//! Electron's `shell` as the crates use it: `openPath` (`ppo-dolphin-mods`, `ppo-dolphin-games`,
//! `ppo-dolphin`'s User folder, the update engine's missing installer), `openExternal`
//! (`ppo-brawlback`'s sign-in page), `trashItem` (`ppo-replays`' deleted replays) and
//! `showItemInFolder` (`ppo-main`'s saved logs zip).
//!
//! Windows: the calls of Electron 34 (shell/common/platform_util_win.cc and Chromium's
//! ui/base/win/shell.cc), with their answers. Seen with Electron on this PC (PORT_NOTES.md, "Host
//! services (22a)"): `openPath` of a path that does not exist shows Windows' own error box (titled
//! with the path, an OK button) and answers "Failed to open path" once it is closed; `trashItem`
//! of a path that does not exist fails with "Failed to parse path", of "" with "Failed to perform
//! delete operation". macOS: the same NSWorkspace and NSFileManager calls as
//! platform_util_mac.mm; Linux: the same programs as platform_util_linux.cc (xdg-open, xdg-email,
//! gio trash or the desktop's), but for `showItemInFolder`'s D-Bus call. Neither compared with a
//! running Electron.

use std::path::Path;

/// `shell.openPath(path)`: "" when it opened, else the failure's text. Waits as long as Windows'
/// error box stays open, as Electron's promise does.
pub async fn open_path(path: String) -> String {
    match tokio::task::spawn_blocking(move || system_open_path(&path)).await {
        Ok(Some(answer)) => answer,
        // Linux, xdg-open could not be started: Electron never calls back, so its promise never
        // settles.
        Ok(None) => std::future::pending().await,
        Err(_) => "Failed to open path".to_string(),
    }
}

/// `shell.openPath(path)` on this thread (the update engine's, which does not wait for it).
pub fn open_path_now(path: &str) -> String {
    system_open_path(path).unwrap_or_default()
}

/// The system's `OpenPath`: `None` when it never answers.
fn system_open_path(path: &str) -> Option<String> {
    #[cfg(windows)]
    {
        Some(platform::open_path(path))
    }
    #[cfg(not(windows))]
    {
        platform::open_path(path)
    }
}

/// `shell.openExternal(url)`: `Err` is the rejection's message.
pub async fn open_external(url: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || platform::open_external(&url)).await.unwrap_or_else(|err| Err(err.to_string()))
}

/// `shell.trashItem(path)`: `Err` is the rejection's message.
pub async fn trash_item(path: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || platform::trash_item(&path)).await.unwrap_or_else(|err| Err(err.to_string()))
}

/// `shell.showItemInFolder(path)`: returns at once, as Electron's (the work is on a thread).
pub fn show_item_in_folder(path: &str) {
    let path = path.to_string();
    std::thread::spawn(move || platform::show_item_in_folder(&path));
}

/// Chromium's `base::EscapeExternalHandlerValue`: what is left unescaped in a URL's text that a
/// program given it on a command line could take for something else.
pub fn escape_external_handler_value(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        let kept = byte.is_ascii_alphanumeric() || b"!#$%&'()*+,-./:;=?@[]_~".contains(&byte);
        if kept {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `full_path.DirName()` as base::FilePath gives it (Windows separators; "." for a bare name).
fn dir_name(path: &str) -> String {
    match Path::new(path).parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_string_lossy().into_owned(),
        Some(_) => ".".to_string(),
        None => path.to_string(),
    }
}

#[cfg(windows)]
mod platform {
    use super::{dir_name, escape_external_handler_value};
    use windows::core::{implement, HRESULT, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{E_ABORT, ERROR_FILE_NOT_FOUND, HWND};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem, SHCreateItemFromParsingName,
        SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteExW, ShellExecuteW, FOFX_ADDUNDORECORD, FOFX_RECYCLEONDELETE,
        FOFX_SHOWELEVATIONPROMPT, FOF_NOERRORUI, FOF_NO_UI, FOF_SILENT, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{SW_SHOW, SW_SHOWNORMAL};

    /// `TSF_DELETE_RECYCLE_IF_POSSIBLE`.
    const TSF_DELETE_RECYCLE_IF_POSSIBLE: u32 = 0x80;

    /// COM for this thread, as base::win::ScopedCOMInitializer (a single-threaded apartment).
    struct Com(bool);

    impl Com {
        fn new() -> Self {
            // SAFETY: paired with CoUninitialize in Drop when it succeeded.
            Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: this thread's successful CoInitializeEx.
                unsafe { CoUninitialize() };
            }
        }
    }

    /// ui::win::InvokeShellExecute.
    fn shell_execute(file: &str, directory: &str, verb: Option<&str>) -> bool {
        let file = HSTRING::from(file);
        let directory = HSTRING::from(directory);
        let verb = verb.map(HSTRING::from);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC,
            nShow: SW_SHOWNORMAL.0,
            lpVerb: verb.as_ref().map(|v| PCWSTR(v.as_ptr())).unwrap_or(PCWSTR::null()),
            lpFile: PCWSTR(file.as_ptr()),
            lpDirectory: if directory.is_empty() { PCWSTR::null() } else { PCWSTR(directory.as_ptr()) },
            ..Default::default()
        };
        // SAFETY: the strings live until the call returns.
        unsafe { ShellExecuteExW(&mut info) }.is_ok()
    }

    /// platform_util::OpenPath: a folder with the "explore" verb (ui::win::OpenFolderViaShell),
    /// anything else with its default verb in its own folder (OpenFileViaShell). No
    /// SEE_MASK_FLAG_NO_UI: Windows shows its error box for a path that is not there.
    pub fn open_path(path: &str) -> String {
        let _com = Com::new();
        let opened = if std::path::Path::new(path).is_dir() { shell_execute(path, path, Some("explore")) } else { shell_execute(path, &dir_name(path), None) };
        if opened {
            String::new()
        } else {
            "Failed to open path".to_string()
        }
    }

    /// platform_util::OpenExternal: the URL quoted, ShellExecuteW "open".
    pub fn open_external(url: &str) -> Result<(), String> {
        let _com = Com::new();
        // GURL's spec: what the url crate makes of it (an address that does not parse is "").
        let spec = tauri::Url::parse(url).map(|u| u.to_string()).unwrap_or_default();
        let escaped = HSTRING::from(format!("\"{}\"", escape_external_handler_value(&spec)));
        // SAFETY: plain call with live strings.
        let result = unsafe { ShellExecuteW(None, &HSTRING::from("open"), &escaped, None, None, SW_SHOWNORMAL) };
        if result.0 as usize <= 32 {
            let error = windows::core::Error::from_thread();
            return Err(format!("Failed to open: {}", error.message()));
        }
        Ok(())
    }

    /// Electron's DeleteFileProgressSink: an item that would not go to the Recycle Bin (it would
    /// be deleted for good) stops the operation.
    #[implement(IFileOperationProgressSink)]
    struct DeleteFileProgressSink;

    #[allow(non_snake_case)]
    impl IFileOperationProgressSink_Impl for DeleteFileProgressSink_Impl {
        fn StartOperations(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn FinishOperations(&self, _: HRESULT) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreRenameItem(&self, _: u32, _: windows::core::Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }
        fn PostRenameItem(&self, _: u32, _: windows::core::Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: windows::core::Ref<IShellItem>) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreMoveItem(&self, _: u32, _: windows::core::Ref<IShellItem>, _: windows::core::Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }
        fn PostMoveItem(
            &self,
            _: u32,
            _: windows::core::Ref<IShellItem>,
            _: windows::core::Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: windows::core::Ref<IShellItem>,
        ) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreCopyItem(&self, _: u32, _: windows::core::Ref<IShellItem>, _: windows::core::Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }
        fn PostCopyItem(
            &self,
            _: u32,
            _: windows::core::Ref<IShellItem>,
            _: windows::core::Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: windows::core::Ref<IShellItem>,
        ) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreDeleteItem(&self, flags: u32, _: windows::core::Ref<IShellItem>) -> windows::core::Result<()> {
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE == 0 {
                return Err(E_ABORT.into());
            }
            Ok(())
        }
        fn PostDeleteItem(&self, _: u32, _: windows::core::Ref<IShellItem>, _: HRESULT, _: windows::core::Ref<IShellItem>) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreNewItem(&self, _: u32, _: windows::core::Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }
        fn PostNewItem(
            &self,
            _: u32,
            _: windows::core::Ref<IShellItem>,
            _: &PCWSTR,
            _: &PCWSTR,
            _: u32,
            _: HRESULT,
            _: windows::core::Ref<IShellItem>,
        ) -> windows::core::Result<()> {
            Ok(())
        }
        fn UpdateProgress(&self, _: u32, _: u32) -> windows::core::Result<()> {
            Ok(())
        }
        fn ResetTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn PauseTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn ResumeTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
    }

    /// platform_util::MoveItemToTrashWithError (`delete_on_fail` false), with its error texts.
    pub fn trash_item(path: &str) -> Result<(), String> {
        let _com = Com::new();
        // SAFETY: COM calls on this thread's apartment, with live arguments.
        unsafe {
            let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL).map_err(|_| "Failed to create FileOperation instance".to_string())?;
            operation
                .SetOperationFlags(FOF_NO_UI | FOFX_ADDUNDORECORD | FOF_NOERRORUI | FOF_SILENT | FOFX_SHOWELEVATIONPROMPT | FOFX_RECYCLEONDELETE)
                .map_err(|_| "Failed to set operation flags".to_string())?;
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None).map_err(|_| "Failed to parse path".to_string())?;
            let sink: IFileOperationProgressSink = DeleteFileProgressSink.into();
            operation.DeleteItem(&item, &sink).map_err(|_| "Failed to enqueue DeleteItem command".to_string())?;
            operation.PerformOperations().map_err(|_| "Failed to perform delete operation".to_string())?;
            let aborted = operation.GetAnyOperationsAborted().map_err(|_| "Failed to check operation status".to_string())?;
            if aborted.as_bool() {
                return Err("Operation was aborted".to_string());
            }
        }
        Ok(())
    }

    /// platform_util::ShowItemInFolder: the folder opened in Explorer with the item selected; when
    /// Windows says it cannot find it, the folder alone.
    pub fn show_item_in_folder(path: &str) {
        let _com = Com::new();
        let mut dir = dir_name(path);
        if !dir.ends_with('\\') && !dir.ends_with('/') {
            dir.push('\\');
        }
        // SAFETY: shell calls with live strings; the item lists are freed with CoTaskMemFree.
        unsafe {
            let parse = |name: &str| -> Option<*mut ITEMIDLIST> {
                let mut list = std::ptr::null_mut();
                SHParseDisplayName(&HSTRING::from(name), None, &mut list, 0, None).ok()?;
                (!list.is_null()).then_some(list)
            };
            let Some(dir_item) = parse(&dir) else { return };
            let Some(file_item) = parse(path) else {
                CoTaskMemFree(Some(dir_item as *const _));
                return;
            };
            let highlight = [file_item as *const ITEMIDLIST];
            if let Err(err) = SHOpenFolderAndSelectItems(dir_item, Some(&highlight), 0) {
                if err.code() == ERROR_FILE_NOT_FOUND.to_hresult() || err.code().0 == ERROR_FILE_NOT_FOUND.0 as i32 {
                    let _ = ShellExecuteW(Some(HWND::default()), &HSTRING::from("open"), &HSTRING::from(dir.as_str()), None, None, SW_SHOW);
                } else {
                    log::warn!("{path} could not be shown in its folder: {err}");
                }
            }
            CoTaskMemFree(Some(file_item as *const _));
            CoTaskMemFree(Some(dir_item as *const _));
        }
    }
}

/// macOS: Electron 34's shell/common/platform_util_mac.mm, through the same AppKit and Foundation
/// calls. Not compared with a running Electron (UNIX_BUILD.md).
#[cfg(target_os = "macos")]
mod platform {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSFileManager, NSString, NSURL};

    /// `OpenPath`: NSWorkspace `openURL:` of the path's file URL; "Invalid path" for a path that
    /// makes no URL (base::apple::FilePathToNSURL gives nil for an empty one).
    pub fn open_path(path: &str) -> Option<String> {
        if path.is_empty() {
            return Some("Invalid path".to_string());
        }
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        let opened = NSWorkspace::sharedWorkspace().openURL(&url);
        Some(if opened { String::new() } else { "Failed to open path".to_string() })
    }

    /// `OpenExternal`: the GURL's spec as an NSURL, opened by NSWorkspace; "Invalid URL" when it
    /// makes none, "Failed to open URL" when it does not open. (Electron asks with
    /// `openURL:configuration:completionHandler:` and its `activate` option, true by default; this
    /// is the call without a configuration, which activates the program too.)
    pub fn open_external(url: &str) -> Result<(), String> {
        let spec = tauri::Url::parse(url).map(|u| u.to_string()).unwrap_or_default();
        let Some(ns_url) = (!spec.is_empty()).then(|| NSURL::URLWithString(&NSString::from_str(&spec))).flatten() else {
            return Err("Invalid URL".to_string());
        };
        if NSWorkspace::sharedWorkspace().openURL(&ns_url) {
            Ok(())
        } else {
            Err("Failed to open URL".to_string())
        }
    }

    /// `PlatformTrashItem`: NSFileManager `trashItemAtURL:resultingItemURL:error:`; the error's
    /// `localizedDescription` is the rejection's text.
    pub fn trash_item(path: &str) -> Result<(), String> {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, None)
            .map_err(|err| err.localizedDescription().to_string())
    }

    /// `ShowItemInFolder`: a relative path made absolute (realpath), then NSWorkspace
    /// `selectFile:inFileViewerRootedAtPath:@""`; a failure is only logged.
    pub fn show_item_in_folder(path: &str) {
        let mut full = std::path::PathBuf::from(path);
        if !full.is_absolute() {
            full = std::fs::canonicalize(&full).unwrap_or_default();
        }
        let shown = NSWorkspace::sharedWorkspace()
            .selectFile_inFileViewerRootedAtPath(Some(&NSString::from_str(&full.to_string_lossy())), &NSString::from_str(""));
        if !shown {
            log::warn!("NSWorkspace failed to select file {}", full.display());
        }
    }
}

/// Linux: Electron 34's shell/common/platform_util_linux.cc (xdg-open, xdg-email and the trash
/// programs it starts). Not compared with a running Electron (UNIX_BUILD.md).
#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use std::process::Command;

    /// `XDGUtil`: the program with `MM_NOTTTY=1`; `None` when it could not be started (Electron
    /// then never calls back), else whether it ended with 0 and its exit code's description.
    fn xdg_util(argv: &[&str], working_directory: Option<&str>) -> Option<(bool, String)> {
        let mut command = Command::new(argv[0]);
        command.args(&argv[1..]).env("MM_NOTTTY", "1");
        if let Some(folder) = working_directory.filter(|folder| !folder.is_empty()) {
            command.current_dir(folder);
        }
        let status = command.status().ok()?;
        let code = status.code().unwrap_or(-1);
        Some((code == 0, error_description(code).to_string()))
    }

    /// `GetErrorDescription`: xdg-utils' exit codes.
    fn error_description(code: i32) -> &'static str {
        match code {
            1 => "Error in command line syntax",
            2 => "The item does not exist",
            3 => "A required tool could not be found",
            4 => "The action failed",
            _ => "",
        }
    }

    /// `OpenPath`: `xdg-open <path>` in the path's folder, waited for; the answer is its exit
    /// code's description ("" for 0). `None` when xdg-open could not be started: Electron's promise
    /// never settles then.
    pub fn open_path(path: &str) -> Option<String> {
        xdg_util(&["xdg-open", path], Some(&super::dir_name(path))).map(|(_, description)| description)
    }

    /// `OpenExternal`: `xdg-email <url>` for a mailto: address, else `xdg-open <url>`, not waited
    /// for; "Failed to open path" when it could not be started.
    pub fn open_external(url: &str) -> Result<(), String> {
        let spec = tauri::Url::parse(url).map(|u| u.to_string()).unwrap_or_default();
        let program = if spec.starts_with("mailto:") { "xdg-email" } else { "xdg-open" };
        match Command::new(program).arg(&spec).env("MM_NOTTTY", "1").spawn() {
            Ok(mut child) => {
                // EnsureProcessGetsReaped.
                std::thread::spawn(move || child.wait());
                Ok(())
            }
            Err(_) => Err("Failed to open path".to_string()),
        }
    }

    /// Chromium's `base::nix::GetDesktopEnvironment`, as far as it decides the trash program:
    /// `Some(true)` KDE 4 or 5, `Some(false)` KDE 3, `None` anything else (KDE 6 included).
    fn kde(env: &dyn Fn(&str) -> Option<String>) -> Option<bool> {
        if let Some(current) = env("XDG_CURRENT_DESKTOP") {
            for piece in current.split(':').map(str::trim).filter(|piece| !piece.is_empty()) {
                match piece {
                    "Unity" | "Deepin" | "GNOME" | "X-Cinnamon" | "Pantheon" | "XFCE" | "UKUI" | "LXQt" => return None,
                    "KDE" => {
                        return match env("KDE_SESSION_VERSION").as_deref() {
                            Some("5") => Some(true),
                            Some("6") => None,
                            _ => Some(true),
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(session) = env("DESKTOP_SESSION") {
            if session.contains("deepin") || session == "gnome" || session == "mate" {
                return None;
            }
            if session == "kde4" || session == "kde-plasma" {
                return Some(true);
            }
            if session == "kde" {
                return Some(env("KDE_SESSION_VERSION").is_some());
            }
            if session.contains("xfce") || session == "xubuntu" || session == "ukui" {
                return None;
            }
        }
        if env("GNOME_DESKTOP_SESSION_ID").is_some() {
            return None;
        }
        if env("KDE_FULL_SESSION").is_some() {
            return Some(env("KDE_SESSION_VERSION").is_some());
        }
        None
    }

    /// The trash program's command line (`MoveItemToTrash`): `ELECTRON_TRASH` names the method, else
    /// the desktop does.
    pub(super) fn trash_command(path: &str, env: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
        let method = env("ELECTRON_TRASH").unwrap_or_else(|| match kde(env) {
            Some(true) => "kioclient5".to_string(),
            Some(false) => "kioclient".to_string(),
            None => String::new(),
        });
        let path = path.to_string();
        match method.as_str() {
            "kioclient5" | "kioclient" => vec![method.clone(), "move".into(), path, "trash:/".into()],
            "trash-cli" => vec!["trash-put".into(), path],
            "gvfs-trash" => vec!["gvfs-trash".into(), path],
            _ => vec!["gio".into(), "trash".into(), path],
        }
    }

    /// `PlatformTrashItem`: the trash program waited for; anything but an exit code of 0 is
    /// "Failed to move item to trash".
    pub fn trash_item(path: &str) -> Result<(), String> {
        let argv = trash_command(path, &|name| std::env::var(name).ok());
        let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
        match xdg_util(&argv, None) {
            Some((true, _)) => Ok(()),
            _ => Err("Failed to move item to trash".to_string()),
        }
    }

    /// `ShowItemInFolder`. Electron asks the file manager over D-Bus (org.freedesktop.FileManager1
    /// `ShowItems`, else the portal's `OpenDirectory`), and opens the folder when that fails; here
    /// the folder is opened (UNIX_BUILD.md lists the D-Bus part as missing).
    pub fn show_item_in_folder(path: &str) {
        let _ = open::that_detached(std::path::Path::new(path).parent().unwrap_or(std::path::Path::new(path)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_s_text_is_escaped_as_chromium_escapes_it_for_a_handler() {
        assert_eq!(escape_external_handler_value("https://example.com/a?b=c&d=%20e#f"), "https://example.com/a?b=c&d=%20e#f");
        assert_eq!(escape_external_handler_value("a b\"c<d>e`f{g}h|i^j\\k"), "a%20b%22c%3Cd%3Ee%60f%7Bg%7Dh%7Ci%5Ej%5Ck");
        assert_eq!(escape_external_handler_value("é"), "%C3%A9");
    }

    /// platform_util_linux.cc `MoveItemToTrash`: ELECTRON_TRASH, else KDE's kioclient, else gio.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_trash_program_is_electrons_choice() {
        let run = |vars: &[(&str, &str)]| {
            let vars: Vec<(String, String)> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            platform::trash_command("/a b", &move |name| vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())).join(" ")
        };
        assert_eq!(run(&[]), "gio trash /a b");
        assert_eq!(run(&[("XDG_CURRENT_DESKTOP", "GNOME")]), "gio trash /a b");
        assert_eq!(run(&[("XDG_CURRENT_DESKTOP", "KDE"), ("KDE_SESSION_VERSION", "5")]), "kioclient5 move /a b trash:/");
        assert_eq!(run(&[("XDG_CURRENT_DESKTOP", "KDE")]), "kioclient5 move /a b trash:/");
        assert_eq!(run(&[("XDG_CURRENT_DESKTOP", "KDE"), ("KDE_SESSION_VERSION", "6")]), "gio trash /a b");
        assert_eq!(run(&[("XDG_CURRENT_DESKTOP", "ubuntu:GNOME")]), "gio trash /a b");
        assert_eq!(run(&[("DESKTOP_SESSION", "kde")]), "kioclient move /a b trash:/");
        assert_eq!(run(&[("KDE_FULL_SESSION", "true"), ("KDE_SESSION_VERSION", "4")]), "kioclient5 move /a b trash:/");
        assert_eq!(run(&[("ELECTRON_TRASH", "trash-cli"), ("XDG_CURRENT_DESKTOP", "KDE")]), "trash-put /a b");
        assert_eq!(run(&[("ELECTRON_TRASH", "gvfs-trash")]), "gvfs-trash /a b");
        assert_eq!(run(&[("ELECTRON_TRASH", "other")]), "gio trash /a b");
    }

    #[test]
    fn the_folder_of_a_path_is_base_s_dir_name() {
        assert_eq!(dir_name("no-such-relative-path"), ".");
        #[cfg(windows)]
        {
            assert_eq!(dir_name(r"C:\a\b.txt"), r"C:\a");
            assert_eq!(dir_name(r"C:\a\b\"), r"C:\a");
        }
    }

    /// The answers Electron 34 gave on this PC for paths that do not exist (tests/golden/
    /// host_services.probe.js `answers`). `openPath` is not run here: Windows' error box would wait
    /// for a click.
    #[cfg(windows)]
    #[tokio::test]
    async fn trash_item_fails_as_electron_does_for_a_path_that_is_not_there() {
        let missing = std::env::temp_dir().join("ppo-host22a-no-such-folder").join("no such file.txt");
        assert_eq!(trash_item(missing.to_string_lossy().into_owned()).await, Err("Failed to parse path".to_string()));
        assert_eq!(trash_item("no-such-relative-path-7f3a".to_string()).await, Err("Failed to parse path".to_string()));
        assert_eq!(trash_item(String::new()).await, Err("Failed to perform delete operation".to_string()));
    }

    /// A file of the test's own goes to the Recycle Bin (Electron resolves; the file is gone from
    /// its folder). Run by hand: it puts a file in the Recycle Bin of the PC.
    #[cfg(windows)]
    #[tokio::test]
    #[ignore]
    async fn trash_item_moves_a_file_to_the_recycle_bin() {
        let dir = std::env::temp_dir().join(format!("ppo-host22a-trash-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("trash me.txt");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(trash_item(file.to_string_lossy().into_owned()).await, Ok(()));
        assert!(!file.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
