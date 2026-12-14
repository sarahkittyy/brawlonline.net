//! electron-log 5.4.3's `log.initialize()`, at the app's `ready` (src/main/initialize.js
//! `initializePreload`): the launcher's build bundles electron-log, so the preload file beside
//! its source is not there and electron-log writes `<userData>/electron-log-preload.js` (or the
//! system's temp folder when there is no userData), with `fs.writeFileSync`, at every start: the
//! first launcher's and a second start's (which ends right after `ready`). Electron's sessions then
//! run it as a preload; the Tauri page has the same code in its bridge
//! (`src/tauri/bridge/electron_log_preload.ts`), so the file is only written, as the profile would
//! have it after an Electron start.

use std::path::Path;

/// The file's name in the profile folder.
pub const FILE_NAME: &str = "electron-log-preload.js";

/// `preloadInitializeFn.toString()` as the Electron launcher's build has it (release/app's
/// `dist/main`, minified: its names change with that build; `tests` checks it is the build's).
pub const PRELOAD_FUNCTION: &str = r##"function n({contextBridge:u,ipcRenderer:l}){if(!l)return;l.on("__ELECTRON_LOG_IPC__",(c,e)=>{window.postMessage({cmd:"message",...e})}),l.invoke("__ELECTRON_LOG__",{cmd:"getOptions"}).catch(c=>console.error(new Error(`electron-log isn't initialized in the main process. Please call log.initialize() before. ${c.message}`)));const i={sendToMain(c){try{l.send("__ELECTRON_LOG__",c)}catch(e){console.error("electronLog.sendToMain ",e,"data:",c),l.send("__ELECTRON_LOG__",{cmd:"errorHandler",error:{message:e?.message,stack:e?.stack},errorName:"sendToMain"})}},log(...c){i.sendToMain({data:c,level:"info"})}};for(const c of["error","warn","info","verbose","debug","silly"])i[c]=(...e)=>i.sendToMain({data:e,level:c});if(u&&process.contextIsolated)try{u.exposeInMainWorld("__electronLog",i)}catch{}typeof window=="object"?window.__electronLog=i:__electronLog=i}"##;

/// The file's text: initialize.js's template around [`PRELOAD_FUNCTION`].
pub fn code() -> String {
    format!("\n      try {{\n        ({PRELOAD_FUNCTION})(require('electron'));\n      }} catch(e) {{\n        console.error(e);\n      }}\n    ")
}

/// Writes the file into `user_data` (`fs.writeFileSync(path, code, "utf8")`).
pub fn write(user_data: &Path) -> std::io::Result<()> {
    std::fs::write(user_data.join(FILE_NAME), code())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_what_the_electron_launcher_writes() {
        // The text electron-log's template makes (initialize.js), with the function's.
        let code = code();
        assert!(code.starts_with("\n      try {\n        ("));
        assert!(code.ends_with(")(require('electron'));\n      } catch(e) {\n        console.error(e);\n      }\n    "));
        assert_eq!(code.len(), 959);
    }

    #[test]
    fn the_function_is_the_one_of_the_electron_launchers_build() {
        // Where the build is (a checkout with `npm run build:main` run): one of its files has it.
        let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../release/app/dist/main");
        let Ok(entries) = std::fs::read_dir(&dist) else {
            eprintln!("skipped: {} is not there", dist.display());
            return;
        };
        let found = entries.flatten().any(|entry| std::fs::read_to_string(entry.path()).is_ok_and(|text| text.contains(PRELOAD_FUNCTION)));
        assert!(found, "the build in {} has another electron-log preload", dist.display());
    }
}
