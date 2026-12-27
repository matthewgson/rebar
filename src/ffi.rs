//! Hand-written bindings to the system frameworks, and thin wrappers around them. Apple silicon
//! only: `msg!` relies on its calling convention.

#![allow(non_upper_case_globals)]

use std::ffi::{CStr, c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

pub type Id = *mut c_void;
pub const NIL: Id = null_mut();

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn has(&self, p: Point) -> bool {
        p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.y + self.h
    }
}

// --- Frameworks -----------------------------------------------------------------------------

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}
#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {}
#[link(name = "CoreWLAN", kind = "framework")]
unsafe extern "C" {}
#[link(name = "CoreLocation", kind = "framework")]
unsafe extern "C" {}
#[link(name = "CoreBluetooth", kind = "framework")]
unsafe extern "C" {}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRetain(o: Id) -> Id;
    fn CFRelease(o: Id);
    fn CFGetTypeID(o: Id) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFStringCreateWithBytes(a: Id, b: *const u8, n: isize, enc: u32, ext: u8) -> Id;
    fn CFStringGetCString(s: Id, b: *mut c_char, n: isize, enc: u32) -> u8;
    fn CFStringGetLength(s: Id) -> isize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFBooleanGetValue(b: Id) -> u8;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(n: Id, t: isize, out: *mut c_void) -> u8;
    fn CFArrayGetTypeID() -> usize;
    fn CFArrayGetCount(a: Id) -> isize;
    fn CFArrayGetValueAtIndex(a: Id, i: isize) -> Id;
    fn CFArrayCreate(a: Id, v: *const Id, n: isize, cb: *const c_void) -> Id;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFDictionaryGetValue(d: Id, k: Id) -> Id;
    fn CFDictionaryCreate(a: Id, k: *const Id, v: *const Id, n: isize, kc: *const c_void, vc: *const c_void) -> Id;
    static kCFTypeArrayCallBacks: c_void;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    pub static kCFBooleanTrue: Id;
    pub static kCFRunLoopCommonModes: Id;
    fn CFRunLoopGetMain() -> Id;
    fn CFRunLoopWakeUp(rl: Id);
    fn CFRunLoopAddSource(rl: Id, src: Id, mode: Id);
    fn CFRunLoopSourceCreate(a: Id, order: isize, ctx: *mut SourceContext) -> Id;
    fn CFRunLoopSourceSignal(src: Id);
    fn CFRunLoopTimerCreate(a: Id, at: f64, every: f64, flags: usize, order: isize, f: extern "C" fn(Id, Id), ctx: Id) -> Id;
    fn CFRunLoopAddTimer(rl: Id, t: Id, mode: Id);
    fn CFRunLoopTimerSetNextFireDate(t: Id, at: f64);
    fn CFRunLoopTimerSetTolerance(t: Id, secs: f64);
    fn CFAbsoluteTimeGetCurrent() -> f64;
}

unsafe extern "C" {
    fn objc_getClass(n: *const c_char) -> Id;
    fn sel_registerName(n: *const c_char) -> Id;
    pub fn objc_msgSend();
    fn objc_allocateClassPair(sup: Id, name: *const c_char, extra: usize) -> Id;
    fn objc_registerClassPair(c: Id);
    fn class_addMethod(c: Id, sel: Id, imp: *const c_void, types: *const c_char) -> u8;
    fn objc_autoreleasePoolPush() -> Id;
    fn objc_autoreleasePoolPop(p: Id);
    static _NSConcreteGlobalBlock: c_void;
}

// --- Core Foundation ------------------------------------------------------------------------

/// An owned Core Foundation or Objective-C object.
#[derive(Debug)]
pub struct Cf(Id);

// Reference counts are atomic. Rebar never changes one object from two threads.
unsafe impl Send for Cf {}
unsafe impl Sync for Cf {}

