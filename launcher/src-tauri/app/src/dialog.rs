//! The file dialog (`dialog.showOpenDialog` in the Electron launcher: main/setup.ts
//! `ipc_showOpenDialog`, and the menu's Open).
//!
//! Electron's options in, `{ canceled, filePaths }` out. As in the Electron launcher the dialog
//! is given no window: it is a window of its own, and the launcher's stays usable behind it.

use serde::{Deserialize, Serialize};

/// Electron's `FileFilter`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FileFilter {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub extensions: Vec<String>,
}

/// Electron's `OpenDialogOptions`, the fields its Windows, macOS and Linux dialogs read.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OpenDialogOptions {
    pub title: Option<String>,
    pub default_path: Option<String>,
    pub button_label: Option<String>,
    pub filters: Vec<FileFilter>,
    /// "openFile", "openDirectory", "multiSelections", "showHiddenFiles", "promptToCreate",
    /// "dontAddToRecent" (and macOS's, which are not read here). None given is `["openFile"]`.
    pub properties: Vec<String>,
    /// macOS: the text above the dialog's buttons.
    pub message: Option<String>,
}

impl OpenDialogOptions {
    fn has(&self, property: &str) -> bool {
        self.properties.iter().any(|p| p == property)
    }
}

/// Electron's `OpenDialogReturnValue`, as main/setup.ts answers it: `{ canceled, filePaths }`.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OpenDialogReturn {
    pub canceled: bool,
    pub file_paths: Vec<String>,
}

impl OpenDialogReturn {
    fn chosen(file_paths: Vec<String>) -> Self {
        Self { canceled: file_paths.is_empty(), file_paths }
    }
}

/// A filter's endings as the dialog's pattern: `["zip", "7z"]` is "*.zip;*.7z" (Electron's
/// `ConvertFilters`; an ending of "*" is "*.*", every file).
#[cfg_attr(not(windows), allow(dead_code))]
fn filter_spec(filter: &FileFilter) -> String {
    filter.extensions.iter().map(|ending| format!("*.{ending}")).collect::<Vec<_>>().join(";")
}

/// Shows the dialog and waits for the player. Never fails: a dialog that cannot be shown is a
/// cancelled one, as in Electron.
pub async fn show_open_dialog(options: OpenDialogOptions) -> OpenDialogReturn {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // A thread of its own, as Electron gives each dialog: it runs the dialog's own message loop.
    let started = std::thread::Builder::new().name("file-dialog".into()).spawn(move || {
        let _ = tx.send(platform::show(&options));
    });
    match started {
        Ok(_) => rx.await.unwrap_or(OpenDialogReturn { canceled: true, file_paths: Vec::new() }),
        Err(_) => OpenDialogReturn { canceled: true, file_paths: Vec::new() },
    }
}

/// Electron's shell/browser/ui/file_dialog_win.cc `ShowOpenDialogSync`, call for call.
#[cfg(windows)]
mod platform {
    use super::{filter_spec, OpenDialogOptions, OpenDialogReturn};
    use std::path::Path;
    use windows::core::{Result, HSTRING, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, FOS_ALLOWMULTISELECT, FOS_CREATEPROMPT,
        FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_FORCESHOWHIDDEN, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
    };

    pub fn show(options: &OpenDialogOptions) -> OpenDialogReturn {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let paths = ask(options).unwrap_or_default();
            CoUninitialize();
            OpenDialogReturn::chosen(paths)
        }
    }

    unsafe fn ask(options: &OpenDialogOptions) -> Result<Vec<String>> {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let mut flags = FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST;
        if options.has("openDirectory") {
            flags |= FOS_PICKFOLDERS;
        }
        if options.has("multiSelections") {
            flags |= FOS_ALLOWMULTISELECT;
        }
        if options.has("showHiddenFiles") {
            flags |= FOS_FORCESHOWHIDDEN;
        }
        if options.has("promptToCreate") {
            flags |= FOS_CREATEPROMPT;
        }
        if options.has("dontAddToRecent") {
            flags |= FOS_DONTADDTORECENT;
        }
        dialog.SetOptions(flags)?;

        // `ApplySettings`: the default path's last part is the name typed in, unless it is a folder.
        let default_path = options.default_path.as_deref().unwrap_or_default();
        let is_folder = !default_path.is_empty() && Path::new(default_path).is_dir();
        let file_part = if is_folder {
            String::new()
        } else {
            Path::new(default_path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        };
        dialog.SetFileName(&HSTRING::from(file_part))?;
        if let Some(title) = options.title.as_deref().filter(|t| !t.is_empty()) {
            dialog.SetTitle(&HSTRING::from(title))?;
        }
        if let Some(label) = options.button_label.as_deref().filter(|l| !l.is_empty()) {
            dialog.SetOkButtonLabel(&HSTRING::from(label))?;
        }
        let names: Vec<HSTRING> = options.filters.iter().map(|f| HSTRING::from(f.name.as_str())).collect();
        let specs: Vec<HSTRING> = options.filters.iter().map(|f| HSTRING::from(filter_spec(f))).collect();
        let filters: Vec<COMDLG_FILTERSPEC> = names
            .iter()
            .zip(&specs)
            .map(|(name, spec)| COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(spec.as_ptr()) })
            .collect();
        if !filters.is_empty() {
            dialog.SetFileTypes(&filters)?;
            // The first filter that is not "every file" is the one shown, and gives the dialog its
            // ending, so that the name follows the type picked.
            if let Some(index) = specs.iter().position(|spec| *spec != "*.*") {
                dialog.SetFileTypeIndex(index as u32 + 1)?;
                dialog.SetDefaultExtension(&specs[index])?;
            }
        }
        if Path::new(default_path).is_absolute() {
            // `SetDefaultFolder`: the folder itself, or the file's.
            let folder = if is_folder {
                default_path.to_string()
            } else {
                Path::new(default_path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
            };
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(folder), None) {
                dialog.SetFolder(&item)?;
            }
        }

        // No window given: `dialog.showOpenDialog(options)`.
        dialog.Show(None)?;
        let chosen = dialog.GetResults()?;
        let mut paths = Vec::new();
        for index in 0..chosen.GetCount()? {
            let name = chosen.GetItemAt(index)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            paths.push(name.to_string().unwrap_or_default());
            CoTaskMemFree(Some(name.0 as _));
        }
        Ok(paths)
    }
}

