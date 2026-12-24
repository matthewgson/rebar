//! Wi-Fi through CoreWLAN. Its calls wait for the Wi-Fi service, a scan for seconds, so they run on
//! a thread of their own and answer with events.

use crate::app::{Event, Topic, changed, post};
use crate::ffi::{Cf, Id, NIL, cfstr, class, items, msg, pooled, string};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::sync::mpsc::{Sender, channel};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    /// The Wi-Fi interface, such as en0. Empty without Wi-Fi hardware.
    pub interface: String,
    pub on: bool,
    pub joined: bool,
    /// Unknown while Rebar may not use the location.
    pub ssid: Option<String>,
    pub signal: i64,
    pub noise: i64,
    pub mbps: f64,
    pub channel: i64,
    pub band: &'static str,
    pub width: u32,
    pub security: &'static str,
    pub standard: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lock {
    Open,
    Password,
    /// Signing in needs a user name or certificate, which System Settings asks for.
    Enterprise,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub ssid: String,
    pub signal: i64,
    pub lock: Lock,
    /// Joined before.
    pub known: bool,
    pub bands: Vec<&'static str>,
}

#[derive(Debug)]
pub enum Reply {
    Link(Link),
    /// `None` if the names are withheld.
    Networks(Option<Vec<Network>>),
    Joined { ssid: String, error: Option<String> },
}

pub enum Ask {
    Link,
    Scan,
    Join { ssid: String, password: Option<String> },
    Power(bool),
}

/// Start the thread and have changes reported. `observer` gets CoreWLAN's messages.
pub fn start(observer: Id) -> Sender<Ask> {
    let client = msg!(Id; class(c"CWWiFiClient"), c"sharedWiFiClient");
    msg!((); client, c"setDelegate:", Id = observer);
    // Power, network, base station and link.
    for kind in [1isize, 2, 3, 5] {
        msg!(u8; client, c"startMonitoringEventWithType:error:", isize = kind, *mut Id = std::ptr::null_mut());
    }
    let (tx, rx) = channel::<Ask>();
    // A scan takes up to ten seconds. It has a thread of its own, so that joining need not wait for it.
    let (scans, wanted) = channel::<()>();
    let found: Arc<Mutex<HashMap<String, Cf>>> = Arc::default();
    let seen = found.clone();
    let look = move || {
        while wanted.recv().is_ok() {
            pooled(|| {
                let i = interface();
                // What macOS found last is a good first answer.
                let last = networks(i, msg!(Id; i, c"cachedScanResults"), &seen);
                if last.as_ref().is_none_or(|n| !n.is_empty()) {
                    post(Event::Wifi(Reply::Networks(last)));
                }
                let set = msg!(Id; i, c"scanForNetworksWithName:error:", Id = NIL, *mut Id = std::ptr::null_mut());
                post(Event::Wifi(Reply::Networks(networks(i, set, &seen))));
            });
            while wanted.try_recv().is_ok() {}
        }
    };
    std::thread::Builder::new().name("wifi scan".into()).stack_size(512 << 10).spawn(look).expect("a thread");
    let work = move || {
        for ask in rx {
            pooled(|| {
                let i = interface();
                match ask {
                    Ask::Link => post(Event::Wifi(Reply::Link(link(i)))),
                    Ask::Scan => drop(scans.send(())),
                    Ask::Join { ssid, password } => {
                        let network = found.lock().expect("not poisoned").get(&ssid).cloned();
                        let error = join(i, network.as_ref(), password.as_deref()).err();
                        post(Event::Wifi(Reply::Joined { ssid, error }));
                        post(Event::Wifi(Reply::Link(link(i))));
                    }
                    Ask::Power(on) => {
                        msg!(u8; i, c"setPower:error:", u8 = u8::from(on), *mut Id = std::ptr::null_mut());
                        post(Event::Wifi(Reply::Link(link(i))));
                    }
                }
            });
        }
    };
    std::thread::Builder::new().name("wifi".into()).stack_size(512 << 10).spawn(work).expect("a thread");
    tx
}

/// The messages that `start` asks for. Any of them means: look again.
pub const EVENTS: [&std::ffi::CStr; 4] = [
    c"powerStateDidChangeForWiFiInterfaceWithName:",
    c"ssidDidChangeForWiFiInterfaceWithName:",
    c"bssidDidChangeForWiFiInterfaceWithName:",
    c"linkDidChangeForWiFiInterfaceWithName:",
];
pub extern "C" fn heard(_: Id, _: Id, _: Id) {
    changed(Topic::Wifi);
}

fn link(i: Id) -> Link {
    if i.is_null() {
        return Link::default();
    }
    let c = msg!(Id; i, c"wlanChannel");
    let security = msg!(isize; i, c"security");
    Link {
        interface: string(msg!(Id; i, c"interfaceName")).unwrap_or_default(),
        on: msg!(u8; i, c"powerOn") != 0,
        joined: !c.is_null() && msg!(isize; i, c"interfaceMode") == 1 && msg!(isize; i, c"rssiValue") != 0,
        ssid: string(msg!(Id; i, c"ssid")).filter(|s| !s.is_empty() && !s.contains("edacted>")),
        signal: msg!(isize; i, c"rssiValue") as i64,
        noise: msg!(isize; i, c"noiseMeasurement") as i64,
        mbps: msg!(f64; i, c"transmitRate"),
        channel: if c.is_null() { 0 } else { msg!(isize; c, c"channelNumber") as i64 },
        band: band(c),
        width: if c.is_null() { 0 } else { [0, 20, 40, 80, 160].get(msg!(isize; c, c"channelWidth") as usize).copied().unwrap_or(0) },
        security: match security {
            0 => "None",
            1 | 6 => "WEP",
            2 | 3 => "WPA",
            4 | 5 => "WPA2",
            7..=10 => "WPA2 Enterprise",
            11 | 13 => "WPA3",
            12 => "WPA3 Enterprise",
            14 | 15 => "Enhanced Open",
            _ => "",
        },
        standard: ["", "802.11a", "802.11b", "802.11g", "Wi-Fi 4", "Wi-Fi 5", "Wi-Fi 6", "Wi-Fi 7"].get(msg!(isize; i, c"activePHYMode") as usize).copied().unwrap_or(""),
    }
}

