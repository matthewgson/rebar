//! Notification banners. With Apple's menu bar hidden, macOS shows them 16 points below the top of the
//! screen, which is under the bar. Nothing sets that place, but the window that holds them can be moved
//! by a program with the Accessibility permission. macOS undoes that with every banner and says so.

use crate::app::{Topic, changed};
use crate::ffi::{Cf, Id, NIL, Point, Rect, add_source, cfstr, class, dict, items, kCFBooleanTrue, msg, name, string};
use crate::theme::{BAR, TOP};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::time::{Duration, Instant};

type Told = extern "C" fn(Id, Id, Id, *mut c_void);

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: Id) -> u8;
    static kAXTrustedCheckOptionPrompt: Id;
    fn AXUIElementCreateSystemWide() -> Id;
    fn AXUIElementCreateApplication(pid: i32) -> Id;
    fn AXUIElementSetMessagingTimeout(e: Id, secs: f32) -> i32;
    fn AXUIElementCopyAttributeValue(e: Id, attribute: Id, out: *mut Id) -> i32;
    fn AXUIElementSetAttributeValue(e: Id, attribute: Id, v: Id) -> i32;
    fn AXValueCreate(kind: u32, v: *const c_void) -> Id;
    fn AXValueGetValue(v: Id, kind: u32, out: *mut c_void) -> u8;
    fn AXObserverCreate(pid: i32, f: Told, out: *mut Id) -> i32;
    fn AXObserverAddNotification(o: Id, e: Id, name: Id, context: *mut c_void) -> i32;
    fn AXObserverGetRunLoopSource(o: Id) -> Id;
    fn CFRunLoopSourceInvalidate(s: Id);
    fn CGGetActiveDisplayList(most: u32, out: *mut u32, n: *mut u32) -> i32;
    fn CGDisplayBounds(id: u32) -> Rect;
}

const OWNER: &str = "com.apple.notificationcenterui";
/// As much air between the bar and a banner as above the bar.
const DOWN: f64 = TOP + BAR + TOP - 16.0;
const _: () = assert!(DOWN > 0.0);
/// Moves in a minute. Should another program move the window too, the two would never finish.
const MOST: u32 = 60;
/// From macOS's news of a changed permission until it surely holds.
const SOON: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Keep {
    pid: i32,
    app: Option<Cf>,
    observer: Option<Cf>,
    /// Since when the moves are counted, and how many there were.
    moves: Option<(Instant, u32)>,
    /// The last answer about the permission.
    allowed: bool,
}

