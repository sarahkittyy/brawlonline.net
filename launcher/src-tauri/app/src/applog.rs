//! Where this process's log lines go (main.log, as electron-log wrote it: `ppo_platform::log`), and
//! the error box electron-log showed for an error nothing caught.

use ppo_core::log::{Line, Sink};
use ppo_platform::log::Log;
use std::sync::{Arc, OnceLock};

pub struct AppLog {
    log: Arc<Log>,
}

static APP_LOG: OnceLock<Arc<AppLog>> = OnceLock::new();

impl AppLog {
    /// Puts itself where every `ppo_core::Scope` writes.
    pub fn install(log: Arc<Log>) -> Arc<Self> {
        let app_log = Arc::new(Self { log });
        ppo_core::log::set_sink(app_log.clone());
        let _ = APP_LOG.set(app_log.clone());
        // electron-log: `showErrorBox("A JavaScript error occurred in the browser process", error.stack)`.
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            previous(info);
            error_box("A JavaScript error occurred in the browser process", &ppo_platform::log::panic_stack(info));
        }));
        app_log
    }
}

impl Sink for AppLog {
    fn write(&self, line: &Line) {
        self.log.write(line);
    }
}

/// Electron's `dialog.showErrorBox(title, content)`: a box with an error mark and an OK button,
/// which the caller waits in.
pub fn error_box(title: &str, content: &str) {
    #[cfg(windows)]
    windows_error_box(title, content);
    #[cfg(not(windows))]
    {
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title(title).set_description(content).set_buttons(rfd::MessageButtons::Ok).show();
    }
}

/// Electron on Windows: a task dialog titled "Error" with the title as its text and the content
/// under it (shell/browser/ui/message_box_win.cc `ShowErrorBox`). The call is looked up when it is
/// needed: it is in version 6 of the common controls only, which a test program is not built for.
#[cfg(windows)]
fn windows_error_box(title: &str, content: &str) {
    use windows::core::{s, w, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{HINSTANCE, HWND};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

    // commctrl.h TASKDIALOGCONFIG, which is packed to one byte.
    #[repr(C, packed)]
    struct TaskDialogConfig {
        size: u32,
        parent: HWND,
        instance: HINSTANCE,
        flags: u32,
        common_buttons: u32,
        window_title: PCWSTR,
        main_icon: PCWSTR,
        main_instruction: PCWSTR,
        content: PCWSTR,
        buttons: u32,
        button_list: *const std::ffi::c_void,
        default_button: i32,
        radio_buttons: u32,
        radio_button_list: *const std::ffi::c_void,
        default_radio_button: i32,
        verification_text: PCWSTR,
        expanded_information: PCWSTR,
        expanded_control_text: PCWSTR,
        collapsed_control_text: PCWSTR,
        footer_icon: PCWSTR,
        footer: PCWSTR,
        callback: *const std::ffi::c_void,
        callback_data: isize,
        width: u32,
    }
    const TDF_SIZE_TO_CONTENT: u32 = 0x0100_0000;
    // Electron's box closes with Escape, its X button and WM_CLOSE (seen with the Electron launcher).
    const TDF_ALLOW_DIALOG_CANCELLATION: u32 = 0x0008;
    const TDCBF_OK_BUTTON: u32 = 1;
    // TD_ERROR_ICON: MAKEINTRESOURCEW(-2).
    const TD_ERROR_ICON: PCWSTR = PCWSTR(0xFFFE as *const u16);
    type TaskDialogIndirect = unsafe extern "system" fn(*const TaskDialogConfig, *mut i32, *mut i32, *mut i32) -> i32;

    let (title, content) = (HSTRING::from(title), HSTRING::from(content));
    // SAFETY: the texts outlive the calls; the structure is commctrl.h's, zeroed where unused.
    unsafe {
        let shown = (|| {
            let library = LoadLibraryW(w!("comctl32.dll")).ok()?;
            let call: TaskDialogIndirect = std::mem::transmute(GetProcAddress(library, s!("TaskDialogIndirect"))?);
            let mut config: TaskDialogConfig = std::mem::zeroed();
            config.size = std::mem::size_of::<TaskDialogConfig>() as u32;
            config.instance = GetModuleHandleW(None).ok()?.into();
            config.flags = TDF_SIZE_TO_CONTENT | TDF_ALLOW_DIALOG_CANCELLATION;
            config.common_buttons = TDCBF_OK_BUTTON;
            config.window_title = w!("Error");
            config.main_icon = TD_ERROR_ICON;
            config.main_instruction = PCWSTR(title.as_ptr());
            config.content = PCWSTR(content.as_ptr());
            (call(&config, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) >= 0).then_some(())
        })();
        if shown.is_none() {
            let text = HSTRING::from(format!("{title}\n\n{content}"));
            MessageBoxW(None, &text, w!("Error"), MB_OK | MB_ICONERROR);
        }
    }
}
