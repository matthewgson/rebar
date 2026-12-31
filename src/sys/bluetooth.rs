//! Bluetooth through IOBluetooth, which wants to be called on the main thread. Everything slow
//! (connecting, pairing, searching) answers later, to the observer.

use crate::app::{Event, Topic, changed, post};
use crate::ffi::{Cf, Id, NIL, cfstr, class, field, items, knows, msg, number, sel, string};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::{CStr, c_void};
use std::sync::Mutex;

#[link(name = "IOBluetooth", kind = "framework")]
unsafe extern "C" {
    fn IOBluetoothPreferenceGetControllerPowerState() -> i32;
    fn IOBluetoothPreferenceSetControllerPowerState(on: i32);
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Access {
    #[default]
    Unasked,
    Denied,
    Allowed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Headphones,
    Speaker,
    Keyboard,
    Mouse,
    Trackpad,
    Gamepad,
    Phone,
    Computer,
    Watch,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub address: String,
    pub name: String,
    pub connected: bool,
    pub kind: Kind,
    /// "L", "R", "Case" or "" for a single battery, with its percentage.
    pub battery: Vec<(&'static str, u8)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub access: Access,
    pub on: bool,
    pub paired: Vec<Device>,
    /// Found by a search and not yet paired.
    pub nearby: Vec<Device>,
}

/// Answers to something the user asked for.
#[derive(Debug)]
pub enum Reply {
    Connected { address: String, ok: bool },
    Paired { address: String, ok: bool },
    /// The device shows a number; `confirm` says whether it is this one.
    Compare(u32),
    /// A number to type on the device.
    Type(u32),
    Searched,
}

thread_local! {
    static KEEP: RefCell<Keep> = RefCell::default();
}

/// Objects that must live until their answers have come.
#[derive(Default)]
struct Keep {
    observer: usize,
    central: Option<Cf>,
    /// New connections are reported.
    told: bool,
    inquiry: Option<Cf>,
    /// Low Energy devices from the search: address, device, kind.
    near: Vec<(String, Cf, Kind)>,
    pair: Option<Cf>,
    /// Devices whose disconnection is being watched, by address.
    watched: Vec<String>,
}

pub fn access() -> Access {
    match msg!(isize; class(c"CBManager"), c"authorization") {
        3 => Access::Allowed,
        0 => Access::Unasked,
        _ => Access::Denied,
    }
}

/// Begin, if the user has allowed it; `ask` shows the system's question if they have not been
/// asked. Using Bluetooth without permission would end the process.
pub fn start(observer: Id, ask: bool) {
    KEEP.with_borrow_mut(|k| {
        k.observer = observer as usize;
        let a = access();
        if k.central.is_none() && (a == Access::Allowed || ask && a == Access::Unasked) {
            // Core Bluetooth asks for permission and reports when Bluetooth is turned on or off.
            let c = msg!(Id; class(c"CBCentralManager"), c"alloc");
            k.central = Cf::own(msg!(Id; c, c"initWithDelegate:queue:", Id = observer, Id = NIL));
        }
        // If it had to ask, the answer comes later, and with it the next call.
        if a == Access::Allowed && !k.told {
            k.told = !msg!(Id; class(c"IOBluetoothDevice"), c"registerForConnectNotifications:selector:", Id = observer, Id = sel(c"deviceConnected:device:")).is_null();
        }
    });
}

pub fn read(nearby: Vec<Device>) -> State {
    let access = access();
    if access != Access::Allowed {
        return State { access, ..State::default() };
    }
    let on = unsafe { IOBluetoothPreferenceGetControllerPowerState() } != 0;
    let list = if on { msg!(Id; class(c"IOBluetoothDevice"), c"pairedDevices") } else { NIL };
    let mut paired: Vec<Device> = items(list).into_iter().map(describe).collect();
    for (d, raw) in paired.iter().zip(items(list)) {
        watch_end(d, raw);
    }
    paired.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    paired.dedup_by(|a, b| a.address == b.address);
    let nearby = nearby.into_iter().filter(|n| paired.iter().all(|p| p.address != n.address)).collect();
    State { access, on, paired, nearby }
}

/// Have the end of a connection reported, once per connection.
fn watch_end(d: &Device, raw: Id) {
    KEEP.with_borrow_mut(|k| {
        let known = k.watched.iter().position(|a| *a == d.address);
        match (d.connected, known) {
            (true, None) => {
                msg!(Id; raw, c"registerForDisconnectNotification:selector:", Id = k.observer as Id, Id = sel(c"deviceDisconnected:device:"));
                k.watched.push(d.address.clone());
            }
            (false, Some(i)) => drop(k.watched.swap_remove(i)),
            _ => {}
        }
    });
}

fn address(d: Id) -> String {
    string(msg!(Id; d, c"addressString")).unwrap_or_default()
}

fn describe(d: Id) -> Device {
    let address = address(d);
    let name = string(msg!(Id; d, c"name")).map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| address.clone());
    let connected = msg!(u8; d, c"isConnected") != 0;
    let (major, minor) = (msg!(u32; d, c"deviceClassMajor"), msg!(u32; d, c"deviceClassMinor"));
    let note = NOTES.lock().expect("not poisoned").get(&address).copied().unwrap_or_default();
    let mut battery = if connected { battery(d) } else { vec![] };
    if connected && battery.is_empty() {
        battery.extend(note.battery.map(|b| ("", b)));
    }
    let mut kind = kind(major, minor, &name);
    if kind == Kind::Other {
        kind = note.kind.unwrap_or(kind);
    }
    Device { kind, battery, address, name, connected }
}

/// These four are not in the public headers, so a macOS update may remove them.
fn battery(d: Id) -> Vec<(&'static str, u8)> {
    const PARTS: [(&CStr, &str); 4] = [(c"batteryPercentLeft", "L"), (c"batteryPercentRight", "R"), (c"batteryPercentCase", "Case"), (c"batteryPercentSingle", "")];
    let get = |(s, label): (&CStr, &'static str)| {
        if !knows(d, s) {
            return None;
        }
        let v = msg!(u8; d, c"performSelector:", Id = sel(s));
        (1..=100).contains(&v).then_some((label, v))
    };
    let all: Vec<_> = PARTS.into_iter().filter_map(get).collect();
    // Earphones report their parts; the single number is then only a summary.
    if all.len() > 1 { all.into_iter().filter(|b| !b.0.is_empty()).collect() } else { all }
}

/// From the class the device announces, or its name: many announce none.
/// What the system report says about a device: Low Energy ones do not give their kind or battery
/// to IOBluetooth.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Note {
    kind: Option<Kind>,
    battery: Option<u8>,
}