impl Cf {
    /// Take over a reference that a Create/Copy/alloc function returned, or nothing if it had none to give.
    pub fn own(o: Id) -> Option<Cf> {
        // Not `then_some`, which would make a `Cf` even of nothing: dropping that ends the program.
        if o.is_null() { None } else { Some(Cf(o)) }
    }
    /// Keep an object that someone else owns.
    pub fn keep(o: Id) -> Option<Cf> {
        if o.is_null() { None } else { Some(Cf(unsafe { CFRetain(o) })) }
    }
    pub fn id(&self) -> Id {
        self.0
    }
}
impl Clone for Cf {
    fn clone(&self) -> Cf {
        Cf(unsafe { CFRetain(self.0) })
    }
}
impl Drop for Cf {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}

const UTF8: u32 = 0x0800_0100;

pub fn cfstr(s: &str) -> Cf {
    Cf::own(unsafe { CFStringCreateWithBytes(NIL, s.as_ptr(), s.len() as isize, UTF8, 0) }).expect("a string")
}

/// A constant string, created once.
macro_rules! name {
    ($s:expr) => {{
        static S: std::sync::OnceLock<$crate::ffi::Cf> = std::sync::OnceLock::new();
        S.get_or_init(|| $crate::ffi::cfstr($s)).id()
    }};
}
pub(crate) use name;

fn is(o: Id, t: unsafe extern "C" fn() -> usize) -> bool {
    !o.is_null() && unsafe { CFGetTypeID(o) == t() }
}
pub fn string(o: Id) -> Option<String> {
    if !is(o, CFStringGetTypeID) {
        return None;
    }
    unsafe {
        let mut buf = vec![0u8; CFStringGetLength(o) as usize * 4 + 1];
        (CFStringGetCString(o, buf.as_mut_ptr().cast(), buf.len() as isize, UTF8) != 0)
            .then(|| CStr::from_bytes_until_nul(&buf).map(|c| c.to_string_lossy().into_owned()).unwrap_or_default())
    }
}
pub fn boolean(o: Id) -> Option<bool> {
    is(o, CFBooleanGetTypeID).then(|| unsafe { CFBooleanGetValue(o) != 0 })
}
pub fn number(o: Id) -> Option<f64> {
    let mut v = 0f64;
    (is(o, CFNumberGetTypeID) && unsafe { CFNumberGetValue(o, 13, (&raw mut v).cast()) != 0 }).then_some(v)
}
/// The items of an array, borrowed from it.
pub fn items(a: Id) -> Vec<Id> {
    if !is(a, CFArrayGetTypeID) {
        return vec![];
    }
    unsafe { (0..CFArrayGetCount(a)).map(|i| CFArrayGetValueAtIndex(a, i)).collect() }
}
pub fn field(d: Id, key: &str) -> Id {
    if is(d, CFDictionaryGetTypeID) { unsafe { CFDictionaryGetValue(d, cfstr(key).0) } } else { NIL }
}
pub fn array(v: &[Id]) -> Cf {
    Cf::own(unsafe { CFArrayCreate(NIL, v.as_ptr(), v.len() as isize, &raw const kCFTypeArrayCallBacks) }).expect("an array")
}
pub fn dict(kv: &[(Id, Id)]) -> Cf {
    let (k, v): (Vec<Id>, Vec<Id>) = kv.iter().copied().unzip();
    let d = unsafe { CFDictionaryCreate(NIL, k.as_ptr(), v.as_ptr(), kv.len() as isize, &raw const kCFTypeDictionaryKeyCallBacks, &raw const kCFTypeDictionaryValueCallBacks) };
    Cf::own(d).expect("a dictionary")
}

// --- Run loop -------------------------------------------------------------------------------

#[repr(C)]
struct SourceContext {
    version: isize,
    info: Id,
    unused: [Id; 7],
    perform: extern "C" fn(Id),
}

/// Something other threads can poke to have the main thread run a function.
pub struct Signal(Cf);

