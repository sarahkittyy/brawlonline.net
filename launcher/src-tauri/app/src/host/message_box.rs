//! Electron's `dialog.showMessageBox(window?, options)`, for `ppo-dolphin`'s two questions
//! (`confirmAdoptGameFiles` on the launcher's window, the replay's play-anyway question with no
//! window).
//!
//! On Windows Electron shows a task dialog (shell/browser/ui/message_box_win.cc), and so does this,
//! built the same way: the title is the app's name when none is given (a task dialog cannot have
//! none); "question" and "info" show the information icon; with a `detail` the message is the main
//! instruction and the detail the content, without one the message is the content; buttons whose
//! label is OK, Yes, No, Cancel, Retry or Close (any case) are the dialog's own buttons, the others
//! its custom buttons (ids from 100), shown as command links (`noLink` is false); `defaultId`
//! above 0 asks for button `100 + defaultId`, which names no button when that one is a common
//! button (the dialog then defaults to its first button, as Electron's does: seen with the replay
//! question, whose "Play anyway" is the default although `defaultId` is Cancel); the answer is the
//! pressed button's index, and `cancelId` when the dialog was closed otherwise. With a window the
//! box is owned by it (the window is disabled while it shows). Seen with Electron 34 on this PC
//! (PORT_NOTES.md, "Host services (22a)"): the same window class, title, buttons, button styles and
//! answers.
//!
//! macOS and Linux: `rfd`'s message dialog (NSAlert, GTK), whose button layout is not Electron's
//! there. Not built.

/// `MessageBoxOptions` as the crates give it (Electron's names).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageBox {
    /// `type`: "none", "info", "error", "question" or "warning".
    pub kind: String,
    pub buttons: Vec<String>,
    pub default_id: u32,
    pub cancel_id: u32,
    pub title: Option<String>,
    pub message: String,
    pub detail: String,
}

/// The first custom button's id (message_box_win.cc `kIDStart`).
const ID_START: i32 = 100;

/// A common button of the task dialog: its flag and the id it answers with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Common {
    Ok,
    Yes,
    No,
    Cancel,
    Retry,
    Close,
}

impl Common {
    /// message_box_win.cc `GetCommonID`: the label in ASCII lower case.
    pub fn of(label: &str) -> Option<Common> {
        match label.to_ascii_lowercase().as_str() {
            "ok" => Some(Common::Ok),
            "yes" => Some(Common::Yes),
            "no" => Some(Common::No),
            "cancel" => Some(Common::Cancel),
            "retry" => Some(Common::Retry),
            "close" => Some(Common::Close),
            _ => None,
        }
    }

    /// The dialog's answer for it (IDOK, IDYES, ...).
    pub fn id(self) -> i32 {
        match self {
            Common::Ok => 1,
            Common::Cancel => 2,
            Common::Retry => 4,
            Common::Yes => 6,
            Common::No => 7,
            Common::Close => 8,
        }
    }

    /// `TDCBF_*`.
    pub fn flag(self) -> i32 {
        match self {
            Common::Ok => 0x1,
            Common::Yes => 0x2,
            Common::No => 0x4,
            Common::Cancel => 0x8,
            Common::Retry => 0x10,
            Common::Close => 0x20,
        }
    }
}

/// The icon at the top: `TD_INFORMATION_ICON`, `TD_WARNING_ICON`, `TD_ERROR_ICON`, or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    None,
    Information,
    Warning,
    Error,
}

/// What the task dialog is given (`TASKDIALOGCONFIG`), worked out as message_box_win.cc does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogPlan {
    pub title: String,
    pub icon: Icon,
    pub main_instruction: Option<String>,
    pub content: String,
    /// `dwCommonButtons`.
    pub common_buttons: i32,
    /// `pButtons`: (id, label).
    pub custom_buttons: Vec<(i32, String)>,
    /// `TDF_USE_COMMAND_LINKS`.
    pub command_links: bool,
    /// `nDefaultButton` (0: the dialog's own choice, its first button).
    pub default_button: i32,
    /// The dialog's answer for each common button: (id, button index).
    pub common_answers: Vec<(i32, u32)>,
    pub cancel_id: u32,
}