static NOTES: Mutex<BTreeMap<String, Note>> = Mutex::new(BTreeMap::new());

/// Get the report again, which takes a tenth of a second, and announce it if it says anything new.
pub fn look_up() {
    std::thread::spawn(|| {
        let Ok(out) = std::process::Command::new("system_profiler").args(["SPBluetoothDataType", "-json"]).output() else { return };
        let new = notes(&String::from_utf8_lossy(&out.stdout));
        let old = std::mem::replace(&mut *NOTES.lock().expect("not poisoned"), new.clone());
        if old != new {
            changed(Topic::Bluetooth);
        }
    });
}

/// One property per line, the address first.
fn notes(json: &str) -> BTreeMap<String, Note> {
    let mut all = BTreeMap::new();
    let mut now = String::new();
    for line in json.lines() {
        let mut quoted = line.split('"').skip(1).step_by(2);
        let (Some(key), Some(value)) = (quoted.next(), quoted.next()) else { continue };
        let note: &mut Note = match key {
            "device_address" => {
                now = value.replace(':', "-").to_lowercase();
                continue;
            }
            _ => all.entry(now.clone()).or_default(),
        };
        match (key, value) {
            ("device_minorType", "Keyboard") => note.kind = Some(Kind::Keyboard),
            ("device_minorType", "Mouse") => note.kind = Some(Kind::Mouse),
            ("device_minorType", "Trackpad") => note.kind = Some(Kind::Trackpad),
            ("device_minorType", "Gamepad") => note.kind = Some(Kind::Gamepad),
            ("device_batteryLevelMain", v) => note.battery = v.trim_end_matches('%').parse().ok(),
            _ => {}
        }
    }
    all.retain(|_, n| *n != Note::default());
    all
}

