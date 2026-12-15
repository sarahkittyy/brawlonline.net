//! What the page's bridge asks of the operating system directly (Electron's `shell`, and the
//! preload's own file checks): launcher/src/tauri/bridge/electron.ts.

use ppo_common::js_payload;
use ppo_common::js_value::JsValue;
use ppo_ipc::{IpcError, Registry};
use serde::Deserialize;

/// Endpoints that are this process's whatever `PPO_BACKEND` says: they act on the window itself,
/// which the old main process does not have.
pub fn owns(channel: &str) -> bool {
    WINDOW_CHANNELS.contains(&channel)
}

/// The launcher's endpoints that act on the window (main/setup.ts, main/app_scheme.ts), and main.ts's own
/// (`takeBrawlLinks`: the links arrive in this process).
const WINDOW_CHANNELS: &[&str] = &["takeLegacyLocalStorage", "showOpenDialog", "openInNewBrowserWindow", "onDragStart", "takeBrawlLinks"];

#[derive(Deserialize)]
struct PathArg {
    path: String,
}

#[derive(Deserialize)]
struct UrlArg {
    url: String,
}

/// An `openInNewBrowserWindow` the manager is to open: browser_window_manager.ts
/// `openInNewBrowserWindow(url)` with the page's value as it came.
pub struct WindowRequest {
    /// The value's text when it is text: the key of the open windows' Map. (A value of another
    /// type is a key no later call can give again: a clone is a new object, and no number,
    /// boolean or BigInt makes an address.)
    pub key: Option<String>,
    /// `new URL(url)`.
    pub address: tauri::Url,
    /// `hostname` of it: the window's partition is "temp:<hostname>".
    pub hostname: String,
    /// `String(url)`, what `win.loadURL(url)` is given (for a value that is not text, Electron's
    /// loadURL itself was not tried: no odd value of the payload goldens makes an address).
    pub text: String,
}

/// `({ url })` destructured (V8's errors for no payload and null), then `new URL(url)` on the
/// value's text (Node's "Invalid URL" TypeError).
pub fn window_request(wire: &serde_json::Value) -> Result<WindowRequest, IpcError> {
    let url = js_payload::destructure(&js_payload::of(wire), "url")?;
    let text = js_payload::string_of(&url);
    let address: tauri::Url = text.parse().map_err(|_| js_payload::type_error("Invalid URL"))?;
    let hostname = address.host_str().unwrap_or_default().to_string();
    let key = matches!(url, JsValue::String(_)).then(|| text.clone());
    Ok(WindowRequest { key, address, hostname, text })
}

/// utils/ipc.ts SuccessPayload.
#[derive(serde::Serialize)]
struct Success {
    success: bool,
}

