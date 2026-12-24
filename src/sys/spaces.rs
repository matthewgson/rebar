//! Which displays show a full-screen app. macOS has no public way to ask, so this uses the private
//! one of its window server. Should it ever go away, the bar stays visible.

use crate::ffi::{Cf, Id, class, field, items, msg, number, string};
use std::ffi::{c_char, c_void};
use std::sync::OnceLock;

#[link(name = "ColorSync", kind = "framework")]
unsafe extern "C" {
    fn CGDisplayCreateUUIDFromDisplayID(id: u32) -> Id;
}
unsafe extern "C" {
    fn CFUUIDCreateString(allocator: Id, uuid: Id) -> Id;
    fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
}

type Connection = unsafe extern "C" fn() -> i32;
type Copy = unsafe extern "C" fn(i32) -> Id;

fn server() -> Option<(Connection, Copy)> {
    static S: OnceLock<Option<(Connection, Copy)>> = OnceLock::new();
    *S.get_or_init(|| unsafe {
        let lib = dlopen(c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight".as_ptr(), 1);
        let (a, b) = (dlsym(lib, c"SLSMainConnectionID".as_ptr()), dlsym(lib, c"SLSCopyManagedDisplaySpaces".as_ptr()));
        (!a.is_null() && !b.is_null()).then(|| (std::mem::transmute::<*mut c_void, Connection>(a), std::mem::transmute::<*mut c_void, Copy>(b)))
    })
}

/// Of the given displays, those that show a full-screen Space now.
pub fn full(displays: &[u32]) -> Vec<u32> {
    let Some((connection, copy)) = server() else { return vec![] };
    let Some(all) = Cf::own(unsafe { copy(connection()) }) else { return vec![] };
    let current: Vec<(String, i64)> = items(all.id())
        .into_iter()
        .filter_map(|d| {
            let space = field(d, "Current Space");
            if space.is_null() || msg!(u8; space, c"isKindOfClass:", Id = class(c"NSDictionary")) == 0 {
                return None;
            }
            Some((string(field(d, "Display Identifier"))?, number(field(space, "type"))? as i64))
        })
        .collect();
    among(&current, displays, uuid)
}

const FULL: i64 = 4;

/// If the displays share their Spaces, there is one entry, named "Main".
fn among(current: &[(String, i64)], displays: &[u32], name: impl Fn(u32) -> Option<String>) -> Vec<u32> {
    let is_full = |d: &u32| {
        let own = name(*d);
        current.iter().any(|(n, kind)| *kind == FULL && (n == "Main" || Some(n) == own.as_ref()))
    };
    displays.iter().copied().filter(is_full).collect()
}

fn uuid(display: u32) -> Option<String> {
    let u = Cf::own(unsafe { CGDisplayCreateUUIDFromDisplayID(display) })?;
    let s = Cf::own(unsafe { CFUUIDCreateString(std::ptr::null_mut(), u.id()) })?;
    string(s.id())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_display() {
        let name = |d: u32| Some(format!("U{d}"));
        let now = [("U3".to_string(), FULL), ("U1".to_string(), 0)];
        assert_eq!(among(&now, &[3, 1], name), [3]);
        assert_eq!(among(&[("Main".to_string(), FULL)], &[3, 1], name), [3, 1]);
        assert!(among(&now, &[1, 7], name).is_empty() && among(&[], &[3], name).is_empty());
    }

    #[test]
    fn macos_still_answers() {
        let (connection, copy) = server().expect("the private functions");
        let all = Cf::own(unsafe { copy(connection()) }).unwrap();
        let names: Vec<String> = items(all.id()).into_iter().filter_map(|d| string(field(d, "Display Identifier"))).collect();
        let displays: Vec<u32> = crate::window::screens().iter().map(|s| s.id).collect();
        assert!(names.iter().any(|n| n == "Main") || displays.iter().all(|d| names.contains(&uuid(*d).unwrap())), "{names:?} {displays:?}");
    }
}