fn kind(major: u32, minor: u32, name: &str) -> Kind {
    let n = name.to_lowercase();
    let says = |w: &[&str]| w.iter().any(|w| n.contains(w));
    match (major, minor) {
        _ if says(&["trackpad"]) => Kind::Trackpad,
        _ if says(&["airpods", "headphone", "buds", "beats", "headset"]) => Kind::Headphones,
        _ if says(&["watch"]) => Kind::Watch,
        (1, _) => Kind::Computer,
        (2, _) => Kind::Phone,
        (4, 1 | 2 | 6) => Kind::Headphones,
        (4, _) => Kind::Speaker,
        (5, m) if m & 0xf == 2 || m & 0xf == 1 => Kind::Gamepad,
        (5, m) if m & 0x10 != 0 => Kind::Keyboard,
        (5, m) if m & 0x20 != 0 => Kind::Mouse,
        _ if says(&["keyboard", "keys", "hhkb", "keychron", "mchncl"]) => Kind::Keyboard,
        _ if says(&["mouse", "mx master", "mx anywhere", "trackball"]) => Kind::Mouse,
        _ if says(&["controller", "gamepad", "joy-con"]) => Kind::Gamepad,
        _ if says(&["iphone", "galaxy", "pixel"]) => Kind::Phone,
        _ if says(&["speaker", "soundlink", "homepod"]) => Kind::Speaker,
        _ => Kind::Other,
    }
}

fn device(address: &str) -> Option<Cf> {
    Cf::keep(msg!(Id; class(c"IOBluetoothDevice"), c"deviceWithAddressString:", Id = cfstr(address).id()))
}

pub fn connect(address: &str) {
    let started = device(address).is_some_and(|d| KEEP.with_borrow(|k| msg!(i32; d.id(), c"openConnection:", Id = k.observer as Id)) == 0);
    if !started {
        post(Event::Bluetooth(Reply::Connected { address: address.into(), ok: false }));
    }
}
pub fn disconnect(address: &str) {
    if let Some(d) = device(address) {
        msg!(i32; d.id(), c"closeConnection");
    }
}
pub fn power(on: bool) {
    unsafe { IOBluetoothPreferenceSetControllerPowerState(i32::from(on)) };
}

/// Look for devices that wait to be paired. Slows other Bluetooth traffic, so only while asked.
/// The inquiry finds no Low Energy devices, whatever its `searchType`, so Core Bluetooth looks for those.
pub fn search(on: bool) {
    rest();
    KEEP.with_borrow_mut(|k| {
        k.near.clear();
        if let Some(i) = k.inquiry.take() {
            msg!((); i.id(), c"setDelegate:", Id = NIL);
            msg!(i32; i.id(), c"stop");
        }
        if on {
            if let Some(c) = &k.central {
                msg!((); c.id(), c"scanForPeripheralsWithServices:options:", Id = NIL, Id = NIL);
            }
            let i = Cf::keep(msg!(Id; class(c"IOBluetoothDeviceInquiry"), c"inquiryWithDelegate:", Id = k.observer as Id));
            if let Some(i) = &i {
                msg!((); i.id(), c"setUpdateNewDeviceNames:", u8 = 1);
                msg!(i32; i.id(), c"start");
            }
            k.inquiry = i;
        }
    });
}
/// End the Low Energy half of a search and keep what it found.
pub fn rest() {
    KEEP.with_borrow(|k| {
        if let Some(c) = &k.central {
            msg!((); c.id(), c"stopScan");
        }
    });
}
pub fn found() -> Vec<Device> {
    KEEP.with_borrow(|k| {
        let list = k.inquiry.as_ref().map_or(NIL, |i| msg!(Id; i.id(), c"foundDevices"));
        let mut all: Vec<Device> = items(list).into_iter().map(describe).collect();
        for (address, d, kind) in &k.near {
            if all.iter().all(|a| a.address != *address) {
                let d = describe(d.id());
                all.push(Device { kind: if d.kind == Kind::Other { *kind } else { d.kind }, ..d });
            }
        }
        all.retain(|d| d.name != d.address);
        all
    })
}

