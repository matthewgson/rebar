//! Apple's menu bar, which is where Rebar is. It can hide until the pointer pushes against the top of the
//! display. System Settings changes that in the same three steps as here, and none needs a permission: it
//! saves the choice, which is what apps go by, tells the window server with a private function, and lets
//! everybody know.

use crate::ffi::{Cf, Id, NIL, boolean, class, kCFBooleanTrue, msg, name, number};
use crate::sys::spaces::{connection, function};
use std::ffi::c_void;

unsafe extern "C" {
    static kCFPreferencesAnyApplication: Id;
    static kCFPreferencesCurrentUser: Id;
    static kCFPreferencesAnyHost: Id;
    fn CFPreferencesCopyValue(key: Id, app: Id, user: Id, host: Id) -> Id;
    fn CFPreferencesSetValue(key: Id, v: Id, app: Id, user: Id, host: Id);
    fn CFPreferencesSynchronize(app: Id, user: Id, host: Id) -> u8;
}

/// Tells every app, and Rebar as well.
pub const CHANGED: &str = "AppleInterfaceMenuBarHidingChangedNotification";
pub const SETTINGS: &str = "x-apple.systempreferences:com.apple.ControlCenter-Settings.extension";
const SAVED: &str = "_HIHideMenuBar";

type Set = unsafe extern "C" fn(i32, u8) -> i32;

/// Whether it stays on the display. The saved choice says so; the window server's own answer is at times wrong.
pub fn shown() -> bool {
    let saved = unsafe {
        CFPreferencesSynchronize(kCFPreferencesAnyApplication, kCFPreferencesCurrentUser, kCFPreferencesAnyHost);
        Cf::own(CFPreferencesCopyValue(name!(SAVED), kCFPreferencesAnyApplication, kCFPreferencesCurrentUser, kCFPreferencesAnyHost))
    };
    !saved.is_some_and(|v| boolean(v.id()).or(number(v.id()).map(|n| n != 0.0)) == Some(true))
}

/// From now on, also after a restart of the Mac. Whether that worked.
pub fn hide() -> bool {
    unsafe {
        CFPreferencesSetValue(name!(SAVED), kCFBooleanTrue, kCFPreferencesAnyApplication, kCFPreferencesCurrentUser, kCFPreferencesAnyHost);
        CFPreferencesSynchronize(kCFPreferencesAnyApplication, kCFPreferencesCurrentUser, kCFPreferencesAnyHost);
        if let (Some(c), Some(set)) = (connection(), function(c"SLSSetMenuBarAutohideEnabled")) {
            std::mem::transmute::<*mut c_void, Set>(set)(c, 1);
        }
    }
    let all = msg!(Id; class(c"NSDistributedNotificationCenter"), c"defaultCenter");
    msg!((); all, c"postNotificationName:object:userInfo:deliverImmediately:", Id = name!(CHANGED), Id = NIL, Id = NIL, u8 = 1);
    !shown()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_still_has_both() {
        assert!(connection().is_some() && function(c"SLSSetMenuBarAutohideEnabled").is_some());
        let o = std::process::Command::new("defaults").args(["read", "NSGlobalDomain", SAVED]).output().unwrap();
        assert_eq!(shown(), !String::from_utf8_lossy(&o.stdout).starts_with('1'));
    }
}