fn band(channel: Id) -> &'static str {
    if channel.is_null() {
        return "";
    }
    ["", "2.4", "5", "6"].get(msg!(isize; channel, c"channelBand") as usize).copied().unwrap_or("")
}

fn lock(n: Id) -> Lock {
    let is = |s: isize| msg!(u8; n, c"supportsSecurity:", isize = s) != 0;
    if [0, 14, 15].into_iter().any(is) {
        Lock::Open
    } else if [7, 8, 9, 10, 12].into_iter().any(is) {
        Lock::Enterprise
    } else {
        Lock::Password
    }
}

fn interface() -> Id {
    msg!(Id; msg!(Id; class(c"CWWiFiClient"), c"sharedWiFiClient"), c"interface")
}

/// A set of CWNetwork as a list. The networks themselves go to `found`, for joining.
fn networks(i: Id, set: Id, found: &Mutex<HashMap<String, Cf>>) -> Option<Vec<Network>> {
    let all = if set.is_null() { vec![] } else { items(msg!(Id; set, c"allObjects")) };
    let (known, nothing) = (known(i), all.is_empty());
    let one = |n: &Id| {
        let ssid = string(msg!(Id; *n, c"ssid")).filter(|s| !s.is_empty())?;
        let signal = msg!(isize; *n, c"rssiValue") as i64;
        Some((*n, Network { known: known.contains(&ssid), ssid, signal, lock: lock(*n), bands: vec![band(msg!(Id; *n, c"wlanChannel"))] }))
    };
    let named: Vec<(Id, Network)> = all.iter().filter_map(one).collect();
    if named.is_empty() && !all.is_empty() {
        return None;
    }
    let mut found = found.lock().expect("not poisoned");
    if !nothing {
        found.clear();
    }
    let (nets, best) = merge(named.iter().map(|n| n.1.clone()).collect());
    for (n, b) in nets.iter().zip(best) {
        found.extend(Cf::keep(named[b].0).map(|c| (n.ssid.clone(), c)));
    }
    Some(nets)
}

/// One entry per name, though every base station and band is found on its own: known networks
/// first, then by signal. Also says which find was the strongest of each.
fn merge(all: Vec<Network>) -> (Vec<Network>, Vec<usize>) {
    let mut out: Vec<(Network, usize)> = vec![];
    for (i, n) in all.into_iter().enumerate() {
        match out.iter_mut().find(|o| o.0.ssid == n.ssid) {
            Some((o, best)) => {
                o.bands.extend(n.bands.iter().filter(|b| !o.bands.contains(b)).copied().collect::<Vec<_>>());
                if n.signal > o.signal {
                    (o.signal, o.lock, *best) = (n.signal, n.lock, i);
                }
            }
            None => out.push((n, i)),
        }
    }
    out.iter_mut().for_each(|o| o.0.bands.sort_unstable());
    out.sort_by_key(|o| (!o.0.known, -o.0.signal));
    out.into_iter().unzip()
}

fn known(i: Id) -> Vec<String> {
    let c = msg!(Id; i, c"configuration");
    let set = if c.is_null() { NIL } else { msg!(Id; c, c"networkProfiles") };
    if set.is_null() {
        return vec![];
    }
    items(msg!(Id; set, c"array")).into_iter().filter_map(|p| string(msg!(Id; p, c"ssid"))).collect()
}

fn join(i: Id, network: Option<&Cf>, password: Option<&str>) -> Result<(), String> {
    let n = network.ok_or("It is no longer in range")?;
    let p = password.map(cfstr);
    let mut e = NIL;
    let ok = msg!(u8; i, c"associateToNetwork:password:error:", Id = n.id(), Id = p.as_ref().map_or(NIL, Cf::id), *mut Id = &mut e);
    if ok != 0 && e.is_null() {
        return Ok(());
    }
    if e.is_null() {
        return Err("Could not join".into());
    }
    Err(match msg!(isize; e, c"code") {
        -3905 | -3925 => "The network did not answer in time".into(),
        -3924 | -3912 | -3900 => "Wrong password".into(),
        _ => string(msg!(Id; e, c"localizedDescription")).unwrap_or_else(|| "Could not join".into()),
    })
}

/// 0 to 4 bars.
pub fn bars(signal: i64) -> usize {
    match signal {
        0 => 0,
        -55.. => 4,
        -65.. => 3,
        -75.. => 2,
        -85.. => 1,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_entry_per_name() {
        let n = |ssid: &str, signal, known, band| Network { ssid: ssid.into(), signal, lock: Lock::Password, known, bands: vec![band] };
        let (nets, best) = merge(vec![n("cafe", -40, false, "2.4"), n("home", -80, true, "2.4"), n("home", -60, true, "5"), n("home", -61, true, "5")]);
        assert_eq!(nets.iter().map(|n| (n.ssid.as_str(), n.signal, n.bands.len())).collect::<Vec<_>>(), [("home", -60, 2), ("cafe", -40, 1)]);
        assert_eq!(best, [2, 0]);
    }

    #[test]
    fn signal_bars() {
        assert_eq!([-40, -60, -70, -80, -95, 0].map(bars), [4, 3, 2, 1, 0, 0]);
    }
}
