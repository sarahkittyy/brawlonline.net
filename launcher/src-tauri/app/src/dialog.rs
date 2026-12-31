//! The file dialog (the `showOpenDialog` endpoint, and the menu's Open).
//!
//! The page's `OpenDialogOptions` in (src/main/types.ts, the type the endpoint is declared with in
//! src/main/ipc.ts), `{ canceled, filePaths }` out. The dialog is given no window:
//! it is a window of its own, and the launcher's stays usable behind it. On Windows it is the
//! system's `IFileOpenDialog`, set up as Chromium's file_dialog_win.cc sets it up; on Linux GTK's
//! chooser (linux/dialogs.rs); on macOS `rfd`'s.

use ppo_common::js_payload;
use ppo_common::js_value::JsValue;
use ppo_ipc::IpcError;
use serde::{Deserialize, Serialize};

/// A filter of the options: a name and its endings.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FileFilter {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub extensions: Vec<String>,
}

/// The options, the fields the Windows, macOS and Linux dialogs read.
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

/// The bit of each name in `properties` (matched as the table's own keys only: "constructor" is
/// none of them).
const OPEN_FILE_PROPERTIES: &[(&str, u32)] = &[
    ("openFile", 1),
    ("openDirectory", 2),
    ("multiSelections", 4),
    ("showHiddenFiles", 8),
    ("createDirectory", 16),
    ("promptToCreate", 32),
    ("noResolveAliases", 64),
    ("treatPackageAsDirectory", 128),
    ("dontAddToRecent", 256),
];

/// The dialog's settings worked out from any value at all as options (the page's payload, as the
/// structured clone gave it).
#[derive(Debug, Clone)]
pub struct DialogSettings {
    pub title: String,
    pub button_label: String,
    pub default_path: String,
    /// Passed on as it came (only undefined is `[]`).
    pub filters: JsValue,
    pub message: String,
    /// Passed on as it came (undefined is false).
    pub security_scoped_bookmarks: JsValue,
    /// The first argument when it is falsy (`window && ...` keeps it), else null.
    pub window: JsValue,
    /// The bits of the names in `properties`.
    pub properties: u32,
}

/// The endpoint's rules for its payload: a truthy payload is the options whatever its type (a
/// number or a text is options with every field at its default, title ""); a falsy one (none,
/// null, NaN, 0n) is `{ title: 'Open', properties: ['openFile'] }`; the fields are destructured with
/// their defaults and checked in this order, each failure a TypeError: `properties` not a list,
/// then title, button label, default path, message not text. `filters` and
/// `securityScopedBookmarks` are passed on as they came. (tests/golden/own_channels.json holds the
/// answers for every odd payload: `shell.rs` tests.)
pub fn settings_of(payload: &JsValue) -> Result<DialogSettings, IpcError> {
    let (window, options) = if js_payload::truthy(payload) { (JsValue::Null, Some(payload)) } else { (payload.clone(), None) };
    let window = if window.is_undefined() { JsValue::Null } else { window };
    let field = |key: &str| options.map_or(JsValue::Undefined, |options| js_payload::prop(options, key));
    let (title, properties) = match options {
        Some(_) => (field("title"), field("properties")),
        None => (JsValue::String("Open".into()), JsValue::Array(vec![JsValue::String("openFile".into())])),
    };
    let or = |v: JsValue, default: JsValue| js_payload::or_default(v, default);
    let button_label = or(field("buttonLabel"), JsValue::String(String::new()));
    let default_path = or(field("defaultPath"), JsValue::String(String::new()));
    let filters = or(field("filters"), JsValue::Array(Vec::new()));
    let properties = or(properties, JsValue::Array(vec![JsValue::String("openFile".into())]));
    let title = or(title, JsValue::String(String::new()));
    let message = or(field("message"), JsValue::String(String::new()));
    let security_scoped_bookmarks = or(field("securityScopedBookmarks"), JsValue::Bool(false));

    let JsValue::Array(items) = &properties else {
        return Err(js_payload::type_error("Properties must be an array"));
    };
    let mut bits = 0;
    for item in items {
        // The item as a property key.
        let key = js_payload::string_of(item);
        if let Some((_, bit)) = OPEN_FILE_PROPERTIES.iter().find(|(name, _)| *name == key) {
            bits |= bit;
        }
    }
    let text = |v: JsValue, error: &str| match v {
        JsValue::String(s) => Ok(s),
        _ => Err(js_payload::type_error(error)),
    };
    Ok(DialogSettings {
        title: text(title, "Title must be a string")?,
        button_label: text(button_label, "Button label must be a string")?,
        default_path: text(default_path, "Default path must be a string")?,
        message: text(message, "Message must be a string")?,
        filters,
        security_scoped_bookmarks,
        window,
        properties: bits,
    })
}

impl DialogSettings {
    /// What the native side reads of them: what converts is taken and the rest left at its
    /// default: `filters` that are not a list of objects are none, a filter's `name` that is not
    /// text is "" and its `extensions` that are not a list of texts none.
    pub fn options(&self) -> OpenDialogOptions {
        let filters = match &self.filters {
            JsValue::Array(items) if items.iter().all(|item| matches!(item, JsValue::Object(_))) => items
                .iter()
                .map(|item| FileFilter {
                    name: match js_payload::prop(item, "name") {
                        JsValue::String(name) => name,
                        _ => String::new(),
                    },
                    extensions: match js_payload::prop(item, "extensions") {
                        JsValue::Array(endings) if endings.iter().all(|e| matches!(e, JsValue::String(_))) => {
                            endings.into_iter().filter_map(|e| if let JsValue::String(e) = e { Some(e) } else { None }).collect()
                        }
                        _ => Vec::new(),
                    },
                })
                .collect(),
            _ => Vec::new(),
        };
        let some = |text: &str| if text.is_empty() { None } else { Some(text.to_string()) };
        OpenDialogOptions {
            title: some(&self.title),
            default_path: some(&self.default_path),
            button_label: some(&self.button_label),
            filters,
            properties: OPEN_FILE_PROPERTIES.iter().filter(|(_, bit)| self.properties & bit != 0).map(|(name, _)| name.to_string()).collect(),
            message: some(&self.message),
        }
    }

