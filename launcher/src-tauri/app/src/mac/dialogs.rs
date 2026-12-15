//! Electron's `dialog.showMessageBox` on macOS (shell/browser/ui/message_box_mac.mm): an NSAlert
//! with the message as its text and the detail as its informative text; "warning" and "error" are
//! the critical style, "info" the informational one, others NSAlert's own; the buttons are added in
//! order, each tagged with its index (the answer), the first one the default (Return) unless
//! `defaultId` names another, and `cancelId`'s answering Escape. With a window the alert is a sheet
//! on it; without one it is a modal alert of its own. The title is not shown on macOS (an NSAlert
//! has none), as in Electron.

use crate::host::message_box::MessageBox;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSAlert, NSAlertStyle, NSButton, NSModalResponse};
use objc2_foundation::NSString;
use std::sync::{Arc, Mutex};

/// The alert for `options`, made as message_box_mac.mm `CreateNSAlert` makes it.
fn alert(options: &MessageBox, mtm: MainThreadMarker) -> Retained<NSAlert> {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(&options.message));
    alert.setInformativeText(&NSString::from_str(&options.detail));
    match options.kind.as_str() {
        "info" => alert.setAlertStyle(NSAlertStyle::Informational),
        // "NSWarningAlertStyle shows the app icon while NSAlertStyleCritical shows a warning icon
        // with an app icon badge. Since there is no error variant, lets just use
        // NSAlertStyleCritical."
        "warning" | "error" => alert.setAlertStyle(NSAlertStyle::Critical),
        _ => {}
    }
    // An NSAlert with no buttons has its own OK (answering 1000); Electron's callers always give
    // some, and the other systems' boxes answer 0 for their OK.
    let labels: Vec<String> = if options.buttons.is_empty() { vec!["OK".to_string()] } else { options.buttons.clone() };
    let buttons: Vec<Retained<NSButton>> = labels
        .iter()
        .enumerate()
        .map(|(index, label)| {
            // "An empty title causes crash on macOS."
            let title = if label.is_empty() { "(empty)" } else { label.as_str() };
            let button = alert.addButtonWithTitle(&NSString::from_str(title));
            button.setTag(index as isize);
            button
        })
        .collect();
    let count = buttons.len() as u32;
    if options.default_id < count {
        // "The first button added gets set as the default selected. So remove that default, and make
        // the requested button the default."
        buttons[0].setKeyEquivalent(&NSString::from_str(""));
        buttons[options.default_id as usize].setKeyEquivalent(&NSString::from_str("\r"));
    }
    if options.cancel_id < count {
        buttons[options.cancel_id as usize].setKeyEquivalent(&NSString::from_str("\u{1b}"));
    }
    if options.cancel_id == options.default_id && options.default_id < count {
        buttons[options.default_id as usize].highlight(true);
    }
    alert
}

/// The answer for the alert's response: the pressed button's tag (its index).
fn answer(response: NSModalResponse, options: &MessageBox) -> u32 {
    let count = options.buttons.len().max(1) as isize;
    if (0..count).contains(&response) {
        response as u32
    } else {
        options.cancel_id
    }
}

/// `dialog.showMessageBox([window], options)`: the index of the button pressed. `owned`: on the
/// launcher's window (a sheet), else an alert of its own.
pub async fn message_box(options: MessageBox, owned: bool) -> u32 {
    let cancel_id = options.cancel_id;
    let Some((app, _)) = crate::window::app() else { return cancel_id };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx = Arc::new(Mutex::new(Some(tx)));
    let posted = app.run_on_main_thread(move || {
        let mtm = MainThreadMarker::new().expect("Tauri's main thread");
        let alert = alert(&options, mtm);
        let main = if owned { crate::window::app().and_then(|(app, _)| crate::window::main_window(app)) } else { None };
        let sheet_on = main.as_ref().and_then(|window| super::ns_window(window, mtm)).filter(|window| window.isVisible());
        match sheet_on {
            Some(window) => {
                let for_answer = tx.clone();
                let done = RcBlock::new(move |response: NSModalResponse| {
                    if let Some(tx) = for_answer.lock().unwrap().take() {
                        let _ = tx.send(answer(response, &options));
                    }
                });
                alert.beginSheetModalForWindow_completionHandler(window, Some(&done));
            }
            None => {
                let response = alert.runModal();
                if let Some(tx) = tx.lock().unwrap().take() {
                    let _ = tx.send(answer(response, &options));
                }
            }
        }
    });
    if posted.is_err() {
        return cancel_id;
    }
    rx.await.unwrap_or(cancel_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question() -> MessageBox {
        MessageBox {
            kind: "question".into(),
            buttons: vec!["Use these files".into(), "Cancel".into()],
            default_id: 0,
            cancel_id: 1,
            title: None,
            message: "m".into(),
            detail: "d".into(),
        }
    }

    #[test]
    fn the_answer_is_the_buttons_index_and_anything_else_is_cancel() {
        assert_eq!(answer(0, &question()), 0);
        assert_eq!(answer(1, &question()), 1);
        assert_eq!(answer(1000, &question()), 1);
        assert_eq!(answer(-1, &question()), 1);
    }
}