/// macOS and Linux: the system's dialog through `rfd`. Not run yet on either (PORT_NOTES.md).
#[cfg(not(windows))]
mod platform {
    use super::{OpenDialogOptions, OpenDialogReturn};
    use std::path::Path;

    pub fn show(options: &OpenDialogOptions) -> OpenDialogReturn {
        let mut dialog = rfd::FileDialog::new();
        if let Some(title) = options.title.as_deref().filter(|t| !t.is_empty()) {
            dialog = dialog.set_title(title);
        }
        if let Some(default_path) = options.default_path.as_deref().filter(|p| !p.is_empty()) {
            let path = Path::new(default_path);
            if path.is_dir() {
                dialog = dialog.set_directory(path);
            } else {
                if let Some(folder) = path.parent().filter(|p| p.is_absolute()) {
                    dialog = dialog.set_directory(folder);
                }
                if let Some(name) = path.file_name() {
                    dialog = dialog.set_file_name(name.to_string_lossy());
                }
            }
        }
        for filter in &options.filters {
            let endings: Vec<&str> = filter.extensions.iter().map(String::as_str).collect();
            dialog = dialog.add_filter(filter.name.as_str(), &endings);
        }
        // `buttonLabel` and `message` have no counterpart in rfd.
        let paths = match (options.has("openDirectory"), options.has("multiSelections")) {
            (true, true) => dialog.pick_folders().unwrap_or_default(),
            (true, false) => dialog.pick_folder().into_iter().collect(),
            (false, true) => dialog.pick_files().unwrap_or_default(),
            (false, false) => dialog.pick_file().into_iter().collect(),
        };
        OpenDialogReturn::chosen(paths.into_iter().map(|p| p.to_string_lossy().into_owned()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_read_as_electron_writes_them() {
        let options: OpenDialogOptions = serde_json::from_value(serde_json::json!({
            "title": "Pick a disc",
            "defaultPath": "C:\\Games",
            "buttonLabel": "Use",
            "filters": [{ "name": "Discs", "extensions": ["iso", "wbfs"] }, { "name": "All Files", "extensions": ["*"] }],
            "properties": ["openFile", "multiSelections"],
            "securityScopedBookmarks": true,
        }))
        .unwrap();
        assert_eq!(options.title.as_deref(), Some("Pick a disc"));
        assert_eq!(options.default_path.as_deref(), Some("C:\\Games"));
        assert_eq!(options.button_label.as_deref(), Some("Use"));
        assert!(options.has("multiSelections") && !options.has("openDirectory"));
        assert_eq!(filter_spec(&options.filters[0]), "*.iso;*.wbfs");
        assert_eq!(filter_spec(&options.filters[1]), "*.*");
        // No options at all: an open-file dialog.
        let none: OpenDialogOptions = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(none.properties.is_empty() && none.filters.is_empty());
    }

    #[test]
    fn the_answer_reads_as_setup_ts_writes_it() {
        let cancelled = serde_json::to_string(&OpenDialogReturn::chosen(Vec::new())).unwrap();
        assert_eq!(cancelled, r#"{"canceled":true,"filePaths":[]}"#);
        let picked = serde_json::to_string(&OpenDialogReturn::chosen(vec!["C:\\a.iso".into()])).unwrap();
        assert_eq!(picked, r#"{"canceled":false,"filePaths":["C:\\a.iso"]}"#);
    }
}