impl Signal {
    pub fn new(perform: extern "C" fn(Id)) -> Signal {
        let mut c = SourceContext { version: 0, info: NIL, unused: [NIL; 7], perform };
        let s = Cf::own(unsafe { CFRunLoopSourceCreate(NIL, 0, &mut c) }).expect("a run loop source");
        add_source(s.0);
        Signal(s)
    }
    pub fn poke(&self) {
        unsafe {
            CFRunLoopSourceSignal(self.0.0);
            CFRunLoopWakeUp(CFRunLoopGetMain());
        }
    }
}

/// Watch a source on the main thread.
pub fn add_source(s: Id) {
    unsafe { CFRunLoopAddSource(CFRunLoopGetMain(), s, kCFRunLoopCommonModes) }
}

/// A timer on the main run loop that fires when told to.
pub struct Timer(Cf);

impl Timer {
    pub fn new(f: extern "C" fn(Id, Id), slack: f64) -> Timer {
        unsafe {
            let t = Cf::own(CFRunLoopTimerCreate(NIL, 1e12, 1e9, 0, 0, f, NIL)).expect("a timer");
            CFRunLoopTimerSetTolerance(t.0, slack);
            CFRunLoopAddTimer(CFRunLoopGetMain(), t.0, kCFRunLoopCommonModes);
            Timer(t)
        }
    }
    pub fn fire_in(&self, secs: Option<f64>) {
        unsafe { CFRunLoopTimerSetNextFireDate(self.0.0, secs.map_or(1e12, |s| CFAbsoluteTimeGetCurrent() + s.max(0.0))) }
    }
}

// --- Objective-C ----------------------------------------------------------------------------

pub fn class(n: &CStr) -> Id {
    unsafe { objc_getClass(n.as_ptr()) }
}
pub fn sel(n: &CStr) -> Id {
    unsafe { sel_registerName(n.as_ptr()) }
}

/// `msg!(Return; object, c"selector:", Type = argument)`.
macro_rules! msg {
    ($r:ty; $o:expr, $s:expr $(, $t:ty = $a:expr)*) => {{
        type F = unsafe extern "C" fn($crate::ffi::Id, $crate::ffi::Id $(, $t)*) -> $r;
        // One lookup per place in the code.
        static SEL: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let s = *SEL.get_or_init(|| $crate::ffi::sel($s) as usize) as $crate::ffi::Id;
        #[allow(unused_unsafe, clippy::macro_metavars_in_unsafe)]
        let r: $r = unsafe {
            let f = std::mem::transmute::<*const (), F>($crate::ffi::objc_msgSend as *const ());
            f($o, s $(, $a)*)
        };
        r
    }};
}
pub(crate) use msg;

pub fn pooled<T>(f: impl FnOnce() -> T) -> T {
    unsafe {
        let p = objc_autoreleasePoolPush();
        let r = f();
        objc_autoreleasePoolPop(p);
        r
    }
}

/// Whether an object answers to a selector: for private methods that an update may remove.
pub fn knows(o: Id, s: &CStr) -> bool {
    !o.is_null() && msg!(u8; o, c"respondsToSelector:", Id = sel(s)) != 0
}

/// Define a class. Each method: selector, function, type encoding.
pub fn subclass(parent: &CStr, name: &CStr, methods: &[(&CStr, *const c_void, &CStr)]) -> Id {
    unsafe {
        let c = objc_allocateClassPair(class(parent), name.as_ptr(), 0);
        assert!(!c.is_null(), "class {name:?} is new");
        for (s, f, t) in methods {
            class_addMethod(c, sel(s), *f, t.as_ptr());
        }
        objc_registerClassPair(c);
        c
    }
}

pub fn new(class_name: &CStr) -> Cf {
    let o = msg!(Id; class(class_name), c"alloc");
    Cf::own(msg!(Id; o, c"init")).expect("an object")
}

