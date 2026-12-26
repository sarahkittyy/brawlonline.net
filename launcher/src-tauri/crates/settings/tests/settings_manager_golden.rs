//! settings_manager.json.gz: recorded SettingsManager runs on a real Settings file, scenario by
//! scenario. Each scenario starts a manager on a profile folder and runs steps: changes one at a time
//! and in batches, changes not waited for, restarts, the file written another way, damaged, deleted
//! or made read-only while the launcher runs. After every step the manager must leave the recorded
//! bytes in the file, tell the windows and the subscribers the same, in the same order (each
//! `settingChange` event, how each save ended with its error text), and give the same `get()` with
//! its key order, and the same getters. The scenarios: a new install, the Match Offline split, a disc
//! that is gone, files with unknown settings, files that hold no object, `undefined`, dates and NaN,
//! keys that are no setting, and 40 made from a seed.

use ppo_ipc::{Events, RecordedEvents};
use ppo_settings::default_settings::default_app_settings_at;
use ppo_settings::settings_file::SettingsFile;
use ppo_settings::js_value::JsValue;
use ppo_settings::{SettingUpdate, SettingsManager};
use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

fn golden() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join("settings_manager.json.gz");
    let mut text = String::new();
    flate2::read::GzDecoder::new(&fs::read(&path).unwrap()[..]).read_to_string(&mut text).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// A golden value (in the bridge's form) as text, its numbers written as the crate writes them.
fn wire_text(value: &Value) -> String {
    serde_json::to_string(&JsValue::from_wire(value).to_wire()).unwrap()
}

struct Places {
    /// The scratch folder, and the same as it is written inside JSON.
    root: String,
    root_in_json: String,
}

impl Places {
    /// A golden text with the scratch folder in it.
    fn expand(&self, text: &str, in_json: bool) -> String {
        text.replace("<root>", if in_json { &self.root_in_json } else { &self.root })
    }

    fn expand_value(&self, value: &Value) -> Value {
        match value {
            Value::String(s) => Value::String(self.expand(s, false)),
            Value::Array(items) => Value::Array(items.iter().map(|item| self.expand_value(item)).collect()),
            Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), self.expand_value(v))).collect()),
            other => other.clone(),
        }
    }

    /// The manager's text as the golden file has it: `<root>` for the scratch folder, `<tmp>` for a
    /// temporary file's number.
    fn clean(&self, text: &str) -> String {
        let text = text.replace(&self.root_in_json, "<root>").replace(&self.root, "<root>");
        let mut out = String::new();
        let mut rest = text.as_str();
        while let Some(at) = rest.find("Settings.") {
            let after = &rest[at + "Settings.".len()..];
            let digits = after.bytes().take_while(u8::is_ascii_digit).count();
            out.push_str(&rest[..at]);
            out.push_str(if digits > 0 { "Settings.<tmp>" } else { "Settings." });
            rest = &after[digits..];
        }
        out + rest
    }
}