pub fn register(registry: &mut Registry) {
    // main/app_scheme.ts LegacyLocalStorage: the preload asks this once per start, at app://launcher/,
    // for the localStorage to write into its empty storage: the Electron profile's at this web view
    // profile's first start, and a launcher before app://'s file:// one (legacy_storage.rs).
    registry.handle_sync("takeLegacyLocalStorage", || {
        Ok(match crate::window::app() {
            Some((_, host)) => crate::legacy_storage::take(&host.env.user_data_dir),
            None => serde_json::Value::Null,
        })
    });

    // main/setup.ts `ipc_showOpenDialog`: Electron's OpenDialogOptions in, `{ canceled, filePaths }` out.
    // Any value is taken as Electron's dialog.ts takes it (dialog::settings_of, with its TypeErrors).
    registry.handle_wire("showOpenDialog", |wire: serde_json::Value| async move {
        let settings = crate::dialog::settings_of(&js_payload::of(&wire))?;
        Ok(crate::dialog::show_open_dialog(settings.options()).await)
    });
    // main/setup.ts `ipc_openInNewBrowserWindow`: `({ url })` destructured, then the manager's
    // `new URL(url)` (window_request).
    registry.handle_wire("openInNewBrowserWindow", |wire: serde_json::Value| async move {
        let request = window_request(&wire)?;
        let Some((app, host)) = crate::window::app() else {
            return Err(IpcError::new("the launcher has not started"));
        };
        host.browser_windows.open(app, host, request).await?;
        Ok(Success { success: true })
    });
    // main/setup.ts `ipcMain.on("onDragStart", (event, files) => event.sender.startDrag({ files, icon }))`:
    // the files leave the window as a drag of files, which another program takes as dropped files.
    registry.on_send("onDragStart", |args| {
        let files: Vec<String> = args.first().and_then(|list| serde_json::from_value(list.clone()).ok()).unwrap_or_default();
        if let Some((app, _)) = crate::window::app() {
            crate::file_drag::start(app, files);
        }
    });
    // The bridge's own: Ctrl with the mouse wheel over the page (Electron's `zoom-changed`;
    // launcher/src/tauri/bridge/zoom_wheel.ts). `true` is towards bigger.
    registry.on_send("ppo:zoomWheel", |args| {
        if let Some(zoom_in) = args.first().and_then(|v| v.as_bool()) {
            if crate::window::control_is_held() {
                crate::window::zoom_wheel(zoom_in);
            }
        }
    });

    // The bridge's own (launcher/src/tauri/bridge/like_electron.ts): the window's rectangle as
    // Chromium gives it to the page (`screenX`, `outerWidth`...), a key the page left alone that may
    // be a menu's accelerator, and the page's first paint with something in it (`ready-to-show`).
    registry.handle_sync("ppo:windowRect", || Ok(crate::window::main_window_rect().map_or(serde_json::Value::Null, |rect| serde_json::json!(rect))));
    registry.on_send("ppo:menuKey", |args| {
        if let Some(key) = args.first().and_then(|key| serde_json::from_value::<crate::menu::PageKey>(key.clone()).ok()) {
            crate::window::menu_key(key);
        }
    });
    registry.on_send("ppo:firstPaint", |_| crate::window::first_paint());

    // The bridge's own: a File on its way to the web view (dropped_files.rs). The call itself does nothing.
    // On Linux and macOS it carries the File's name and size (linux/webview.rs, mac/webview.rs),
    // which give its path.
    registry.on_send(crate::dropped_files::POSTED_CHANNEL, |_args| {
        #[cfg(target_os = "linux")]
        if let Some((_, host)) = crate::window::app() {
            crate::linux::webview::file_posted(&_args, host);
        }
        #[cfg(target_os = "macos")]
        if let Some((_, host)) = crate::window::app() {
            crate::mac::webview::file_posted(&_args, host);
        }
    });

    // fs-extra's pathExists: `fs.access(path)`, false for any failure, a value that is not a path
    // among them (Node's ERR_INVALID_ARG_TYPE is a rejection there; own_channels.golden.js `pathExists`).
    registry.handle_wire("ppo:fs.pathExists", |wire: serde_json::Value| async move {
        Ok(match js_payload::prop(&js_payload::of(&wire), "path") {
            JsValue::String(path) => tokio::fs::metadata(&path).await.is_ok(),
            _ => false,
        })
    });
    // The preload's `shell` (preload.ts), the page's in Electron: the same calls as the main
    // process's shell (host/shell_ops.rs). openPath resolves to "" when the path opened, else to
    // the failure's text; openExternal rejects with it.
    registry.handle("ppo:shell.openPath", |arg: PathArg| async move { Ok(crate::host::shell_ops::open_path(arg.path).await) });
    registry.handle("ppo:shell.openExternal", |arg: UrlArg| async move {
        crate::host::shell_ops::open_external(arg.url).await.map_err(IpcError::new)
    });
    registry.handle("ppo:shell.showItemInFolder", |arg: PathArg| async move {
        crate::host::shell_ops::show_item_in_folder(&arg.path);
        Ok(())
    });
}

/// tests/golden/own_channels.json (own_channels.golden.js, run in Electron 34): main/setup.ts'
/// showOpenDialog and openInNewBrowserWindow given payloads of every odd shape, with Electron's real
/// dialog code before its native side (recorded there) and the real BrowserWindowManager before
/// its window (recorded there); fs-extra's pathExists given every kind of value.
#[cfg(test)]
mod golden {
    use super::*;
    use serde_json::{json, Value};

