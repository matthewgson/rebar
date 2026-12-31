//! Windows that show layers and report the pointer. They float over everything and never make
//! Rebar the active app: only an open menu takes the keyboard, and gives it back when it closes.

use crate::app::{Event, post};
use crate::ffi::{Cf, Id, Layer, NIL, Point, Rect, class, cfstr, field, items, msg, name, number, subclass};
use std::ffi::c_void;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mouse {
    Move,
    Leave,
    Down,
    Alternate,
    Drag,
    Up,
    /// Points scrolled: as the content moves, and as the fingers move.
    Wheel(f64, f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// In AppKit's coordinates: the main screen's lower left corner is the origin, y runs up.
    pub frame: Rect,
    pub scale: f64,
    /// Left and right edge of the camera housing.
    pub notch: Option<(f64, f64)>,
    pub id: u32,
}

impl Screen {
    /// Whether the pointer is on it. In AppKit's coordinates its very top is at `y + h`, and `y` belongs to the
    /// display below.
    pub fn holds(&self, p: Point) -> bool {
        let f = self.frame;
        p.x >= f.x && p.x < f.right() && p.y > f.y && p.y <= f.y + f.h
    }
}

pub fn screens() -> Vec<Screen> {
    let one = |s: Id| {
        let frame = msg!(Rect; s, c"frame");
        let (l, r) = (msg!(Rect; s, c"auxiliaryTopLeftArea"), msg!(Rect; s, c"auxiliaryTopRightArea"));
        Screen {
            notch: (l.w > 0.0 && r.w > 0.0).then_some((l.w, frame.w - r.w)),
            frame,
            scale: msg!(f64; s, c"backingScaleFactor"),
            id: number(field(msg!(Id; s, c"deviceDescription"), "NSScreenNumber")).unwrap_or(0.0) as u32,
        }
    };
    items(msg!(Id; class(c"NSScreen"), c"screens")).into_iter().map(one).collect()
}

/// Where the pointer is, in AppKit's coordinates.
pub fn pointer() -> Point {
    msg!(Point; class(c"NSEvent"), c"mouseLocation")
}

/// Pictures for documentation and tests are taken of windows below the desktop picture, which
/// ignore the mouse: nobody working on the Mac notices them.
pub fn ghost() -> bool {
    static G: OnceLock<bool> = OnceLock::new();
    *G.get_or_init(|| std::env::var_os("REBAR_GHOST").is_some())
}

pub struct Window {
    win: Cf,
    view: Cf,
    pub root: Layer,
}

fn report(view: Id, event: Id, act: Mouse) {
    let (p, size) = (msg!(Point; event, c"locationInWindow"), msg!(Rect; view, c"bounds"));
    let window = msg!(Id; view, c"window") as usize;
    post(Event::Mouse { window, act, at: Point { x: p.x, y: size.h - p.y } });
}

fn view_class() -> Id {
    macro_rules! on {
        ($n:ident, $act:expr) => {
            extern "C" fn $n(v: Id, _: Id, e: Id) {
                report(v, e, $act);
            }
        };
    }
    on!(moved, Mouse::Move);
    on!(left, Mouse::Leave);
    on!(down, Mouse::Down);
    on!(up, Mouse::Up);
    on!(alternate, Mouse::Alternate);
    on!(dragged, Mouse::Drag);
    extern "C" fn wheel(v: Id, _: Id, e: Id) {
        let step = if msg!(u8; e, c"hasPreciseScrollingDeltas") != 0 { 1.0 } else { 10.0 };
        let dy = msg!(f64; e, c"scrollingDeltaY") * step;
        let fingers = if msg!(u8; e, c"isDirectionInvertedFromDevice") != 0 { -dy } else { dy };
        report(v, e, Mouse::Wheel(dy, fingers));
    }
    extern "C" fn yes(_: Id, _: Id, _: Id) -> u8 {
        1
    }
    static C: OnceLock<usize> = OnceLock::new();
    *C.get_or_init(|| {
        let v = c"v@:@";
        subclass(
            c"NSView",
            c"RebarView",
            &[
                (c"mouseMoved:", moved as *const c_void, v),
                (c"mouseEntered:", moved as *const c_void, v),
                (c"mouseExited:", left as *const c_void, v),
                (c"mouseDown:", down as *const c_void, v),
                (c"mouseUp:", up as *const c_void, v),
                (c"mouseDragged:", dragged as *const c_void, v),
                (c"rightMouseDown:", alternate as *const c_void, v),
                (c"scrollWheel:", wheel as *const c_void, v),
                (c"acceptsFirstMouse:", yes as *const c_void, c"B@:@"),
            ],
        ) as usize
    }) as Id
}

/// A panel that can take the keyboard while another app stays active.
fn panel_class() -> Id {
    extern "C" fn yes(_: Id, _: Id) -> u8 {
        1
    }
    extern "C" fn key(_: Id, _: Id, e: Id) {
        let mut text = crate::ffi::string(msg!(Id; e, c"charactersIgnoringModifiers")).unwrap_or_default();
        if !text.is_ascii() {
            // Where j types ㅓ or о, it is still j together with ⌘.
            text = crate::ffi::string(msg!(Id; e, c"charactersByApplyingModifiers:", usize = 1 << 20)).unwrap_or(text);
        }
        post(Event::Key { code: msg!(u16; e, c"keyCode"), text });
    }
    extern "C" fn cancel(_: Id, _: Id, _: Id) {
        post(Event::Key { code: 53, text: String::new() });
    }
    /// Without an Edit menu, nothing else would make ⌘V paste a password.
    extern "C" fn shortcut(w: Id, _: Id, e: Id) -> u8 {
        let command = msg!(usize; e, c"modifierFlags") & 1 << 20 != 0;
        let typed = crate::ffi::string(msg!(Id; e, c"charactersIgnoringModifiers"));
        let action = match typed.as_deref() {
            Some("v") if command => c"paste:",
            Some("a") if command => c"selectAll:",
            _ => return 0,
        };
        msg!(u8; msg!(Id; class(c"NSApplication"), c"sharedApplication"), c"sendAction:to:from:", Id = crate::ffi::sel(action), Id = NIL, Id = w)
    }
    static C: OnceLock<usize> = OnceLock::new();
    *C.get_or_init(|| {
        subclass(
            c"NSPanel",
            c"RebarMenuPanel",
            &[
                (c"canBecomeKeyWindow", yes as *const c_void, c"B@:"),
                (c"keyDown:", key as *const c_void, c"v@:@"),
                (c"cancelOperation:", cancel as *const c_void, c"v@:@"),
                (c"performKeyEquivalent:", shortcut as *const c_void, c"B@:@"),
            ],
        ) as usize
    }) as Id
}

impl Window {
    /// Made hidden. A menu may take the keyboard and has a shadow; a bar does neither.
    pub fn new(frame: Rect, menu: bool) -> Window {
        let c = if menu { panel_class() } else { class(c"NSPanel") };
        // No title bar, does not activate the app; drawn by the window server.
        let w = msg!(Id; msg!(Id; c, c"alloc"), c"initWithContentRect:styleMask:backing:defer:", Rect = frame, usize = 1 << 7, usize = 2, u8 = 0);
        let win = Cf::own(w).expect("a window");
        msg!((); w, c"setReleasedWhenClosed:", u8 = 0);
        msg!((); w, c"setOpaque:", u8 = 0);
        msg!((); w, c"setBackgroundColor:", Id = msg!(Id; class(c"NSColor"), c"clearColor"));
        msg!((); w, c"setHasShadow:", u8 = u8::from(menu));
        msg!((); w, c"setHidesOnDeactivate:", u8 = 0);
        msg!((); w, c"setAnimationBehavior:", isize = 2);
        // On every Space, fixed in Mission Control, not in ⌘`; and `App::spaces` hides it over full-screen apps.
        msg!((); w, c"setCollectionBehavior:", usize = 1 | 1 << 4 | 1 << 6);
        // Just above the menu bar, below real menus.
        let level = if ghost() { -2_147_483_600 } else if menu { 26 } else { 25 };
        msg!((); w, c"setLevel:", isize = level);
        msg!((); w, c"setIgnoresMouseEvents:", u8 = u8::from(ghost()));

        let size = Rect::new(0.0, 0.0, frame.w, frame.h);
        let make = |c: Id| Cf::own(msg!(Id; msg!(Id; c, c"alloc"), c"initWithFrame:", Rect = size)).expect("a view");
        let (view, canvas) = (make(view_class()), make(class(c"NSView")));
        // Width and height follow the window.
        msg!((); canvas.id(), c"setAutoresizingMask:", usize = 2 | 16);
        let root = Layer::root(canvas.id(), size);
        msg!((); view.id(), c"addSubview:", Id = canvas.id());
        msg!((); w, c"setContentView:", Id = view.id());
        // Moves, enters and leaves, whichever app is active, over whatever part is visible.
        let area = msg!(Id; msg!(Id; class(c"NSTrackingArea"), c"alloc"), c"initWithRect:options:owner:userInfo:", Rect = size, usize = 1 | 2 | 0x80 | 0x200, Id = view.id(), Id = NIL);
        if let Some(a) = Cf::own(area) {
            msg!((); view.id(), c"addTrackingArea:", Id = a.id());
        }
        Window { win, view, root }
    }
    pub fn key(&self) -> usize {
        self.win.id() as usize
    }
    pub fn number(&self) -> isize {
        msg!(isize; self.win.id(), c"windowNumber")
    }
    /// In AppKit's coordinates.
    pub fn frame(&self) -> Rect {
        msg!(Rect; self.win.id(), c"frame")
    }
    pub fn place(&self, frame: Rect) {
        msg!((); self.win.id(), c"setFrame:display:", Rect = frame, u8 = 1);
        self.root.frame(Rect::new(0.0, 0.0, frame.w, frame.h));
    }
    pub fn show(&self) {
        msg!((); self.win.id(), c"orderFrontRegardless");
    }
    pub fn take_keyboard(&self) {
        if !ghost() {
            msg!((); self.win.id(), c"makeKeyWindow");
        }
    }
    pub fn has_keyboard(&self) -> bool {
        msg!(u8; self.win.id(), c"isKeyWindow") != 0
    }
    pub fn hide(&self) {
        msg!((); self.win.id(), c"orderOut:", Id = NIL);
    }
    /// The shadow follows the content only when told to.
    pub fn reshadow(&self) {
        msg!((); self.win.id(), c"invalidateShadow");
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.hide();
    }
}

/// A place to type a password, on top of a window's layers.
pub struct Field(Cf, Cf);

impl Field {
    pub fn new(w: &Window, frame: Rect, text: crate::ffi::Argb, hint: &str, observer: Id) -> Field {
        let h = msg!(Rect; w.view.id(), c"bounds").h;
        let frame = Rect { y: h - frame.y - frame.h, ..frame };
        let f = msg!(Id; msg!(Id; class(c"NSSecureTextField"), c"alloc"), c"initWithFrame:", Rect = frame);
        let c = [16, 8, 0].map(|s| f64::from(text >> s & 0xff) / 255.0);
        msg!((); f, c"setTextColor:", Id = msg!(Id; class(c"NSColor"), c"colorWithSRGBRed:green:blue:alpha:", f64 = c[0], f64 = c[1], f64 = c[2], f64 = 1.0));
        msg!((); f, c"setFont:", Id = msg!(Id; class(c"NSFont"), c"systemFontOfSize:", f64 = 13.0));
        msg!((); f, c"setPlaceholderString:", Id = cfstr(hint).id());
        msg!((); f, c"setDrawsBackground:", u8 = 0);
        msg!((); f, c"setBordered:", u8 = 0);
        msg!((); f, c"setFocusRingType:", usize = 1);
        msg!((); f, c"setTarget:", Id = observer);
        msg!((); f, c"setAction:", Id = crate::ffi::sel(c"submit:"));
        // The dark look, so the dots and the hint are light.
        msg!((); f, c"setAppearance:", Id = msg!(Id; class(c"NSAppearance"), c"appearanceNamed:", Id = name!("NSAppearanceNameDarkAqua")));
        msg!((); w.view.id(), c"addSubview:", Id = f);
        msg!(u8; w.win.id(), c"makeFirstResponder:", Id = f);
        Field(Cf::own(f).expect("a field"), w.win.clone())
    }
    pub fn text(&self) -> String {
        crate::ffi::string(msg!(Id; self.0.id(), c"stringValue")).unwrap_or_default()
    }
    pub fn move_to(&self, w: &Window, y: f64, h: f64) {
        let mut r = msg!(Rect; self.0.id(), c"frame");
        r.y = msg!(Rect; w.view.id(), c"bounds").h - y - h;
        msg!((); self.0.id(), c"setFrame:", Rect = r);
    }
}
impl Drop for Field {
    fn drop(&mut self) {
        msg!(u8; self.1.id(), c"makeFirstResponder:", Id = NIL);
        msg!((); self.0.id(), c"removeFromSuperview");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_at_the_top_edge() {
        let on = |y| Screen { frame: Rect::new(0.0, y, 1920.0, 1080.0), scale: 2.0, notch: None, id: 1 };
        let (low, high) = (on(0.0), on(1080.0));
        let holds = |y| (low.holds(Point { x: 5.0, y }), high.holds(Point { x: 5.0, y }));
        assert_eq!((holds(1.0), holds(1080.0), holds(1081.0), holds(2160.0)), ((true, false), (true, false), (false, true), (false, true)));
    }
}
