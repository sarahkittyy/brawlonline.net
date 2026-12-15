//! Electron's `dialog.showSaveDialog({ defaultPath, filters })` with no window, as main/setup.ts's
//! `downloadLogs` asks it (`ppo-main`'s `AppForMain::show_save_dialog`).
//!
//! Windows: shell/browser/ui/file_dialog_win.cc `ShowSaveDialogSync` call for call (an
//! IFileSaveDialog with FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST and FOS_OVERWRITEPROMPT; the default
//! path's name typed in and its folder opened; the filters, the first that is not "every file"
//! picked with its ending as the default one), as dialog.rs does for the open dialog. Not compared
//! with Electron's on screen (the open dialog was, `tools/parity/dialog.mjs`). macOS and Linux:
//! `rfd` (not built).

use ppo_main::setup::{SaveDialogOptions, SaveDialogResult};

/// Shows the dialog and waits. A dialog that cannot be shown is a cancelled one.
pub async fn show_save_dialog(options: SaveDialogOptions) -> SaveDialogResult {
    show(options, None, 0).await
}

/// The dialog Electron asks where a download goes with (webview_windows.rs `save_downloads`): its
/// title the download's address, over the window `owner` (an HWND), which it holds until closed.
#[cfg(windows)]
pub async fn show_download_dialog(options: SaveDialogOptions, title: String, owner: isize) -> SaveDialogResult {
    show(options, Some(title), owner).await
}

async fn show(options: SaveDialogOptions, title: Option<String>, owner: isize) -> SaveDialogResult {
    // Linux: GTK's chooser (linux/dialogs.rs).
    #[cfg(target_os = "linux")]
    {
        let _ = owner;
        let path = crate::linux::dialogs::save_dialog(&options, title.as_deref()).await;
        return SaveDialogResult { canceled: path.is_none(), file_path: path };
    }
    #[allow(unreachable_code)]
    let (tx, rx) = tokio::sync::oneshot::channel();
    let started = std::thread::Builder::new().name("file-dialog".into()).spawn(move || {
        let _ = tx.send(platform::show(&options, title.as_deref(), owner));
    });
    let path = match started {
        Ok(_) => rx.await.ok().flatten(),
        Err(_) => None,
    };
    SaveDialogResult { canceled: path.is_none(), file_path: path }
}

/// A filter's endings as the dialog's pattern ("*.zip;*.7z").
#[cfg_attr(not(windows), allow(dead_code))]
fn filter_spec(extensions: &[String]) -> String {
    extensions.iter().map(|ending| format!("*.{ending}")).collect::<Vec<_>>().join(";")
}

#[cfg(windows)]
mod platform {
    use super::filter_spec;
    use ppo_main::setup::SaveDialogOptions;
    use std::path::Path;
    use windows::core::{Result, HSTRING, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FileSaveDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, SIGDN_FILESYSPATH,
    };

    pub fn show(options: &SaveDialogOptions, title: Option<&str>, owner: isize) -> Option<String> {
        // SAFETY: COM on this thread of its own, paired with CoUninitialize.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let path = ask(options, title, owner).ok().flatten();
            CoUninitialize();
            path
        }
    }

    unsafe fn ask(options: &SaveDialogOptions, title: Option<&str>, owner: isize) -> Result<Option<String>> {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_OVERWRITEPROMPT)?;
        if let Some(title) = title {
            dialog.SetTitle(&HSTRING::from(title))?;
        }
        let default_path = options.default_path.as_str();
        let is_folder = !default_path.is_empty() && Path::new(default_path).is_dir();
        let file_part = if is_folder { String::new() } else { Path::new(default_path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() };
        dialog.SetFileName(&HSTRING::from(file_part))?;
        let names: Vec<HSTRING> = options.filters.iter().map(|(name, _)| HSTRING::from(name.as_str())).collect();
        let specs: Vec<HSTRING> = options.filters.iter().map(|(_, endings)| HSTRING::from(filter_spec(endings))).collect();
        let filters: Vec<COMDLG_FILTERSPEC> =
            names.iter().zip(&specs).map(|(name, spec)| COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(spec.as_ptr()) }).collect();
        if !filters.is_empty() {
            dialog.SetFileTypes(&filters)?;
            if let Some(index) = specs.iter().position(|spec| *spec != "*.*") {
                dialog.SetFileTypeIndex(index as u32 + 1)?;
                dialog.SetDefaultExtension(&specs[index])?;
            }
        }
        if Path::new(default_path).is_absolute() {
            let folder = if is_folder { default_path.to_string() } else { Path::new(default_path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default() };
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(folder), None) {
                dialog.SetFolder(&item)?;
            }
        }
        let owner = (owner != 0).then(|| windows::Win32::Foundation::HWND(owner as *mut std::ffi::c_void));
        if dialog.Show(owner).is_err() {
            return Ok(None);
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = name.to_string().unwrap_or_default();
        CoTaskMemFree(Some(name.0 as _));
        Ok(Some(path))
    }
}

#[cfg(not(windows))]
mod platform {
    use ppo_main::setup::SaveDialogOptions;
    use std::path::Path;

    pub fn show(options: &SaveDialogOptions, title: Option<&str>, _owner: isize) -> Option<String> {
        let mut dialog = rfd::FileDialog::new();
        if let Some(title) = title {
            dialog = dialog.set_title(title);
        }
        let path = Path::new(&options.default_path);
        if let Some(folder) = path.parent().filter(|p| p.is_absolute()) {
            dialog = dialog.set_directory(folder);
        }
        if let Some(name) = path.file_name() {
            dialog = dialog.set_file_name(name.to_string_lossy());
        }
        for (name, endings) in &options.filters {
            let endings: Vec<&str> = endings.iter().map(String::as_str).collect();
            dialog = dialog.add_filter(name.as_str(), &endings);
        }
        dialog.save_file().map(|p| p.to_string_lossy().into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_is_the_dialog_s_pattern() {
        assert_eq!(filter_spec(&["zip".to_string()]), "*.zip");
        assert_eq!(filter_spec(&["zip".to_string(), "7z".to_string()]), "*.zip;*.7z");
    }
}
