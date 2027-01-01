//! The channels the app answers itself: the page's own (`takeLegacyLocalStorage`,
//! `showOpenDialog`, `openInNewBrowserWindow`, `onDragStart`) and the bridge's (`ppo:*`: the zoom
//! wheel, the window's rectangle, menu keys, the first paint, dropped files, `shell` and
//! `pathExists` of `window.launcher`; src/tauri/bridge).

use ppo_common::js_payload;
use ppo_common::js_value::JsValue;
use ppo_ipc::{IpcError, Registry};
use serde::Deserialize;

#[derive(Deserialize)]
struct PathArg {
    path: String,
}

#[derive(Deserialize)]
struct UrlArg {
    url: String,
}

/// An `openInNewBrowserWindow` the window manager (browser_windows.rs) is to open, from the page's
/// value as it came.
pub struct WindowRequest {
    /// The value's text when it is text: the key of the open windows' Map. (A value of another
    /// type is a key no later call can give again: a clone is a new object, and no number,
    /// boolean or BigInt makes an address.)
    pub key: Option<String>,
    /// `new URL(url)`.
    pub address: tauri::Url,
    /// `hostname` of it: the window's partition is "temp:<hostname>".
    pub hostname: String,
    /// `String(url)`, what the window loads.
    pub text: String,
}

/// `({ url })` destructured (V8's errors for no payload and null), then `new URL(url)` on the
/// value's text ("Invalid URL", a TypeError), as the page's own JavaScript would fail.
pub fn window_request(wire: &serde_json::Value) -> Result<WindowRequest, IpcError> {
    let url = js_payload::destructure(&js_payload::of(wire), "url")?;
    let text = js_payload::string_of(&url);
    let address: tauri::Url = text.parse().map_err(|_| js_payload::type_error("Invalid URL"))?;
    let hostname = address.host_str().unwrap_or_default().to_string();
    let key = matches!(url, JsValue::String(_)).then(|| text.clone());
    Ok(WindowRequest { key, address, hostname, text })
}

/// `{ success: true }` (src/utils/ipc.ts SuccessPayload).
#[derive(serde::Serialize)]
struct Success {
    success: bool,
}

pub fn register(registry: &mut Registry) {
    // The preload asks this once per start, at app://launcher/, for the localStorage to write into
    // its empty storage: what earlier launcher versions left in the profile, at this web view
    // profile's first start (legacy_storage.rs).
    registry.handle_sync("takeLegacyLocalStorage", || {
        Ok(match crate::window::app() {
            Some((_, host)) => crate::legacy_storage::take(&host.env.user_data_dir),
            None => serde_json::Value::Null,
        })
    });

    // The open dialog's options in, `{ canceled, filePaths }` out. Any value is taken as options
    // (dialog::settings_of, with its TypeErrors).
    registry.handle_wire("showOpenDialog", |wire: serde_json::Value| async move {
        let settings = crate::dialog::settings_of(&js_payload::of(&wire))?;
        Ok(crate::dialog::show_open_dialog(settings.options()).await)
    });
    // `({ url })` destructured, then `new URL(url)` (window_request).
    registry.handle_wire("openInNewBrowserWindow", |wire: serde_json::Value| async move {
        let request = window_request(&wire)?;
        let Some((app, host)) = crate::window::app() else {
            return Err(IpcError::new("the launcher has not started"));
        };
        host.browser_windows.open(app, host, request).await?;
        Ok(Success { success: true })
    });
    // The files leave the window as a drag of files, which another program takes as dropped files.
    // A list that does not parse is an empty drag.
    registry.on_send("onDragStart", |args| {
        let files: Vec<String> = args.first().and_then(|list| serde_json::from_value(list.clone()).ok()).unwrap_or_default();
        if let Some((app, _)) = crate::window::app() {
            crate::file_drag::start(app, files);
        }
    });
    // The bridge's own: Ctrl with the mouse wheel over the page (src/tauri/bridge/zoom_wheel.ts).
    // `true` is towards bigger.
    registry.on_send("ppo:zoomWheel", |args| {
        if let Some(zoom_in) = args.first().and_then(|v| v.as_bool()) {
            if crate::window::control_is_held() {
                crate::window::zoom_wheel(zoom_in);
            }
        }
    });

    // The bridge's own: the window's rectangle as the page reads it (`screenX`, `outerWidth`...), a
    // key the page left alone that may be a menu's accelerator, and the page's first paint with
    // something in it (the window then shows).
    registry.handle_sync("ppo:windowRect", || Ok(crate::window::main_window_rect().map_or(serde_json::Value::Null, |rect| serde_json::json!(rect))));
    registry.on_send("ppo:menuKey", |args| {
        if let Some(key) = args.first().and_then(|key| serde_json::from_value::<crate::menu::PageKey>(key.clone()).ok()) {
            crate::window::menu_key(key);
        }
    });
    registry.on_send("ppo:firstPaint", |_| crate::window::first_paint());
    // A start the page runs (Play, a room): `{ what, step }` every few seconds, null at its end
    // (src/renderer/lib/dolphin/start_watch.ts, ppo_main::start_watch).
    registry.on_send("ppo:start", |args| {
        let Some(watch) = crate::window::app().and_then(|(_, host)| host.start_watch.get()) else { return };
        let start = args.first().and_then(|start| Some((start["what"].as_str()?, start["step"].as_str().unwrap_or(""))));
        watch.told(start);
    });
    // The bridge's own, on macOS: a press on the page's empty space, which drags the window
    // (src/tauri/bridge/window_drag.ts, mac/window_drag.rs). Elsewhere the window has its title bar.
    // A double click there is a title bar's.
    registry.on_send("ppo:windowDrag", |_| {
        #[cfg(target_os = "macos")]
        crate::mac::window_drag::start();
    });
    registry.on_send("ppo:windowDoubleClick", |_| {
        #[cfg(target_os = "macos")]
        crate::mac::window_drag::double_click();
    });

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

    // `window.launcher.utils.pathExists`: false for any failure, a value that is not a path among
    // them (tests/golden/own_channels.json `pathExists`).
    registry.handle_wire("ppo:fs.pathExists", |wire: serde_json::Value| async move {
        Ok(match js_payload::prop(&js_payload::of(&wire), "path") {
            JsValue::String(path) => ppo_common::fs_stat::metadata_async(&path).await.is_ok(),
            _ => false,
        })
    });
    // The page's `shell` (`window.launcher.shell`): the same calls as the modules' (host/shell_ops.rs).
    // openPath resolves to "" when the path opened, else to the failure's text; openExternal
    // rejects with it.
    registry.handle("ppo:shell.openPath", |arg: PathArg| async move { Ok(crate::host::shell_ops::open_path(arg.path).await) });
    registry.handle("ppo:shell.openExternal", |arg: UrlArg| async move {
        crate::host::shell_ops::open_external(arg.url).await.map_err(IpcError::new)
    });
    registry.handle("ppo:shell.showItemInFolder", |arg: PathArg| async move {
        crate::host::shell_ops::show_item_in_folder(&arg.path);
        Ok(())
    });
    // The launcher in front: its popup or error is about a click in a game's window (the replay
    // viewer's Play from here, which lets it: AllowSetForegroundWindow).
    registry.handle("ppo:shell.showLauncher", |_: serde_json::Value| async move {
        if let Some((app, _)) = crate::window::app() {
            crate::window::restore_and_focus(app);
        }
        Ok(())
    });
}

