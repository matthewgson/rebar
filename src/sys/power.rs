//! The battery, from its driver. `pmset` says "AC Power" whenever the adapter is attached, which
//! is not the same as charging: a charge limiter holds the battery at a level while plugged in.

use crate::app::{Topic, changed};
use crate::ffi::{Cf, Id, NIL, add_source, boolean, field, number};

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(n: *const std::ffi::c_char) -> Id;
    fn IOServiceGetMatchingService(port: u32, m: Id) -> u32;
    fn IORegistryEntryCreateCFProperties(e: u32, out: *mut Id, a: Id, o: u32) -> i32;
    fn IOObjectRelease(o: u32) -> i32;
    fn IOPSNotificationCreateRunLoopSource(f: extern "C" fn(Id), ctx: Id) -> Id;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Battery {
    pub percent: u32,
    pub charging: bool,
    pub plugged: bool,
    pub full: bool,
    /// Until empty, or until full while charging.
    pub minutes: Option<u32>,
    /// Into the battery if positive, out of it if negative.
    pub watts: f64,
    pub adapter: Option<u32>,
    pub cycles: u32,
    /// Percent of the capacity it had when new.
    pub health: Option<u32>,
    pub celsius: f64,
}

pub fn read() -> Option<Battery> {
    let props = unsafe {
        let s = IOServiceGetMatchingService(0, IOServiceMatching(c"AppleSmartBattery".as_ptr()));
        if s == 0 {
            return None;
        }
        let mut d = NIL;
        IORegistryEntryCreateCFProperties(s, &mut d, NIL, 0);
        IOObjectRelease(s);
        Cf::own(d)?
    };
    let n = |k: &str| number(field(props.id(), k));
    let b = |k: &str| boolean(field(props.id(), k)).unwrap_or(false);
    let max = n("MaxCapacity").filter(|m| *m > 0.0)?;
    let health = n("AppleRawMaxCapacity").zip(n("DesignCapacity")).filter(|(_, d)| *d > 0.0);
    Some(Battery {
        percent: (n("CurrentCapacity")? * 100.0 / max).round() as u32,
        charging: b("IsCharging"),
        plugged: b("ExternalConnected"),
        full: b("FullyCharged"),
        minutes: n("TimeRemaining").filter(|m| *m > 0.0 && *m < 6000.0).map(|m| m as u32),
        watts: n("Voltage").unwrap_or(0.0) * n("Amperage").unwrap_or(0.0) / 1e6,
        adapter: number(field(field(props.id(), "AdapterDetails"), "Watts")).map(|w| w as u32),
        cycles: n("CycleCount").unwrap_or(0.0) as u32,
        health: health.map(|(m, d)| (m * 100.0 / d).round().min(100.0) as u32),
        celsius: n("Temperature").unwrap_or(0.0) / 100.0,
    })
}

pub fn watch() {
    extern "C" fn heard(_: Id) {
        changed(Topic::Power);
    }
    if let Some(s) = Cf::own(unsafe { IOPSNotificationCreateRunLoopSource(heard, NIL) }) {
        add_source(s.id());
    }
}
