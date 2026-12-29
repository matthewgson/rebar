//! Which displays show a full-screen app. macOS has no public way to ask, so this uses the private
//! one of its window server. Should it ever go away, the bar stays visible.

use crate::ffi::{Cf, Id, class, field, items, msg, number, string};
use std::ffi::{CStr, c_char, c_void};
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

/// One of the window server's private functions, if this macOS has it.
pub fn function(name: &CStr) -> Option<*mut c_void> {
    static LIB: OnceLock<usize> = OnceLock::new();
    let lib = *LIB.get_or_init(|| unsafe { dlopen(c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight".as_ptr(), 1) } as usize);
    let f = unsafe { dlsym(lib as *mut c_void, name.as_ptr()) };
    (lib != 0 && !f.is_null()).then_some(f)
}
/// What those functions want to know first: who asks.
pub fn connection() -> Option<i32> {
    function(c"SLSMainConnectionID").map(|f| unsafe { std::mem::transmute::<*mut c_void, Connection>(f)() })
}
fn spaces() -> Option<Cf> {
    let (c, copy) = (connection()?, function(c"SLSCopyManagedDisplaySpaces")?);
    Cf::own(unsafe { std::mem::transmute::<*mut c_void, Copy>(copy)(c) })
}

/// Of the given displays, those that show a full-screen Space now.
pub fn full(displays: &[u32]) -> Vec<u32> {
    let Some(all) = spaces() else { return vec![] };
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
        let all = spaces().expect("the private functions");
        let names: Vec<String> = items(all.id()).into_iter().filter_map(|d| string(field(d, "Display Identifier"))).collect();
        let displays: Vec<u32> = crate::window::screens().iter().map(|s| s.id).collect();
        assert!(names.iter().any(|n| n == "Main") || displays.iter().all(|d| names.contains(&uuid(*d).unwrap())), "{names:?} {displays:?}");
    }
}
