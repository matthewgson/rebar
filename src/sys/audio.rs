//! Sound devices and volume, through Core Audio.

use crate::app::{Topic, changed};
use crate::ffi::{Cf, Id, NIL, string};
use std::ffi::c_void;
use std::ptr::null;
use std::sync::Mutex;

#[repr(C)]
#[derive(Clone, Copy)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

type Listener = extern "C" fn(u32, u32, *const Address, Id) -> i32;

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectHasProperty(o: u32, a: *const Address) -> u8;
    fn AudioObjectIsPropertySettable(o: u32, a: *const Address, out: *mut u8) -> i32;
    fn AudioObjectGetPropertyDataSize(o: u32, a: *const Address, qn: u32, q: *const c_void, n: *mut u32) -> i32;
    fn AudioObjectGetPropertyData(o: u32, a: *const Address, qn: u32, q: *const c_void, n: *mut u32, d: *mut c_void) -> i32;
    fn AudioObjectSetPropertyData(o: u32, a: *const Address, qn: u32, q: *const c_void, n: u32, d: *const c_void) -> i32;
    fn AudioObjectAddPropertyListener(o: u32, a: *const Address, f: Listener, ctx: Id) -> i32;
    fn AudioObjectRemovePropertyListener(o: u32, a: *const Address, f: Listener, ctx: Id) -> i32;
}
#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {}

const SYSTEM: u32 = 1;
const GLOBAL: u32 = code(b"glob");

const fn code(c: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*c)
}

/// Which half of a device.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Output,
    Input,
}

impl Side {
    fn scope(self) -> u32 {
        code(if self == Side::Output { b"outp" } else { b"inpt" })
    }
    fn default(self) -> Address {
        at(code(if self == Side::Output { b"dOut" } else { b"dIn " }), GLOBAL)
    }
    /// The volume of all channels together, as the volume keys set it.
    fn volume(self) -> Address {
        at(code(b"vmvc"), self.scope())
    }
    fn mute(self) -> Address {
        at(code(b"mute"), self.scope())
    }
}

fn at(selector: u32, scope: u32) -> Address {
    Address { selector, scope, element: 0 }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Speaker,
    Display,
    Bluetooth,
    Cast,
    Usb,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: u32,
    pub name: String,
    pub kind: Kind,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Half {
    pub devices: Vec<Device>,
    pub current: u32,
    /// `None` when the device leaves volume to its own knob, as displays do.
    pub volume: Option<f32>,
    pub muted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub output: Half,
    pub input: Half,
}

fn get<T: Copy + Default>(o: u32, a: Address) -> Option<T> {
    let (mut v, mut n) = (T::default(), size_of::<T>() as u32);
    (unsafe { AudioObjectGetPropertyData(o, &a, 0, null(), &mut n, (&raw mut v).cast()) } == 0).then_some(v)
}
fn set<T: Copy>(o: u32, a: Address, v: T) {
    unsafe { AudioObjectSetPropertyData(o, &a, 0, null(), size_of::<T>() as u32, (&raw const v).cast()) };
}
fn text(o: u32, a: Address) -> Option<String> {
    let s = get::<usize>(o, a)?;
    Cf::own(s as Id).and_then(|s| string(s.id()))
}
fn size(o: u32, a: Address) -> u32 {
    let mut n = 0;
    unsafe { AudioObjectGetPropertyDataSize(o, &a, 0, null(), &mut n) };
    n
}

fn devices(side: Side) -> Vec<Device> {
    let list = at(code(b"dev#"), GLOBAL);
    let mut n = size(SYSTEM, list);
    let mut ids = vec![0u32; n as usize / 4];
    unsafe { AudioObjectGetPropertyData(SYSTEM, &list, 0, null(), &mut n, ids.as_mut_ptr().cast()) };
    // A device belongs to a side if it has streams there and may be chosen as the default.
    let usable = |d: u32| {
        size(d, at(code(b"stm#"), side.scope())) > 0
            && get::<u32>(d, at(code(b"dflt"), side.scope())) == Some(1)
            && get::<u32>(d, at(code(b"hidn"), GLOBAL)).unwrap_or(0) == 0
    };
    ids.into_iter()
        .filter(|d| usable(*d))
        .filter_map(|id| Some(Device { id, name: text(id, at(code(b"lnam"), GLOBAL))?, kind: kind(get(id, at(code(b"tran"), GLOBAL))?) }))
        .collect()
}

fn kind(transport: u32) -> Kind {
    match &transport.to_be_bytes() {
        b"bltn" => Kind::Speaker,
        b"hdmi" | b"dprt" | b"thun" => Kind::Display,
        b"blue" | b"blea" => Kind::Bluetooth,
        b"airp" | b"rscr" | b"rstr" => Kind::Cast,
        b"usb " => Kind::Usb,
        _ => Kind::Other,
    }
}

fn half(side: Side) -> Half {
    let current = get::<u32>(SYSTEM, side.default()).unwrap_or(0);
    let mut settable = 0u8;
    let a = side.volume();
    let ok = unsafe { AudioObjectHasProperty(current, &a) != 0 && AudioObjectIsPropertySettable(current, &a, &mut settable) == 0 && settable != 0 };
    Half {
        devices: devices(side),
        current,
        volume: if ok { get(current, a) } else { None },
        muted: get::<u32>(current, side.mute()) == Some(1),
    }
}

pub fn read() -> State {
    let s = State { output: half(Side::Output), input: half(Side::Input) };
    follow([s.output.current, s.input.current]);
    s
}

extern "C" fn heard(_: u32, _: u32, _: *const Address, _: Id) -> i32 {
    changed(Topic::Audio);
    0
}

/// Listen to the volume of the current devices, and no longer to that of earlier ones.
fn follow(now: [u32; 2]) {
    static WATCHED: Mutex<[u32; 2]> = Mutex::new([0; 2]);
    let mut old = WATCHED.lock().expect("not poisoned");
    for (i, side) in [Side::Output, Side::Input].into_iter().enumerate() {
        if old[i] != now[i] {
            for a in [side.volume(), side.mute()] {
                unsafe {
                    AudioObjectRemovePropertyListener(old[i], &a, heard, NIL);
                    AudioObjectAddPropertyListener(now[i], &a, heard, NIL);
                }
            }
        }
    }
    *old = now;
}

pub fn watch() {
    for a in [Side::Output.default(), Side::Input.default(), at(code(b"dev#"), GLOBAL)] {
        unsafe { AudioObjectAddPropertyListener(SYSTEM, &a, heard, NIL) };
    }
}

pub fn set_volume(side: Side, v: f32) {
    if let Some(d) = get::<u32>(SYSTEM, side.default()) {
        set(d, side.volume(), v.clamp(0.0, 1.0));
        if v > 0.0 && get::<u32>(d, side.mute()) == Some(1) {
            set(d, side.mute(), 0u32);
        }
    }
}
pub fn set_muted(side: Side, on: bool) {
    if let Some(d) = get::<u32>(SYSTEM, side.default()) {
        set(d, side.mute(), u32::from(on));
    }
}
pub fn choose(side: Side, device: u32) {
    set(SYSTEM, side.default(), device);
}
