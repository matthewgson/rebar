//! Which displays an app has taken without macOS's full screen: a game, a video player or a presentation
//! whose window covers all of it. Such an app has to hide the menu bar, and macOS tells everybody that it
//! does. A window that is only as large as the display leaves the menu bar alone, and so the bar stays.

use crate::ffi::{Cf, Id, Rect, class, field, items, msg, number};

unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative: u32) -> Id;
    fn CGDisplayBounds(display: u32) -> Rect;
}
const ON_SCREEN: u32 = 1;
const NO_DESKTOP: u32 = 1 << 4;
/// `AutoHideMenuBar` and `HideMenuBar`. The user's own choice to hide the menu bar does not count here.
const HIDES: usize = 1 << 2 | 1 << 3;
/// The level of the bar: whatever is above it is in front of every ordinary window.
const BAR: i64 = 25;

/// A display, and the process that has it.
pub type Taken = (u32, i32);

struct Seen {
    pid: i32,
    level: i64,
    frame: Rect,
}

/// `before` is the last answer: an app keeps a display while another one is active, as long as its window can be seen.
pub fn now(displays: &[u32], before: &[Taken]) -> Vec<Taken> {
    let app = msg!(Id; class(c"NSApplication"), c"sharedApplication");
    let hides = msg!(usize; app, c"currentSystemPresentationOptions") & HIDES != 0;
    if !hides && before.is_empty() {
        return vec![];
    }
    let front = msg!(Id; msg!(Id; class(c"NSWorkspace"), c"sharedWorkspace"), c"frontmostApplication");
    let active = (hides && !front.is_null()).then(|| msg!(i32; front, c"processIdentifier"));
    let displays: Vec<(u32, Rect)> = displays.iter().map(|d| (*d, unsafe { CGDisplayBounds(*d) })).collect();
    among(&windows(), &displays, active, before)
}

/// From front to back, with the places from the top left of the main display. Needs no permission.
fn windows() -> Vec<Seen> {
    let Some(all) = Cf::own(unsafe { CGWindowListCopyWindowInfo(ON_SCREEN | NO_DESKTOP, 0) }) else { return vec![] };
    let one = |w: Id| {
        let (n, b) = (|k: &str| number(field(w, k)), field(w, "kCGWindowBounds"));
        let side = |k: &str| number(field(b, k));
        if n("kCGWindowAlpha")? < 0.1 {
            return None;
        }
        let frame = Rect::new(side("X")?, side("Y")?, side("Width")?, side("Height")?);
        Some(Seen { pid: n("kCGWindowOwnerPID")? as i32, level: n("kCGWindowLayer")? as i64, frame })
    };
    items(all.id()).into_iter().filter_map(one).collect()
}

fn among(windows: &[Seen], displays: &[(u32, Rect)], active: Option<i32>, before: &[Taken]) -> Vec<Taken> {
    let taker = |&(id, d): &(u32, Rect)| {
        let mut above: Vec<i32> = vec![];
        for w in windows.iter().filter(|w| w.level >= 0) {
            let f = w.frame;
            let covers = f.x <= d.x + 1.0 && f.y <= d.y + 1.0 && f.right() >= d.right() - 1.0 && f.y + f.h >= d.y + d.h - 1.0;
            let may = active == Some(w.pid) || before.contains(&(id, w.pid));
            if covers && may && (w.level >= BAR || above.iter().all(|p| *p == w.pid)) {
                return Some((id, w.pid));
            }
            let (wide, high) = (f.right().min(d.right()) - f.x.max(d.x), (f.y + f.h).min(d.y + d.h) - f.y.max(d.y));
            if w.level == 0 && wide > 100.0 && high > 60.0 {
                above.push(w.pid);
            }
        }
        None
    };
    displays.iter().filter_map(taker).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: (u32, Rect) = (3, Rect::new(0.0, 0.0, 1920.0, 1080.0));
    const RIGHT: (u32, Rect) = (1, Rect::new(1920.0, 0.0, 1728.0, 1117.0));
    fn w(pid: i32, level: i64, d: Rect) -> Seen {
        Seen { pid, level, frame: d }
    }
    const SMALL: Rect = Rect::new(200.0, 100.0, 800.0, 600.0);

    #[test]
    fn the_app_in_front_takes_what_it_covers() {
        let all = [w(8, 2, LEFT.1), w(7, 0, LEFT.1), w(9, 0, LEFT.1)];
        assert_eq!(among(&all, &[LEFT, RIGHT], Some(7), &[]), [(3, 7)], "and not the other display");
        // It does not hide the menu bar, or does not cover the display.
        assert!(among(&all, &[LEFT, RIGHT], None, &[]).is_empty());
        assert!(among(&[w(7, 0, SMALL)], &[LEFT], Some(7), &[]).is_empty());
        // Its own small windows may be above.
        assert_eq!(among(&[w(7, 0, SMALL), w(7, 0, LEFT.1)], &[LEFT], Some(7), &[]), [(3, 7)]);
    }

    #[test]
    fn it_keeps_the_display_until_something_is_in_front() {
        let film = w(7, 0, RIGHT.1);
        let had = [(1, 7)];
        // Work goes on at the other display.
        assert_eq!(among(&[w(5, 0, SMALL), film], &[LEFT, RIGHT], None, &had), had);
        let film = w(7, 0, LEFT.1);
        assert!(among(&[w(5, 0, SMALL), film], &[LEFT, RIGHT], None, &[(3, 7)]).is_empty(), "somebody works in front of it");
        // Above the bar, nothing ordinary is in front.
        assert_eq!(among(&[w(5, 0, SMALL), w(7, 26, LEFT.1)], &[LEFT], None, &[(3, 7)]), [(3, 7)]);
        assert!(among(&[w(5, 0, SMALL)], &[LEFT], None, &[(3, 7)]).is_empty(), "it is gone");
    }

    #[test]
    fn macos_still_answers() {
        assert!(windows().iter().all(|w| w.frame.w >= 0.0 && w.pid > 0));
        let displays: Vec<u32> = crate::window::screens().iter().map(|s| s.id).collect();
        assert!(displays.iter().all(|d| unsafe { CGDisplayBounds(*d) }.w > 100.0));
    }
}