#[repr(C)]
struct Block {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: *const c_void,
    desc: *const [usize; 2],
}

/// A block around a plain function whose first argument is the block itself. Never freed: made
/// once, at startup.
pub fn block(f: extern "C" fn(Id, Id)) -> Id {
    static DESC: [usize; 2] = [0, size_of::<Block>()];
    let b = Block { isa: &raw const _NSConcreteGlobalBlock, flags: 1 << 28, reserved: 0, invoke: f as *const c_void, desc: &raw const DESC };
    Box::into_raw(Box::new(b)).cast()
}

// --- Drawing --------------------------------------------------------------------------------

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGColorCreateSRGB(r: f64, g: f64, b: f64, a: f64) -> Id;
    fn CGColorSpaceCreateWithName(n: Id) -> Id;
    static kCGColorSpaceSRGB: Id;
    fn CGBitmapContextCreate(data: *mut u8, w: usize, h: usize, bits: usize, row: usize, space: Id, info: u32) -> Id;
    fn CGBitmapContextCreateImage(c: Id) -> Id;
    fn CGContextScaleCTM(c: Id, x: f64, y: f64);
    fn CGContextSetRGBFillColor(c: Id, r: f64, g: f64, b: f64, a: f64);
    fn CGContextSetRGBStrokeColor(c: Id, r: f64, g: f64, b: f64, a: f64);
    fn CGContextSetTextPosition(c: Id, x: f64, y: f64);
    fn CGContextSetAllowsFontSmoothing(c: Id, on: bool);
    fn CGContextSetShouldSmoothFonts(c: Id, on: bool);
    fn CGContextMoveToPoint(c: Id, x: f64, y: f64);
    fn CGContextAddLineToPoint(c: Id, x: f64, y: f64);
    fn CGContextClosePath(c: Id);
    fn CGContextFillPath(c: Id);
    fn CGContextStrokePath(c: Id);
    fn CGContextSetLineWidth(c: Id, w: f64);
    fn CGContextSetLineJoin(c: Id, j: i32);
}

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    fn CTFontDescriptorCreateWithAttributes(a: Id) -> Id;
    fn CTFontCreateWithFontDescriptor(d: Id, size: f64, m: *const c_void) -> Id;
    fn CTFontCopyFamilyName(f: Id) -> Id;
    fn CTLineCreateWithAttributedString(s: Id) -> Id;
    fn CTLineCreateTruncatedLine(l: Id, w: f64, kind: u32, token: Id) -> Id;
    fn CTLineDraw(l: Id, c: Id);
    fn CTLineGetTypographicBounds(l: Id, a: *mut f64, d: *mut f64, g: *mut f64) -> f64;
    fn CTLineGetBoundsWithOptions(l: Id, o: usize) -> Rect;
    static kCTFontAttributeName: Id;
    static kCTForegroundColorFromContextAttributeName: Id;
    static kCTFontFamilyNameAttribute: Id;
    static kCTFontStyleNameAttribute: Id;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFAttributedStringCreate(a: Id, s: Id, attrs: Id) -> Id;
}

/// 0xAARRGGBB.
pub type Argb = u32;

fn parts(c: Argb) -> [f64; 4] {
    [16, 8, 0, 24].map(|s| f64::from(c >> s & 0xff) / 255.0)
}
pub fn color(c: Argb) -> Cf {
    let [r, g, b, a] = parts(c);
    Cf::own(unsafe { CGColorCreateSRGB(r, g, b, a) }).expect("a color")
}

pub fn font(family: &str, style: &str, size: f64) -> Cf {
    unsafe {
        let a = dict(&[(kCTFontFamilyNameAttribute, cfstr(family).0), (kCTFontStyleNameAttribute, cfstr(style).0)]);
        let d = Cf::own(CTFontDescriptorCreateWithAttributes(a.0)).expect("a font descriptor");
        Cf::own(CTFontCreateWithFontDescriptor(d.0, size, null())).expect("a font")
    }
}
pub fn family_of(font: &Cf) -> String {
    Cf::own(unsafe { CTFontCopyFamilyName(font.0) }).and_then(|s| string(s.0)).unwrap_or_default()
}