impl DialogPlan {
    /// `app_name`: `app.getName()`.
    pub fn new(options: &MessageBox, app_name: &str) -> Self {
        let title = match options.title.as_deref() {
            Some(title) if !title.is_empty() => title.to_string(),
            // "TaskDialogIndirect doesn't allow empty name, if we set empty title it will show
            // "electron.exe" in title."
            _ => app_name.to_string(),
        };
        let icon = match options.kind.as_str() {
            "info" | "question" => Icon::Information,
            "warning" => Icon::Warning,
            "error" => Icon::Error,
            _ => Icon::None,
        };
        let (main_instruction, content) = if options.detail.is_empty() {
            (None, options.message.clone())
        } else {
            (Some(options.message.clone()), options.detail.clone())
        };
        let mut common_buttons = 0;
        let mut custom_buttons = Vec::new();
        let mut common_answers = Vec::new();
        // Electron's lib/browser/api/dialog.ts: no buttons is one "OK" on Windows.
        let buttons: Vec<String> = if options.buttons.is_empty() { vec!["OK".to_string()] } else { options.buttons.clone() };
        for (index, label) in buttons.iter().enumerate() {
            match Common::of(label) {
                Some(common) => {
                    // (A label given twice answers with its last index, as `id_map[id] = i`.)
                    common_answers.retain(|(id, _)| *id != common.id());
                    common_answers.push((common.id(), index as u32));
                    common_buttons |= common.flag();
                }
                None => custom_buttons.push((index as i32 + ID_START, label.clone())),
            }
        }
        let command_links = !custom_buttons.is_empty();
        let default_button = if options.default_id > 0 { ID_START + options.default_id as i32 } else { 0 };
        DialogPlan { title, icon, main_instruction, content, common_buttons, custom_buttons, command_links, default_button, common_answers, cancel_id: options.cancel_id }
    }

    /// The pressed button's id as the answer's `response`.
    pub fn response(&self, pressed: i32) -> u32 {
        if let Some((_, index)) = self.common_answers.iter().find(|(id, _)| *id == pressed) {
            *index
        } else if pressed >= ID_START {
            (pressed - ID_START) as u32
        } else {
            self.cancel_id
        }
    }
}

/// `dialog.showMessageBox`: the index of the button pressed. `owner`: the window that owns the box
/// (its native handle), `None` for a free box. Runs on a thread of its own, as Electron's does.
pub async fn show_message_box(options: MessageBox, app_name: String, owner: Option<isize>) -> u32 {
    // Linux: message_box_gtk.cc's GtkMessageDialog (linux/dialogs.rs).
    #[cfg(target_os = "linux")]
    {
        let _ = app_name;
        return crate::linux::dialogs::message_box(options, owner.is_some()).await;
    }
    // macOS: message_box_mac.mm's NSAlert (mac/dialogs.rs).
    #[cfg(target_os = "macos")]
    {
        let _ = app_name;
        return crate::mac::dialogs::message_box(options, owner.is_some()).await;
    }
    #[allow(unreachable_code)]
    let plan = DialogPlan::new(&options, &app_name);
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(show(&plan, owner));
    });
    rx.await.unwrap_or(options.cancel_id)
}

#[cfg(windows)]
fn show(plan: &DialogPlan, owner: Option<isize>) -> u32 {
    match windows_dialog::show(plan, owner) {
        Ok(pressed) => plan.response(pressed),
        Err(err) => {
            log::warn!("The message box could not be shown: {err}");
            plan.cancel_id
        }
    }
}

