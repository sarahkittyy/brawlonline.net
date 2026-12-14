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
//! delete operation". macOS and Linux: the `open` crate (`open`, `xdg-open`) and a plain
//! rename into the trash folder are not Electron's (NSWorkspace, GIO): not built, not compared.

use std::path::Path;

/// `shell.openPath(path)`: "" when it opened, else the failure's text. Waits as long as Windows'
/// error box stays open, as Electron's promise does.
pub async fn open_path(path: String) -> String {
    tokio::task::spawn_blocking(move || platform::open_path(&path)).await.unwrap_or_else(|_| "Failed to open path".to_string())
}

/// `shell.openPath(path)` on this thread (the update engine's, which does not wait for it).
pub fn open_path_now(path: &str) -> String {
    platform::open_path(path)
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

#[cfg(not(windows))]
mod platform {
    // Not built, not compared with Electron (NSWorkspace on macOS, GIO and xdg-open on Linux).

    pub fn open_path(path: &str) -> String {
        if !std::path::Path::new(path).exists() {
            return format!("Failed to open path");
        }
        match open::that_detached(path) {
            Ok(()) => String::new(),
            Err(_) => "Failed to open path".to_string(),
        }
    }

    pub fn open_external(url: &str) -> Result<(), String> {
        open::that_detached(url).map_err(|err| err.to_string())
    }

    pub fn trash_item(path: &str) -> Result<(), String> {
        let _ = path;
        Err("Failed to move item to trash".to_string())
    }

    pub fn show_item_in_folder(path: &str) {
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
        #[cfg(not(target_os = "macos"))]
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