thread_local! {
    static KEEP: RefCell<Keep> = RefCell::default();
    /// When there was news about the permission.
    static NEWS: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub fn allowed() -> bool {
    KEEP.with_borrow_mut(|k| {
        if NEWS.get().is_none_or(|t| t.elapsed() >= SOON) {
            k.allowed = unsafe { AXIsProcessTrusted() != 0 };
        }
        k.allowed
    })
}

/// Some program's permission is changing. The news comes a little before the change, and macOS keeps
/// what it answers in between until the next news. So nobody may ask until the change is done.
pub fn news() {
    NEWS.set(Some(Instant::now()));
    std::thread::spawn(|| {
        std::thread::sleep(SOON);
        changed(Topic::Banners);
    });
}

/// Have the system ask, if it still does. This also puts Rebar on the list in System Settings.
pub fn ask() {
    unsafe { AXIsProcessTrustedWithOptions(dict(&[(kAXTrustedCheckOptionPrompt, kCFBooleanTrue)]).id()) };
}

/// Move the banners below the bar, or back to where macOS wants them.
pub fn settle(below: bool) {
    if !allowed() {
        return;
    }
    KEEP.with_borrow_mut(|k| {
        k.attach();
        for (w, at, top) in k.windows() {
            let to = Point { x: at.x, y: if below { top + DOWN } else { top } };
            if (at.y - to.y).abs() < 0.5 || !k.may_move() {
                continue;
            }
            if let Some(v) = Cf::own(unsafe { AXValueCreate(1, (&raw const to).cast()) }) {
                unsafe { AXUIElementSetAttributeValue(w.id(), name!("AXPosition"), v.id()) };
                // The move is done later. Asking for the place waits for it, which matters just before quitting.
                frame(w.id());
            }
        }
    });
}

/// How far the window is from the top of its display, for `rebar status`.
pub fn now() -> Option<f64> {
    KEEP.with_borrow(|k| k.windows().first().map(|(_, at, top)| at.y - top))
}

impl Keep {
    /// The windows that hold banners, where they are, and the tops of their displays.
    fn windows(&self) -> Vec<(Cf, Rect, f64)> {
        let Some(all) = self.app.as_ref().and_then(|a| get(a.id(), name!("AXWindows"))) else { return vec![] };
        let displays = displays();
        let one = |w: Id| {
            // The others are widgets on the desktop.
            if get(w, name!("AXSubrole")).and_then(|s| string(s.id())).as_deref() != Some("AXSystemDialog") {
                return None;
            }
            let at = frame(w)?;
            Some((Cf::keep(w)?, at, home(at, &displays)?))
        };
        items(all.id()).into_iter().filter_map(one).collect()
    }

    fn may_move(&mut self) -> bool {
        match &mut self.moves {
            Some((since, n)) if since.elapsed() < Duration::from_secs(60) => {
                *n += 1;
                *n <= MOST
            }
            m => {
                *m = Some((Instant::now(), 1));
                true
            }
        }
    }

    /// Listen to the program that shows the banners. It gets a new process when it is started again.
    fn attach(&mut self) {
        let all = msg!(Id; class(c"NSRunningApplication"), c"runningApplicationsWithBundleIdentifier:", Id = name!(OWNER));
        let Some(pid) = items(all).first().map(|a| msg!(i32; *a, c"processIdentifier")) else { return };
        if pid == self.pid && self.observer.is_some() {
            return;
        }
        if let Some(o) = self.observer.take() {
            unsafe { CFRunLoopSourceInvalidate(AXObserverGetRunLoopSource(o.id())) };
        }
        extern "C" fn told(_: Id, _: Id, _: Id, _: *mut c_void) {
            changed(Topic::Banners);
        }
        unsafe {
            // These calls wait for the other program, for up to six seconds unless told otherwise.
            if let Some(all) = Cf::own(AXUIElementCreateSystemWide()) {
                AXUIElementSetMessagingTimeout(all.id(), 0.25);
            }
            (self.pid, self.app) = (pid, Cf::own(AXUIElementCreateApplication(pid)));
            let mut o = NIL;
            let (Some(app), 0) = (&self.app, AXObserverCreate(pid, told, &mut o)) else { return };
            let Some(o) = Cf::own(o) else { return };
            let heard = ["AXWindowMoved", "AXWindowResized", "AXWindowCreated", "AXApplicationShown", "AXFocusedWindowChanged"].map(|n| AXObserverAddNotification(o.id(), app.id(), cfstr(n).id(), std::ptr::null_mut()));
            // While it starts it does not answer yet: try again next time.
            if heard[0] == 0 {
                add_source(AXObserverGetRunLoopSource(o.id()));
                self.observer = Some(o);
            }
        }
    }
}

fn get(e: Id, attribute: Id) -> Option<Cf> {
    let mut v = NIL;
    let r = unsafe { AXUIElementCopyAttributeValue(e, attribute, &mut v) };
    Cf::own(v).filter(|_| r == 0)
}

fn frame(w: Id) -> Option<Rect> {
    let (at, size) = (get(w, name!("AXPosition"))?, get(w, name!("AXSize"))?);
    let (mut p, mut s) = (Point { x: 0.0, y: 0.0 }, Point { x: 0.0, y: 0.0 });
    let ok = unsafe { AXValueGetValue(at.id(), 1, (&raw mut p).cast()) != 0 && AXValueGetValue(size.id(), 2, (&raw mut s).cast()) != 0 };
    ok.then_some(Rect { x: p.x, y: p.y, w: s.x, h: s.y })
}

/// Like the places of windows, these are from the top left of the main display.
fn displays() -> Vec<Rect> {
    let (mut ids, mut n) = ([0u32; 16], 0u32);
    unsafe { CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut n) };
    ids.iter().take(n as usize).map(|d| unsafe { CGDisplayBounds(*d) }).collect()
}

/// The top of the display a window belongs to. It is as wide as that display and is only ever moved
/// down, so its sides tell; of displays above each other, the one whose top is nearest.
fn home(w: Rect, displays: &[Rect]) -> Option<f64> {
    let same = displays.iter().filter(|d| (d.x - w.x).abs() < 2.0 && (d.w - w.w).abs() < 2.0);
    same.map(|d| d.y).min_by(|a, b| (a - w.y).abs().total_cmp(&(b - w.y).abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As with a window that is just closing, or a program that has just quit.
    #[test]
    fn a_program_that_does_not_answer() {
        let gone = Cf::own(unsafe { AXUIElementCreateApplication(i32::MAX) }).unwrap();
        assert!(get(gone.id(), name!("AXWindows")).is_none() && frame(gone.id()).is_none());
    }

    #[test]
    fn a_window_finds_its_display() {
        let r = |x, y, w, h| Rect { x, y, w, h };
        let all = [r(0.0, 0.0, 2560.0, 1440.0), r(-1728.0, 323.0, 1728.0, 1117.0), r(0.0, 1440.0, 2560.0, 1440.0)];
        assert_eq!(home(r(0.0, 18.0, 2560.0, 1440.0), &all), Some(0.0));
        assert_eq!(home(r(-1728.0, 341.0, 1728.0, 1117.0), &all), Some(323.0));
        assert_eq!(home(r(0.0, 1458.0, 2560.0, 1440.0), &all), Some(1440.0));
        assert_eq!(home(r(8.0, 64.0, 180.0, 180.0), &all), None);
    }
}