    fn golden() -> Value {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/own_channels.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn steps(channel: &str) -> Vec<Value> {
        golden()["channels"].as_array().unwrap().iter().filter(|step| step["channel"] == channel).cloned().collect()
    }

    /// What the page gets after the handler answered: the bridge's hash of the payload can still
    /// reject (utils/ipc.ts' JSON.stringify), else the answer.
    fn after_hash(payload: &JsValue, answer: Value) -> Value {
        match js_payload::json_failure(payload) {
            Some(err) => json!({ "error": err.js_string() }),
            None => json!({ "result": answer }),
        }
    }

    fn expected(step: &Value) -> Value {
        match step.get("error") {
            Some(error) => json!({ "error": error }),
            None => json!({ "result": step["result"] }),
        }
    }

    #[test]
    fn show_open_dialog_takes_any_payload_as_electrons_dialog_does() {
        let steps = steps("showOpenDialog");
        assert_eq!(steps.len(), 156);
        for step in &steps {
            let name = step["name"].as_str().unwrap();
            let payload = js_payload::of(&step["payload"]);
            let asked = step["dialog"].as_array().cloned().unwrap_or_default();
            let got = match crate::dialog::settings_of(&payload) {
                Err(err) => {
                    assert!(asked.is_empty(), "{name}: Electron asked for a dialog");
                    json!({ "error": err.js_string() })
                }
                Ok(settings) => {
                    assert_eq!(asked.len(), 1, "{name}: Electron asked for no dialog");
                    ppo_common::assert_json_eq!(settings.to_wire(), asked[0], "{name}");
                    // (The recorder's answer: a cancelled dialog.)
                    after_hash(&payload, serde_json::to_value(crate::dialog::OpenDialogReturn::chosen(Vec::new())).unwrap())
                }
            };
            ppo_common::assert_json_eq!(got, expected(step), "{name}");
        }
    }

    #[test]
    fn open_in_new_browser_window_takes_any_payload_as_the_manager_does() {
        let steps = steps("openInNewBrowserWindow");
        assert_eq!(steps.len(), 40);
        for step in &steps {
            let name = step["name"].as_str().unwrap();
            let payload = js_payload::of(&step["payload"]);
            let windows = step["windows"].as_array().cloned().unwrap_or_default();
            let got = match window_request(&step["payload"]) {
                Err(err) => {
                    assert!(windows.is_empty(), "{name}: Electron made a window");
                    json!({ "error": err.js_string() })
                }
                Ok(request) => {
                    assert_eq!(windows.len(), 1, "{name}: Electron made no window");
                    let window = &windows[0];
                    assert_eq!(window["partition"], format!("temp:{}", request.hostname), "{name}");
                    assert_eq!((window["width"].as_f64(), window["height"].as_f64()), (Some(960.0), Some(540.0)), "{name}");
                    let url = js_payload::prop(&payload, "url");
                    match &request.key {
                        // The manager loads the address as it came, and keys the window by it.
                        Some(key) => assert_eq!(window["loaded"], json!([key]), "{name}"),
                        // A value that is not text is handed on as it came (here its text is loaded).
                        None => {
                            assert_eq!(window["loaded"], json!([url.to_wire()]), "{name}");
                            assert_eq!(request.text, js_payload::string_of(&url), "{name}");
                        }
                    }
                    after_hash(&payload, json!({ "success": true }))
                }
            };
            ppo_common::assert_json_eq!(got, expected(step), "{name}");
        }
    }

    #[test]
    fn path_exists_is_false_for_any_value_that_is_not_a_path_there() {
        let golden = golden();
        let scratch = std::env::temp_dir().join(format!("ppo-own-channels-{}", std::process::id()));
        let there = golden["pathExists"]["there"].as_str().unwrap().replace("<scratch>", scratch.to_str().unwrap());
        std::fs::create_dir_all(&there).unwrap();
        let mut registry = Registry::new();
        register(&mut registry);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let steps = golden["pathExists"]["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 21);
        for step in steps {
            let name = step["name"].as_str().unwrap();
            // The bridge's pathExists(target) sends `{ path: target }` (undefined for none).
            let value = match &step["value"] {
                Value::String(text) if text == "missing" && name == "missing" => json!({ "$ppo": "undefined" }),
                Value::String(text) => Value::String(text.replace("<scratch>", scratch.to_str().unwrap())),
                other => other.clone(),
            };
            let answer = runtime.block_on(registry.invoke("ppo:fs.pathExists", json!({ "path": value })).unwrap());
            assert_eq!(answer.ok(), Some(step["result"].clone()), "{name}");
        }
        std::fs::remove_dir_all(&scratch).unwrap();
    }
}