#[cfg(not(windows))]
fn show(plan: &DialogPlan, _owner: Option<isize>) -> u32 {
    // Not built: rfd's dialog has up to three buttons named by a fixed set, so the labels are put
    // on Ok/Cancel in order; the answer is the index of the one pressed.
    let mut dialog = rfd::MessageDialog::new().set_title(&plan.title).set_description(match &plan.main_instruction {
        Some(main) => format!("{main}\n\n{}", plan.content),
        None => plan.content.clone(),
    });
    dialog = dialog.set_level(match plan.icon {
        Icon::Warning => rfd::MessageLevel::Warning,
        Icon::Error => rfd::MessageLevel::Error,
        _ => rfd::MessageLevel::Info,
    });
    let labels: Vec<String> = {
        let mut all: Vec<(u32, String)> = plan.custom_buttons.iter().map(|(id, label)| ((*id - ID_START) as u32, label.clone())).collect();
        all.extend(plan.common_answers.iter().map(|(id, index)| (*index, common_label(*id).to_string())));
        all.sort_by_key(|(index, _)| *index);
        all.into_iter().map(|(_, label)| label).collect()
    };
    let result = match labels.as_slice() {
        [one] => dialog.set_buttons(rfd::MessageButtons::OkCustom(one.clone())).show(),
        [one, two, ..] => dialog.set_buttons(rfd::MessageButtons::OkCancelCustom(one.clone(), two.clone())).show(),
        [] => dialog.show(),
    };
    match result {
        rfd::MessageDialogResult::Custom(label) => labels.iter().position(|l| *l == label).map(|i| i as u32).unwrap_or(plan.cancel_id),
        rfd::MessageDialogResult::Ok => 0,
        _ => plan.cancel_id,
    }
}

#[cfg(not(windows))]
fn common_label(id: i32) -> &'static str {
    match id {
        1 => "OK",
        2 => "Cancel",
        4 => "Retry",
        6 => "Yes",
        7 => "No",
        _ => "Close",
    }
}

#[cfg(windows)]
mod windows_dialog {
    use super::{DialogPlan, Icon};
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{HWND, S_OK};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
    use windows::Win32::UI::Controls::{
        TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TASKDIALOG_BUTTON, TASKDIALOG_COMMON_BUTTON_FLAGS, TASKDIALOG_FLAGS, TDF_ALLOW_DIALOG_CANCELLATION,
        TDF_POSITION_RELATIVE_TO_WINDOW, TDF_SIZE_TO_CONTENT, TDF_USE_COMMAND_LINKS, TD_ERROR_ICON, TD_INFORMATION_ICON, TD_WARNING_ICON,
    };