/// What a Low Energy device is, if it is something to type, point or play with. Others are left out:
/// televisions, locks, sensors and phones announce themselves all the time, and pairing is not for them.
fn input(services: &[String], appearance: Option<u32>) -> Option<Kind> {
    match appearance {
        Some(0x3c1) => Some(Kind::Keyboard),
        Some(0x3c2) => Some(Kind::Mouse),
        Some(0x3c3 | 0x3c4) => Some(Kind::Gamepad),
        Some(0x3c9) => Some(Kind::Trackpad),
        // The rest of the category of input devices, or its service.
        Some(a) if a >> 6 == 0xf => Some(Kind::Other),
        _ => services.iter().any(|s| s == "1812").then_some(Kind::Other),
    }
}

/// Pairing takes the Low Energy way only for a device made from what the scan found.
pub fn pair(address: &str) {
    let near = KEEP.with_borrow(|k| k.near.iter().find(|n| n.0 == address).map(|n| n.1.clone()));
    let Some(d) = near.or_else(|| device(address)) else { return };
    KEEP.with_borrow_mut(|k| {
        let p = Cf::keep(msg!(Id; class(c"IOBluetoothDevicePair"), c"pairWithDevice:", Id = d.id()));
        if let Some(p) = &p {
            msg!((); p.id(), c"setDelegate:", Id = k.observer as Id);
            if msg!(i32; p.id(), c"start") != 0 {
                post(Event::Bluetooth(Reply::Paired { address: address.into(), ok: false }));
            }
        }
        k.pair = p;
    });
}

pub fn confirm(same: bool) {
    KEEP.with_borrow(|k| {
        if let Some(p) = &k.pair {
            msg!((); p.id(), c"replyUserConfirmation:", u8 = u8::from(same));
        }
    });
}

