//! `<userData>/electron-log-preload.js`, written at the app's `ready` in every start (a second
//! start's too, which ends right after `ready`), before the modules' waits for `ready` go on: the
//! file electron-log 5.4.3's `log.initialize()` writes into the profile (src/main/initialize.js
//! `initializePreload`). The profile has it as it always had; the page's copy of the preload is in
//! its bridge (`src/tauri/bridge/electron_log_preload.ts`), so nothing runs the file.

use std::path::Path;

/// The file's name in the profile folder.
pub const FILE_NAME: &str = "electron-log-preload.js";

/// `preloadInitializeFn.toString()` as the file has always held it (minified: the names are those
/// of the build that wrote it into installed launchers' profiles).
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
    fn the_file_is_the_template_with_the_function() {
        // The text electron-log's template makes (initialize.js), with the function's.
        let code = code();
        assert!(code.starts_with("\n      try {\n        ("));
        assert!(code.ends_with(")(require('electron'));\n      } catch(e) {\n        console.error(e);\n      }\n    "));
        assert_eq!(code.len(), 959);
    }
}
