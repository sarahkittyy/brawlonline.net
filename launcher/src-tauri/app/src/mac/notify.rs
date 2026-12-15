//! Electron's `new Notification({ title, body }).show()` on macOS: a notification of the system's
//! (Notification Center), with its default sound, shown also while the launcher is the active app
//! (Electron's presenter answers "present" for its own notifications).
//!
//! Electron 34 still uses the old NSUserNotificationCenter, which needs no permission; this uses
//! its successor, UNUserNotificationCenter, which asks the player once ("Brawl Online would like to
//! send you notifications") before the first one. The center exists only for a program in an app
//! bundle with a bundle id: a development build run from target/ shows none and says why.

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject};
use objc2::{define_class, msg_send, AllocAnyThread};
use objc2_foundation::NSString;
use std::sync::OnceLock;

#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {}

/// `UNNotificationPresentationOptionSound | List | Banner`.
const PRESENT: usize = (1 << 1) | (1 << 3) | (1 << 4);
/// `UNAuthorizationOptionSound | Alert`.
const AUTHORIZE: usize = (1 << 1) | (1 << 2);

define_class!(
    // The center's delegate: its notifications are shown while the launcher is the active app too.
    #[unsafe(super(NSObject))]
    #[name = "PPONotificationPresenter"]
    struct Presenter;

    impl Presenter {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(&self, _center: &AnyObject, _notification: &AnyObject, handler: &block2::Block<dyn Fn(usize)>) {
            handler.call((PRESENT,));
        }
    }
);

/// The center, set up once (its delegate, the permission asked). Err: why there is none.
fn center() -> Result<&'static AnyObject, String> {
    static CENTER: OnceLock<Result<usize, String>> = OnceLock::new();
    let pointer = CENTER.get_or_init(|| {
        // SAFETY: NSBundle and UNUserNotificationCenter class methods; the center and its delegate are
        // kept for the life of the process (the delegate property is weak).
        unsafe {
            let bundle: Retained<AnyObject> = msg_send![objc2::class!(NSBundle), mainBundle];
            let id: Option<Retained<NSString>> = msg_send![&*bundle, bundleIdentifier];
            let path: Retained<NSString> = msg_send![&*bundle, bundlePath];
            if id.is_none() || !path.to_string().ends_with(".app") {
                return Err(format!("the program is not in an app bundle ({path}): macOS has no notifications for it"));
            }
            let class = AnyClass::get(c"UNUserNotificationCenter").ok_or("no UNUserNotificationCenter")?;
            let center: Option<Retained<AnyObject>> = msg_send![class, currentNotificationCenter];
            let center = center.ok_or("no notification center")?;
            let presenter: Retained<Presenter> = msg_send![Presenter::alloc(), init];
            let _: () = msg_send![&*center, setDelegate: &*presenter];
            std::mem::forget(presenter);
            let asked = RcBlock::new(|granted: Bool, error: *mut AnyObject| {
                if !granted.as_bool() {
                    let why = if error.is_null() { String::new() } else { describe(&*error) };
                    log::warn!("Notifications are not allowed for the launcher (System Settings > Notifications){why}");
                }
            });
            let _: () = msg_send![&*center, requestAuthorizationWithOptions: AUTHORIZE, completionHandler: &*asked];
            Ok(Retained::into_raw(center) as usize)
        }
    });
    match pointer {
        // SAFETY: the center kept above, never released.
        Ok(pointer) => Ok(unsafe { &*(*pointer as *const AnyObject) }),
        Err(err) => Err(err.clone()),
    }
}

/// ": <the error's description>".
unsafe fn describe(error: &AnyObject) -> String {
    let text: Option<Retained<NSString>> = msg_send![error, localizedDescription];
    text.map(|t| format!(": {t}")).unwrap_or_default()
}

/// Shows it. Any thread.
pub fn notify(title: &str, body: &str) -> Result<(), String> {
    let center = center()?;
    // SAFETY: UNMutableNotificationContent and UNNotificationRequest made and handed to the center.
    unsafe {
        let content_class = AnyClass::get(c"UNMutableNotificationContent").ok_or("no UNMutableNotificationContent")?;
        let content: Retained<AnyObject> = msg_send![content_class, new];
        let _: () = msg_send![&*content, setTitle: &*NSString::from_str(title)];
        let _: () = msg_send![&*content, setBody: &*NSString::from_str(body)];
        let sound_class = AnyClass::get(c"UNNotificationSound").ok_or("no UNNotificationSound")?;
        let sound: Retained<AnyObject> = msg_send![sound_class, defaultSound];
        let _: () = msg_send![&*content, setSound: &*sound];
        let uuid: Retained<AnyObject> = msg_send![objc2::class!(NSUUID), UUID];
        let identifier: Retained<NSString> = msg_send![&*uuid, UUIDString];
        let request_class = AnyClass::get(c"UNNotificationRequest").ok_or("no UNNotificationRequest")?;
        let nil: *const AnyObject = std::ptr::null();
        let request: Retained<AnyObject> = msg_send![request_class, requestWithIdentifier: &*identifier, content: &*content, trigger: nil];
        let added = RcBlock::new(|error: *mut AnyObject| {
            if !error.is_null() {
                log::warn!("The notification could not be shown{}", describe(&*error));
            }
        });
        let _: () = msg_send![center, addNotificationRequest: &*request, withCompletionHandler: &*added];
    }
    Ok(())
}