/// The observer's methods for all of the above.
pub fn methods() -> Vec<(&'static CStr, *const c_void, &'static CStr)> {
    extern "C" fn state(_: Id, _: Id, _: Id) {
        changed(Topic::Bluetooth);
    }
    extern "C" fn moved(_: Id, _: Id, _: Id, _: Id) {
        changed(Topic::Bluetooth);
    }
    extern "C" fn ended(_: Id, _: Id, note: Id, d: Id) {
        msg!((); note, c"unregister");
        let a = address(d);
        // Should KEEP be in use, `watch_end` does this at the next reading.
        KEEP.with(|k| k.try_borrow_mut().map(|mut k| k.watched.retain(|w| *w != a)).ok());
        changed(Topic::Bluetooth);
    }
    extern "C" fn discovered(_: Id, _: Id, _: Id, p: Id, said: Id, _: Id) {
        let services: Vec<String> = items(field(said, "kCBAdvDataServiceUUIDs")).into_iter().filter_map(|u| string(msg!(Id; u, c"UUIDString"))).collect();
        // The appearance is not in the public headers; without it the service has to do.
        let Some(kind) = input(&services, number(field(said, "kCBAdvDataAppearance")).map(|a| a as u32)) else { return };
        // Nor is this method.
        let c = class(c"IOBluetoothDevice");
        if !knows(c, c"deviceWithCBPeripheral:") {
            return;
        }
        let Some(d) = Cf::keep(msg!(Id; c, c"deviceWithCBPeripheral:", Id = p)) else { return };
        let a = address(d.id());
        // The same device is reported again and again. It keeps its place in the list, and its kind:
        // not every report has the appearance.
        KEEP.with(|k| {
            let Ok(mut k) = k.try_borrow_mut() else { return };
            match k.near.iter_mut().find(|n| n.0 == a) {
                Some(n) => *n = (a, d, if kind == Kind::Other { n.2 } else { kind }),
                None => k.near.push((a, d, kind)),
            }
        });
        changed(Topic::Bluetooth);
    }
    extern "C" fn connected(_: Id, _: Id, d: Id, status: i32) {
        post(Event::Bluetooth(Reply::Connected { address: address(d), ok: status == 0 }));
    }
    extern "C" fn named(_: Id, _: Id, _: Id, _: Id, _: u32) {
        changed(Topic::Bluetooth);
    }
    extern "C" fn searched(_: Id, _: Id, _: Id, _: i32, _: u8) {
        post(Event::Bluetooth(Reply::Searched));
    }
    extern "C" fn paired(_: Id, _: Id, pair: Id, error: i32) {
        post(Event::Bluetooth(Reply::Paired { address: address(msg!(Id; pair, c"device")), ok: error == 0 }));
    }
    extern "C" fn confirm(_: Id, _: Id, _: Id, code: u32) {
        post(Event::Bluetooth(Reply::Compare(code)));
    }
    extern "C" fn passkey(_: Id, _: Id, _: Id, code: u32) {
        post(Event::Bluetooth(Reply::Type(code)));
    }
    vec![
        (c"centralManagerDidUpdateState:", state as *const c_void, c"v@:@"),
        (c"centralManager:didDiscoverPeripheral:advertisementData:RSSI:", discovered as *const c_void, c"v@:@@@@"),
        (c"deviceConnected:device:", moved as *const c_void, c"v@:@@"),
        (c"deviceDisconnected:device:", ended as *const c_void, c"v@:@@"),
        (c"connectionComplete:status:", connected as *const c_void, c"v@:@i"),
        (c"deviceInquiryDeviceFound:device:", moved as *const c_void, c"v@:@@"),
        (c"deviceInquiryDeviceNameUpdated:device:devicesRemaining:", named as *const c_void, c"v@:@@I"),
        (c"deviceInquiryComplete:error:aborted:", searched as *const c_void, c"v@:@iB"),
        (c"devicePairingFinished:error:", paired as *const c_void, c"v@:@i"),
        (c"devicePairingUserConfirmationRequest:numericValue:", confirm as *const c_void, c"v@:@I"),
        (c"devicePairingUserPasskeyNotification:passkey:", passkey as *const c_void, c"v@:@I"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_report() {
        let n = notes("\"device_connected\" : [\n\"K75\" : {\n  \"device_address\" : \"EA:53:3A\",\n  \"device_batteryLevelMain\" : \"97%\",\n  \"device_minorType\" : \"Keyboard\",\n},\n\"Room\" : {\n  \"device_address\" : \"14:14:7D\",\n  \"device_rssi\" : \"-60\"\n");
        assert_eq!(n.into_iter().collect::<Vec<_>>(), [("ea-53-3a".to_string(), Note { kind: Some(Kind::Keyboard), battery: Some(97) })]);
    }

    #[test]
    fn low_energy_input_devices() {
        let hid = ["1812".to_string(), "FD72".to_string()];
        assert_eq!(input(&hid, Some(961)), Some(Kind::Keyboard));
        assert_eq!(input(&[], Some(962)), Some(Kind::Mouse));
        assert_eq!(input(&hid, None), Some(Kind::Other));
        assert_eq!(input(&["FEED".to_string()], None), None);
        assert_eq!(input(&[], Some(0x40)), None, "a phone");
    }

    #[test]
    fn kinds() {
        assert_eq!(kind(4, 6, "WH-1000XM5"), Kind::Headphones);
        assert_eq!(kind(5, 0x10, "HHKB"), Kind::Keyboard);
        assert_eq!(kind(5, 0x20, "Magic Trackpad"), Kind::Trackpad);
        assert_eq!(kind(5, 0x02, "Xbox"), Kind::Gamepad);
        assert_eq!(kind(0, 0, "MX Master 3S"), Kind::Mouse);
        assert_eq!(kind(0, 0, "MX MCHNCL M"), Kind::Keyboard);
    }
}