/// tests/golden/own_channels.json, recorded reference answers: showOpenDialog and
/// openInNewBrowserWindow given payloads of every odd shape (the dialog's settings and the window
/// each asks for, or its error), and pathExists given every kind of value. They fix how the page's
/// odd payloads are answered.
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

    /// What the page gets after the handler answered: the endpoint wrapper's JSON check of the
    /// payload can still reject (a BigInt or a cycle in it), else the answer.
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
    fn show_open_dialog_takes_any_payload_as_recorded() {
        let steps = steps("showOpenDialog");
        assert_eq!(steps.len(), 156);
        for step in &steps {
            let name = step["name"].as_str().unwrap();
            let payload = js_payload::of(&step["payload"]);
            let asked = step["dialog"].as_array().cloned().unwrap_or_default();
            let got = match crate::dialog::settings_of(&payload) {
                Err(err) => {
                    assert!(asked.is_empty(), "{name}: the recorded step asked for a dialog");
                    json!({ "error": err.js_string() })
                }
                Ok(settings) => {
                    assert_eq!(asked.len(), 1, "{name}: the recorded step asked for no dialog");
                    ppo_common::assert_json_eq!(settings.to_wire(), asked[0], "{name}");
                    // (The recorder's answer: a cancelled dialog.)
                    after_hash(&payload, serde_json::to_value(crate::dialog::OpenDialogReturn::chosen(Vec::new())).unwrap())
                }
            };
            ppo_common::assert_json_eq!(got, expected(step), "{name}");
        }
    }

    #[test]
    fn open_in_new_browser_window_takes_any_payload_as_recorded() {
        let steps = steps("openInNewBrowserWindow");
        assert_eq!(steps.len(), 40);
        for step in &steps {
            let name = step["name"].as_str().unwrap();
            let payload = js_payload::of(&step["payload"]);
            let windows = step["windows"].as_array().cloned().unwrap_or_default();
            let got = match window_request(&step["payload"]) {
                Err(err) => {
                    assert!(windows.is_empty(), "{name}: the recorded step made a window");
                    json!({ "error": err.js_string() })
                }
                Ok(request) => {
                    assert_eq!(windows.len(), 1, "{name}: the recorded step made no window");
                    let window = &windows[0];
                    assert_eq!(window["partition"], format!("temp:{}", request.hostname), "{name}");
                    assert_eq!((window["width"].as_f64(), window["height"].as_f64()), (Some(960.0), Some(540.0)), "{name}");
                    let url = js_payload::prop(&payload, "url");
                    match &request.key {
                        // The address is loaded as it came, and keys the window.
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
        // The golden was recorded on Windows: `<scratch>\there`. The separator is this system's, or
        // off Windows `there` would be a folder beside the scratch one, named with a backslash.
        let scratched = |text: &str| {
            text.replace("<scratch>\\", &format!("<scratch>{}", std::path::MAIN_SEPARATOR))
                .replace("<scratch>", scratch.to_str().unwrap())
        };
        let there = scratched(golden["pathExists"]["there"].as_str().unwrap());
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
                Value::String(text) => Value::String(scratched(text)),
                other => other.clone(),
            };
            let answer = runtime.block_on(registry.invoke("ppo:fs.pathExists", json!({ "path": value })).unwrap());
            assert_eq!(answer.ok(), Some(step["result"].clone()), "{name}");
        }
        std::fs::remove_dir_all(&scratch).unwrap();
    }
}