/// One line of text in one font.
pub struct Line(Cf);

/// What a line covers: `ink` is the drawn part, `advance` includes the space after the last letter.
#[derive(Clone, Copy, Debug)]
pub struct Extent {
    pub ink: Rect,
    pub advance: f64,
    pub ascent: f64,
    pub descent: f64,
}

impl Line {
    pub fn new(text: &str, font: &Cf) -> Line {
        unsafe {
            let a = dict(&[(kCTFontAttributeName, font.0), (kCTForegroundColorFromContextAttributeName, kCFBooleanTrue)]);
            let s = Cf::own(CFAttributedStringCreate(NIL, cfstr(text).0, a.0)).expect("a string");
            Line(Cf::own(CTLineCreateWithAttributedString(s.0)).expect("a line"))
        }
    }
    /// Shorten to a width, ending in "…".
    pub fn fit(self, width: f64, font: &Cf) -> Line {
        if self.extent().advance <= width {
            return self;
        }
        let dots = Line::new("…", font);
        match Cf::own(unsafe { CTLineCreateTruncatedLine(self.0.0, width, 1, dots.0.0) }) {
            Some(l) => Line(l),
            None => self,
        }
    }
    pub fn extent(&self) -> Extent {
        let (mut ascent, mut descent) = (0.0, 0.0);
        unsafe {
            let advance = CTLineGetTypographicBounds(self.0.0, &mut ascent, &mut descent, null_mut());
            Extent { ink: CTLineGetBoundsWithOptions(self.0.0, 1 << 3), advance, ascent, descent }
        }
    }
}

/// A picture being drawn: `w` by `h` points, y up.
pub struct Canvas(Cf);

impl Canvas {
    pub fn new(w: f64, h: f64, scale: f64) -> Option<Canvas> {
        static SPACE: OnceLock<Cf> = OnceLock::new();
        let space = SPACE.get_or_init(|| Cf::own(unsafe { CGColorSpaceCreateWithName(kCGColorSpaceSRGB) }).expect("a color space"));
        let (pw, ph) = ((w * scale).ceil() as usize, (h * scale).ceil() as usize);
        unsafe {
            // Premultiplied BGRA: what the window server uses, so nothing is converted later.
            let c = Cf::own(CGBitmapContextCreate(null_mut(), pw, ph, 8, 0, space.0, 2 | 2 << 12))?;
            CGContextScaleCTM(c.0, scale, scale);
            CGContextSetAllowsFontSmoothing(c.0, true);
            CGContextSetShouldSmoothFonts(c.0, true);
            Some(Canvas(c))
        }
    }
    pub fn text(&self, l: &Line, x: f64, y: f64, c: Argb) {
        let [r, g, b, a] = parts(c);
        unsafe {
            CGContextSetRGBFillColor(self.0.0, r, g, b, a);
            CGContextSetTextPosition(self.0.0, x, y);
            CTLineDraw(l.0.0, self.0.0);
        }
    }
    /// A line through points, with the area below it filled lightly.
    pub fn plot(&self, pts: &[Point], c: Argb) {
        let ([r, g, b, a], [Some(first), Some(last)]) = (parts(c), [pts.first(), pts.last()]) else { return };
        unsafe {
            let path = || {
                CGContextMoveToPoint(self.0.0, first.x, first.y);
                pts[1..].iter().for_each(|p| CGContextAddLineToPoint(self.0.0, p.x, p.y));
            };
            path();
            CGContextAddLineToPoint(self.0.0, last.x, 0.0);
            CGContextAddLineToPoint(self.0.0, first.x, 0.0);
            CGContextClosePath(self.0.0);
            CGContextSetRGBFillColor(self.0.0, r, g, b, a * 0.18);
            CGContextFillPath(self.0.0);
            path();
            CGContextSetRGBStrokeColor(self.0.0, r, g, b, a);
            CGContextSetLineWidth(self.0.0, 1.5);
            CGContextSetLineJoin(self.0.0, 1);
            CGContextStrokePath(self.0.0);
        }
    }
    pub fn finish(self) -> Option<Cf> {
        Cf::own(unsafe { CGBitmapContextCreateImage(self.0.0) })
    }
}