    /// The settings in the bridge's form (for the tests against the recorded answers).
    #[cfg(test)]
    pub fn to_wire(&self) -> serde_json::Value {
        serde_json::json!({
            "title": self.title,
            "buttonLabel": self.button_label,
            "defaultPath": self.default_path,
            "filters": self.filters.to_wire(),
            "message": self.message,
            "securityScopedBookmarks": self.security_scoped_bookmarks.to_wire(),
            "window": self.window.to_wire(),
            "properties": self.properties,
        })
    }
}

/// The endpoint's answer: `{ canceled, filePaths }`.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OpenDialogReturn {
    pub canceled: bool,
    pub file_paths: Vec<String>,
}

impl OpenDialogReturn {
    pub(crate) fn chosen(file_paths: Vec<String>) -> Self {
        Self { canceled: file_paths.is_empty(), file_paths }
    }
}

/// A filter's endings as the dialog's pattern: `["zip", "7z"]` is "*.zip;*.7z" (an ending of "*" is
/// "*.*", every file).
#[cfg_attr(not(windows), allow(dead_code))]
fn filter_spec(filter: &FileFilter) -> String {
    filter.extensions.iter().map(|ending| format!("*.{ending}")).collect::<Vec<_>>().join(";")
}

/// Shows the dialog and waits for the player. Never fails: a dialog that cannot be shown is a
/// cancelled one.
pub async fn show_open_dialog(options: OpenDialogOptions) -> OpenDialogReturn {
    // Linux: GTK's chooser on its own thread's loop (linux/dialogs.rs).
    #[cfg(target_os = "linux")]
    {
        let request = crate::linux::dialogs::OpenRequest {
            title: options.title.clone().filter(|t| !t.is_empty()),
            default_path: options.default_path.clone(),
            button_label: options.button_label.clone().filter(|l| !l.is_empty()),
            filters: options.filters.iter().map(|f| (f.name.clone(), f.extensions.clone())).collect(),
            directory: options.has("openDirectory"),
            multiple: options.has("multiSelections"),
            show_hidden: options.has("showHiddenFiles"),
        };
        return OpenDialogReturn::chosen(crate::linux::dialogs::open_dialog(request).await);
    }
    #[allow(unreachable_code)]
    let (tx, rx) = tokio::sync::oneshot::channel();
    // A thread of its own for each dialog: it runs the dialog's own message loop.
    let started = std::thread::Builder::new().name("file-dialog".into()).spawn(move || {
        let _ = tx.send(platform::show(&options));
    });
    match started {
        Ok(_) => rx.await.unwrap_or(OpenDialogReturn { canceled: true, file_paths: Vec::new() }),
        Err(_) => OpenDialogReturn { canceled: true, file_paths: Vec::new() },
    }
}

/// Windows: `IFileOpenDialog`, set up call for call as Chromium's file_dialog_win.cc
/// `ShowOpenDialogSync` sets it up.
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
        // (A shell folder, "::{...}", is no path: "This PC".)
        let is_shell_folder = default_path.starts_with("::{");
        let is_folder = is_shell_folder || (!default_path.is_empty() && ppo_common::fs_stat::is_dir(default_path));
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
        if is_shell_folder || Path::new(default_path).is_absolute() {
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

        // No owner window.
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

/// macOS: the system's dialog through `rfd` (Linux has returned above, through GTK).
#[cfg(not(windows))]
mod platform {
    use super::{OpenDialogOptions, OpenDialogReturn};
    use std::path::Path;

    pub fn show(options: &OpenDialogOptions) -> OpenDialogReturn {
        let mut dialog = rfd::FileDialog::new();
        // (Shown as the panel's message, above the files.)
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
    fn options_are_read_from_the_pages_payload() {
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

    /// Opens the Wii page's dialog on the screen, to look at (`--ignored`).
    #[test]
    #[ignore = "waits for a person"]
    fn the_sd_card_dialog_on_the_screen() {
        let answer = platform::show(&OpenDialogOptions {
            title: Some("Choose your SD card".into()),
            button_label: Some("Make SD card".into()),
            default_path: Some(if cfg!(windows) { "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}" } else { "/Volumes" }.into()),
            properties: vec!["openDirectory".into()],
            ..Default::default()
        });
        println!("{answer:?}");
    }

    #[test]
    fn the_answer_is_canceled_and_file_paths() {
        let cancelled = serde_json::to_string(&OpenDialogReturn::chosen(Vec::new())).unwrap();
        assert_eq!(cancelled, r#"{"canceled":true,"filePaths":[]}"#);
        let picked = serde_json::to_string(&OpenDialogReturn::chosen(vec!["C:\\a.iso".into()])).unwrap();
        assert_eq!(picked, r#"{"canceled":false,"filePaths":["C:\\a.iso"]}"#);
    }
}