fn scratch(index: usize) -> PathBuf {
    // (The build's folder may be given with "/": the paths here are compared as text.)
    let tmp = env!("CARGO_TARGET_TMPDIR").replace('/', std::path::MAIN_SEPARATOR_STR);
    let dir = PathBuf::from(tmp).join("ppo-settings").join(format!("golden-{}-{index}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("iso")).unwrap();
    fs::write(dir.join("iso").join("Brawl.iso"), "disc").unwrap();
    // Without a link on its way (the build's folder may be behind one): a save's error names the real path,
    // which Windows gives in its `\\?\` form.
    let real = dir.canonicalize().unwrap();
    real.to_str().and_then(|p| p.strip_prefix(r"\\?\")).map(PathBuf::from).unwrap_or(real)
}

fn set_read_only(file: &Path, on: bool) {
    let mut permissions = fs::metadata(file).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(on);
    fs::set_permissions(file, permissions).unwrap();
}

fn read(file: &Path) -> Value {
    match fs::read(file) {
        Ok(bytes) => Value::String(String::from_utf8_lossy(&bytes).into_owned()),
        Err(_) => Value::Null,
    }
}

struct Run<'a> {
    places: &'a Places,
    name: &'a str,
    wrong: &'a mut Vec<String>,
}

impl Run<'_> {
    fn same(&mut self, what: &str, got: String, want: String) {
        if got != want {
            self.wrong.push(format!("{}: {what}\n   got:  {got}\n   want: {want}", self.name));
        }
    }

    fn same_file(&mut self, what: &str, file: &Path, want: &Value) {
        let got = match read(file) {
            Value::String(text) => Value::String(self.places.clean(&text)),
            other => other,
        };
        self.same(what, got.to_string(), want.to_string());
    }

    fn same_wire(&mut self, what: &str, got: &Value, want: &Value) {
        self.same(what, self.places.clean(&serde_json::to_string(got).unwrap()), wire_text(want));
    }

    /// The getters, where the recorded answer is of the type the getter has (the getters read a
    /// stored value of another type as their default; the recording has the value as stored).
    fn same_getters(&mut self, what: &str, manager: &SettingsManager, want: &Value) {
        if want.get("threw").is_some() {
            return;
        }
        let truth = |value: &Value| JsValue::from_wire(value).truthy();
        let flags = [
            ("enableNetplayReplays", manager.get_enable_netplay_replays()),
            ("enableMonthlySubfolders", manager.get_enable_monthly_subfolders()),
            ("enableMusic", manager.get_enable_music()),
            ("disableChat", manager.get_disable_chat()),
            ("potatoMode", manager.get_potato_mode()),
            ("disableScreenShake", manager.get_disable_screen_shake()),
            ("redFlashLCancel", manager.get_red_flash_l_cancel()),
            ("enableStreamGames", manager.get_enable_stream_games()),
            ("closeDolphinAfterSpectating", manager.get_close_dolphin_after_spectating()),
        ];
        for (key, got) in flags {
            self.same(&format!("{what}: {key}"), got.to_string(), truth(&want[key]).to_string());
        }
        let texts = [
            ("rootSlpPath", manager.get_root_slp_path()),
            ("netplayNetwork", manager.get_netplay_network()),
            ("clipsFolder", manager.get_clips_folder()),
        ];
        for (key, got) in texts {
            if let Some(text) = want[key].as_str() {
                self.same(&format!("{what}: {key}"), self.places.clean(&got), text.to_owned());
            }
        }
        use ppo_dolphin_base::types::DolphinLaunchType::{Netplay, Playback};
        let exact = json!({
            "inputDelay": manager.get_input_delay(),
            "gameInputDelay": [manager.get_game_input_delay(false), manager.get_game_input_delay(true)],
            "offlineDelayFrames": [manager.get_offline_delay_frames(false), manager.get_offline_delay_frames(true)],
            "quickChat": manager.get_quick_chat(),
            "inputDisplay": manager.get_input_display(),
            "clipHotkeyButtons": manager.get_clip_hotkey_buttons(),
            "dolphinPath": [manager.get_dolphin_path(Netplay), manager.get_dolphin_path(Playback)],
        });
        for (key, got) in exact.as_object().unwrap() {
            self.same(&format!("{what}: {key}"), got.to_string(), want[key].to_string());
        }
    }
}

#[test]
fn settings_manager_golden() {
    if !cfg!(windows) {
        // The golden file was recorded on Windows: its paths and its read-only file are Windows'.
        return;
    }
    let golden = golden();
    let scenarios = golden["scenarios"].as_array().unwrap();
    assert!(scenarios.len() >= 80);
    let mut wrong = Vec::new();
    let mut steps_run = 0;

    for (index, scenario) in scenarios.iter().enumerate() {
        let root = scratch(index);
        let root_text = root.to_string_lossy().into_owned();
        let places = Places { root_in_json: serde_json::to_string(&root_text).unwrap().trim_matches('"').to_owned(), root: root_text };
        let mut run = Run { places: &places, name: scenario["name"].as_str().unwrap(), wrong: &mut wrong };
        let dir = root.join(format!("profile-{index}"));
        let file = dir.join("Settings");
        if let Some(text) = scenario["file"].as_str() {
            fs::create_dir_all(&dir).unwrap();
            fs::write(&file, places.expand(text, true)).unwrap();
            if scenario["readOnly"].as_bool().unwrap() {
                set_read_only(&file, true);
            }
        }
        let defaults = default_app_settings_at(format!("{}\\home\\Documents\\Brawl Online", places.root));
        let told = RecordedEvents::new();
        let events: Arc<Mutex<Vec<Value>>> = Arc::default();

        let start = |run: &mut Run, want: &Value, what: &str| -> Option<SettingsManager> {
            match SettingsManager::with_store(Arc::new(SettingsFile::new(&dir)), defaults.clone(), Events::new(told.clone())) {
                Err(err) => {
                    run.same(&format!("{what}: error"), places.clean(&err.to_string()), want["error"].as_str().unwrap_or("(none)").to_owned());
                    run.same_file(&format!("{what}: file"), &file, &want["file"]);
                    None
                }
                Ok(manager) => {
                    if let Some(error) = want.get("error") {
                        run.same(&format!("{what}: error"), "(none)".into(), error.to_string());
                        return None;
                    }
                    let events = events.clone();
                    manager.on_any_setting_change(move |event| {
                        events.lock().unwrap().push(json!({ "key": event.key, "value": event.value, "previousValue": event.previous_value }));
                    });
                    run.same(&format!("{what}: freshInstall"), manager.fresh_install().to_string(), want["freshInstall"].to_string());
                    run.same_file(&format!("{what}: file"), &file, &want["file"]);
                    run.same_wire(&format!("{what}: get"), &manager.get_value(), &want["get"]);
                    run.same_getters(&format!("{what}: getters"), &manager, &want["getters"]);
                    let _ = manager.get();
                    Some(manager)
                }
            }
        };

        let mut manager = start(&mut run, &scenario["start"], "start");
        for (number, step) in scenario["steps"].as_array().unwrap().iter().enumerate() {
            steps_run += 1;
            let what = format!("step {number} {}", step["step"]);
            let call = step["step"]["call"].as_str().unwrap();
            match call {
                "restart" => {
                    drop(manager.take());
                    manager = start(&mut run, &step["start"], &what);
                }
                "writeFile" => fs::write(&file, places.expand(step["step"]["text"].as_str().unwrap(), true)).unwrap(),
                "deleteFile" => fs::remove_file(&file).unwrap(),
                "readOnly" => set_read_only(&file, step["step"]["on"].as_bool().unwrap()),
                _ => {
                    let Some(manager) = manager.as_ref() else {
                        run.same(&what, "no manager".into(), "a manager".into());
                        continue;
                    };
                    told.take();
                    events.lock().unwrap().clear();
                    let update = |update: &Value| SettingUpdate {
                        key: update["key"].as_str().unwrap().to_owned(),
                        value: places.expand_value(update.get("value").unwrap_or(&Value::Null)),
                    };
                    let saved = if call == "updateSetting" {
                        let update = update(&step["step"]);
                        manager.update_setting(&update.key, update.value)
                    } else {
                        manager.update_settings(step["step"]["updates"].as_array().unwrap().iter().map(update).collect())
                    };
                    // What counts before anything is awaited.
                    let sent: Vec<Value> = told.take().into_iter().map(|(channel, payload)| json!({ "channel": channel, "payload": payload })).collect();
                    run.same_wire(&format!("{what}: told"), &Value::Array(sent), &step["told"]);
                    run.same_wire(&format!("{what}: events"), &Value::Array(events.lock().unwrap().clone()), &step["events"]);
                    run.same_wire(&format!("{what}: get"), &manager.get_value(), &step["get"]);
                    let result = match futures::executor::block_on(saved) {
                        Ok(()) => "ok".to_owned(),
                        Err(err) => places.clean(&err.to_string()),
                    };
                    run.same(&format!("{what}: result"), result, step["result"].as_str().unwrap().to_owned());
                    run.same(&format!("{what}: isSaving"), manager.is_saving().to_string(), "false".into());
                    run.same(&format!("{what}: told after"), told.take().len().to_string(), "0".into());
                    run.same_file(&format!("{what}: file"), &file, &step["file"]);
                    run.same_getters(&format!("{what}: getters"), manager, &step["getters"]);
                    let _ = manager.get();
                }
            }
        }
        drop(manager);
        if file.exists() {
            set_read_only(&file, false);
        }
        let mut left: Vec<String> = fs::read_dir(&dir).map(|d| d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        left.sort();
        run.same("the files left in the profile", json!(left).to_string(), scenario["left"].to_string());
        let _ = fs::remove_dir_all(&root);
    }

    assert!(steps_run >= 300);
    assert!(wrong.is_empty(), "{} differences:\n{}", wrong.len(), wrong.iter().take(12).map(|w| w.chars().take(1500).collect::<String>()).collect::<Vec<_>>().join("\n"));
}