    type TaskDialogIndirect = unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut i32) -> windows::core::HRESULT;

    /// The pressed button's id. TaskDialogIndirect is looked up when called: it is in version 6 of
    /// the common controls only, which the launcher's manifest asks for (tauri-build's) and a test
    /// program does not have.
    pub fn show(plan: &DialogPlan, owner: Option<isize>) -> Result<i32, String> {
        // SAFETY: the configuration's strings and buttons live until the call returns.
        unsafe {
            let library = LoadLibraryW(&HSTRING::from("comctl32.dll")).map_err(|err| err.to_string())?;
            let Some(address) = GetProcAddress(library, windows::core::s!("TaskDialogIndirect")) else {
                return Err("this program has no task dialog (version 6 of the common controls)".to_string());
            };
            let task_dialog: TaskDialogIndirect = std::mem::transmute(address);
            let title = HSTRING::from(plan.title.as_str());
            let main = plan.main_instruction.as_deref().map(HSTRING::from);
            let content = HSTRING::from(plan.content.as_str());
            let labels: Vec<HSTRING> = plan.custom_buttons.iter().map(|(_, label)| HSTRING::from(label.as_str())).collect();
            let buttons: Vec<TASKDIALOG_BUTTON> =
                plan.custom_buttons.iter().zip(&labels).map(|((id, _), label)| TASKDIALOG_BUTTON { nButtonID: *id, pszButtonText: PCWSTR(label.as_ptr()) }).collect();
            let mut flags = TDF_SIZE_TO_CONTENT | TDF_ALLOW_DIALOG_CANCELLATION;
            if owner.is_some() {
                flags |= TDF_POSITION_RELATIVE_TO_WINDOW;
            }
            if plan.command_links {
                flags |= TDF_USE_COMMAND_LINKS;
            }
            let icon = match plan.icon {
                Icon::Information => TD_INFORMATION_ICON,
                Icon::Warning => TD_WARNING_ICON,
                Icon::Error => TD_ERROR_ICON,
                Icon::None => PCWSTR::null(),
            };
            let config = TASKDIALOGCONFIG {
                cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
                hwndParent: HWND(owner.unwrap_or(0) as *mut std::ffi::c_void),
                hInstance: GetModuleHandleW(None).map(Into::into).unwrap_or_default(),
                dwFlags: TASKDIALOG_FLAGS(flags.0),
                dwCommonButtons: TASKDIALOG_COMMON_BUTTON_FLAGS(plan.common_buttons),
                pszWindowTitle: PCWSTR(title.as_ptr()),
                Anonymous1: TASKDIALOGCONFIG_0 { pszMainIcon: icon },
                pszMainInstruction: main.as_ref().map(|m| PCWSTR(m.as_ptr())).unwrap_or(PCWSTR::null()),
                pszContent: PCWSTR(content.as_ptr()),
                cButtons: buttons.len() as u32,
                pButtons: if buttons.is_empty() { std::ptr::null() } else { buttons.as_ptr() },
                nDefaultButton: plan.default_button,
                ..Default::default()
            };
            let mut pressed = 0i32;
            let result = task_dialog(&config, &mut pressed, std::ptr::null_mut(), std::ptr::null_mut());
            if result != S_OK {
                return Err(windows::core::Error::from(result).to_string());
            }
            Ok(pressed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adopt() -> MessageBox {
        MessageBox {
            kind: "question".into(),
            buttons: vec!["Use these files".into(), "Cancel".into()],
            default_id: 0,
            cancel_id: 1,
            title: None,
            message: "E:\\games already has game files.".into(),
            detail: "Use them? The game files in D:\\old are deleted.".into(),
        }
    }

    #[test]
    fn confirm_adopt_game_files_is_a_command_link_and_a_cancel_button_titled_with_the_app_name() {
        let plan = DialogPlan::new(&adopt(), "Brawl Online-dev");
        assert_eq!(plan.title, "Brawl Online-dev");
        assert_eq!(plan.icon, Icon::Information);
        assert_eq!(plan.main_instruction.as_deref(), Some("E:\\games already has game files."));
        assert_eq!(plan.content, "Use them? The game files in D:\\old are deleted.");
        assert_eq!(plan.custom_buttons, vec![(100, "Use these files".to_string())]);
        assert_eq!(plan.common_buttons, 0x8);
        assert!(plan.command_links);
        assert_eq!(plan.default_button, 0);
        // Seen with Electron: Cancel (IDCANCEL), the box closed (IDCANCEL too) and the link.
        assert_eq!(plan.response(2), 1);
        assert_eq!(plan.response(100), 0);
    }

    #[test]
    fn the_replay_question_asks_for_a_default_button_that_does_not_exist_as_electron_does() {
        let options = MessageBox {
            buttons: vec!["Play anyway".into(), "Cancel".into()],
            default_id: 1,
            title: Some("Replay".into()),
            ..adopt()
        };
        let plan = DialogPlan::new(&options, "Brawl Online-dev");
        assert_eq!(plan.title, "Replay");
        // 101 names no button (Cancel is IDCANCEL): the dialog keeps its first one as the default.
        assert_eq!(plan.default_button, 101);
        assert_eq!(plan.response(2), 1);
    }

    #[test]
    fn without_a_detail_the_message_is_the_content_and_nothing_is_highlighted() {
        let options = MessageBox { detail: String::new(), kind: "none".into(), ..adopt() };
        let plan = DialogPlan::new(&options, "X");
        assert_eq!(plan.main_instruction, None);
        assert_eq!(plan.content, "E:\\games already has game files.");
        assert_eq!(plan.icon, Icon::None);
    }

    #[test]
    fn common_labels_in_any_case_are_the_dialog_s_own_buttons_and_an_unknown_answer_is_cancel_id() {
        let options = MessageBox { buttons: vec!["yes".into(), "NO".into(), "Ok".into(), "Later".into()], cancel_id: 3, ..adopt() };
        let plan = DialogPlan::new(&options, "X");
        assert_eq!(plan.common_buttons, 0x2 | 0x4 | 0x1);
        assert_eq!(plan.custom_buttons, vec![(103, "Later".to_string())]);
        assert_eq!((plan.response(6), plan.response(7), plan.response(1), plan.response(103)), (0, 1, 2, 3));
        assert_eq!(plan.response(8), 3);
        let none = DialogPlan::new(&MessageBox { buttons: vec![], ..adopt() }, "X");
        assert_eq!(none.common_buttons, 0x1);
        assert!(!none.command_links);
    }
}
