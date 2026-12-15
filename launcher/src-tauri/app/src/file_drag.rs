//! Files dragged out of the window (Electron's `webContents.startDrag({ files, icon })`, which
//! main/setup.ts runs for the page's `onDragStart`: a replay dragged from the Replays list to a
//! folder, a chat, a video editor).
//!
//! The page has stopped its own drag and the mouse button is still down: the system's drag of files
//! starts here, and whatever it is dropped on takes them as files dropped from a file manager.
//! Electron is given a transparent picture, so nothing is drawn under the pointer; nor is here.

use tauri::AppHandle;

pub fn start(app: &AppHandle, files: Vec<String>) {
    if files.is_empty() {
        return;
    }
    let on_main = app.clone();
    let started = app.run_on_main_thread(move || {
        if let Err(err) = platform::drag(&on_main, &files) {
            log::warn!("The files could not be dragged: {err:#}");
        }
    });
    if let Err(err) = started {
        log::warn!("The files could not be dragged: {err}");
    }
}

#[cfg(windows)]
mod platform {
    use anyhow::{anyhow, Result};
    use tauri::AppHandle;
    use windows::core::{implement, BOOL, HRESULT, HSTRING};
    use windows::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK};
    use windows::Win32::System::Com::IDataObject;
    use windows::Win32::System::Ole::{
        DoDragDrop, IDropSource, IDropSource_Impl, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK,
    };
    use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{BHID_DataObject, ILCreateFromPathW, ILFree, SHCreateShellItemArrayFromIDLists};

    /// Chromium's drag source: the drag ends where the button is let go, Escape calls it off, and
    /// the pointer is the system's for what the target would do.
    #[implement(IDropSource)]
    struct DropSource;

    impl IDropSource_Impl for DropSource_Impl {
        fn QueryContinueDrag(&self, escape_pressed: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
            if escape_pressed.as_bool() {
                DRAGDROP_S_CANCEL
            } else if keys.0 & MK_LBUTTON.0 == 0 {
                DRAGDROP_S_DROP
            } else {
                S_OK
            }
        }

        fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }

    /// On the window's thread, where OLE is set up. Returns when the drag has ended.
    pub fn drag(_app: &AppHandle, files: &[String]) -> Result<()> {
        unsafe {
            // The files as Explorer itself would hand them over (their names, and the shell's own formats).
            let lists: Vec<*mut ITEMIDLIST> = files.iter().map(|file| ILCreateFromPathW(&HSTRING::from(file.as_str()))).collect();
            let found: Vec<*const ITEMIDLIST> = lists.iter().filter(|list| !list.is_null()).map(|list| list.cast_const()).collect();
            let data = if found.is_empty() {
                Err(anyhow!("none of the files exists"))
            } else {
                SHCreateShellItemArrayFromIDLists(&found)
                    .and_then(|items| items.BindToHandler::<_, IDataObject>(None, &BHID_DataObject))
                    .map_err(|err| anyhow!("{err}"))
            };
            for list in lists {
                if !list.is_null() {
                    ILFree(Some(list.cast_const()));
                }
            }
            let source: IDropSource = DropSource.into();
            let mut effect = DROPEFFECT::default();
            // What Electron allows the target (a page it is dropped on reads `effectAllowed`
            // "copyLink"): a copy or a link, never a move, so a file manager on the same drive
            // copies the replay and leaves the launcher's own where it is.
            DoDragDrop(&data?, &source, DROPEFFECT_COPY | DROPEFFECT_LINK, &mut effect).ok()?;
            Ok(())
        }
    }
}

/// Linux: a GTK drag of the main window (linux/drag.rs).
#[cfg(target_os = "linux")]
mod platform {
    use anyhow::{anyhow, Result};
    use tauri::AppHandle;

    pub fn drag(app: &AppHandle, files: &[String]) -> Result<()> {
        let window = crate::window::main_window(app).ok_or_else(|| anyhow!("the window is closed"))?;
        let gtk_window = window.gtk_window().map_err(|err| anyhow!("{err}"))?;
        crate::linux::drag::drag(gtk::prelude::Cast::upcast_ref(&gtk_window), files)
    }
}

/// macOS: an AppKit dragging session from the window's view (mac/drag.rs).
#[cfg(target_os = "macos")]
mod platform {
    pub use crate::mac::drag::drag;
}

/// Other systems: not built.
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod platform {
    use anyhow::{anyhow, Result};
    use tauri::AppHandle;

    pub fn drag(_app: &AppHandle, _files: &[String]) -> Result<()> {
        Err(anyhow!("dragging files out of the window is not built for this system yet"))
    }
}
