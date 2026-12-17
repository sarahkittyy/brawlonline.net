//! Where this process's log lines go (main.log, in electron-log's line format: `ppo_platform::log`),
//! and the error box shown for an error nothing caught.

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
        // A panic: its stack in the error box, under the title this box has always had.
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

/// An error box: an error mark, the title, the content and an OK button, which the caller waits in.
pub fn error_box(title: &str, content: &str) {
    #[cfg(windows)]
    windows_error_box(title, content);
    #[cfg(not(windows))]
    {
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title(title).set_description(content).set_buttons(rfd::MessageButtons::Ok).show();
    }
}

/// commctrl.h TASKDIALOGCONFIG, which is packed to one byte (Windows: the error box here, and
/// webview2_setup.rs's box while WebView2 installs).
#[cfg(windows)]
#[repr(C, packed)]
pub(crate) struct TaskDialogConfig {
    pub(crate) size: u32,
    pub(crate) parent: windows::Win32::Foundation::HWND,
    pub(crate) instance: windows::Win32::Foundation::HINSTANCE,
    pub(crate) flags: u32,
    pub(crate) common_buttons: u32,
    pub(crate) window_title: windows::core::PCWSTR,
    pub(crate) main_icon: windows::core::PCWSTR,
    pub(crate) main_instruction: windows::core::PCWSTR,
    pub(crate) content: windows::core::PCWSTR,
    pub(crate) buttons: u32,
    pub(crate) button_list: *const std::ffi::c_void,
    pub(crate) default_button: i32,
    pub(crate) radio_buttons: u32,
    pub(crate) radio_button_list: *const std::ffi::c_void,
    pub(crate) default_radio_button: i32,
    pub(crate) verification_text: windows::core::PCWSTR,
    pub(crate) expanded_information: windows::core::PCWSTR,
    pub(crate) expanded_control_text: windows::core::PCWSTR,
    pub(crate) collapsed_control_text: windows::core::PCWSTR,
    pub(crate) footer_icon: windows::core::PCWSTR,
    pub(crate) footer: windows::core::PCWSTR,
    pub(crate) callback: *const std::ffi::c_void,
    pub(crate) callback_data: isize,
    pub(crate) width: u32,
}

/// comctl32's TaskDialogIndirect, looked up when it is needed: it is in version 6 of the common
/// controls only, which a test program is not built for.
#[cfg(windows)]
pub(crate) fn task_dialog_indirect() -> Option<unsafe extern "system" fn(*const TaskDialogConfig, *mut i32, *mut i32, *mut i32) -> i32> {
    use windows::core::{s, w};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    // SAFETY: the address is TaskDialogIndirect's, whose signature this is.
    unsafe {
        let library = LoadLibraryW(w!("comctl32.dll")).ok()?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(*const TaskDialogConfig, *mut i32, *mut i32, *mut i32) -> i32>(GetProcAddress(library, s!("TaskDialogIndirect"))?))
    }
}

/// Windows: a task dialog titled "Error" with the title as its text and the content under it (the
/// layout of Chromium's message_box_win.cc `ShowErrorBox`). The call is looked up when it is
/// needed: it is in version 6 of the common controls only, which a test program is not built for.
#[cfg(windows)]
fn windows_error_box(title: &str, content: &str) {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

    const TDF_SIZE_TO_CONTENT: u32 = 0x0100_0000;
    // The box closes with Escape, its X button and WM_CLOSE.
    const TDF_ALLOW_DIALOG_CANCELLATION: u32 = 0x0008;
    const TDCBF_OK_BUTTON: u32 = 1;
    // TD_ERROR_ICON: MAKEINTRESOURCEW(-2).
    const TD_ERROR_ICON: PCWSTR = PCWSTR(0xFFFE as *const u16);

    let (title, content) = (HSTRING::from(title), HSTRING::from(content));
    // SAFETY: the texts outlive the calls; the structure is commctrl.h's, zeroed where unused.
    unsafe {
        let shown = (|| {
            let call = task_dialog_indirect()?;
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