/// A Core Animation layer. Coordinates run down from the top left, as `root` sets up.
#[derive(Debug)]
pub struct Layer(Cf);

impl Layer {
    pub fn new() -> Layer {
        Layer(Cf::keep(msg!(Id; class(c"CALayer"), c"layer")).expect("a layer"))
    }
    /// The top layer of a view. AppKit resets the flip of the view's own layer, so this one,
    /// inside it, holds the coordinates.
    pub fn root(view: Id, size: Rect) -> Layer {
        let host = Layer::new();
        msg!((); view, c"setLayer:", Id = host.0.0);
        msg!((); view, c"setWantsLayer:", u8 = 1);
        let l = Layer::new();
        msg!((); l.0.0, c"setGeometryFlipped:", u8 = 1);
        l.frame(size);
        host.add(&l);
        l
    }
    pub fn add(&self, child: &Layer) {
        msg!((); self.0.0, c"addSublayer:", Id = child.0.0);
    }
    pub fn remove(&self) {
        msg!((); self.0.0, c"removeFromSuperlayer");
    }
    pub fn frame(&self, r: Rect) {
        // Core Animation ends the program over a place that is not a number.
        if [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()) {
            msg!((); self.0.0, c"setFrame:", Rect = r);
        }
    }
    pub fn fill(&self, c: Argb) {
        msg!((); self.0.0, c"setBackgroundColor:", Id = color(c).0);
    }
    pub fn border(&self, w: f64, c: Argb) {
        msg!((); self.0.0, c"setBorderWidth:", f64 = w);
        msg!((); self.0.0, c"setBorderColor:", Id = color(c).0);
    }
    pub fn radius(&self, r: f64) {
        msg!((); self.0.0, c"setCornerRadius:", f64 = r);
    }
    pub fn clip(&self) {
        msg!((); self.0.0, c"setMasksToBounds:", u8 = 1);
    }
    pub fn level(&self, z: f64) {
        msg!((); self.0.0, c"setZPosition:", f64 = z);
    }
    pub fn picture(&self, i: Option<&Cf>) {
        msg!((); self.0.0, c"setContents:", Id = i.map_or(NIL, Cf::id));
    }
}

/// Make layer changes in `f` glide for `secs`, or take effect at once if that is 0. The curve moves
/// most of the way early and eases into the end.
pub fn animate<T>(secs: f64, f: impl FnOnce() -> T) -> T {
    let t = class(c"CATransaction");
    msg!((); t, c"begin");
    if secs > 0.0 {
        msg!((); t, c"setAnimationDuration:", f64 = secs);
        let c = msg!(Id; class(c"CAMediaTimingFunction"), c"functionWithControlPoints::::", f32 = 0.0, f32 = 0.55, f32 = 0.45, f32 = 1.0);
        msg!((); t, c"setAnimationTimingFunction:", Id = c);
    } else {
        msg!((); t, c"setDisableActions:", u8 = 1);
    }
    let r = f();
    msg!((); t, c"commit");
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    /// macOS has nothing to give more often than not: no network, no battery, a window without a title.
    #[test]
    fn nothing_is_not_an_object() {
        assert!(Cf::own(NIL).is_none() && Cf::keep(NIL).is_none());
        assert!(string(NIL).is_none() && number(NIL).is_none() && boolean(NIL).is_none());
        assert!(items(NIL).is_empty() && field(NIL, "key").is_null());
    }
}
