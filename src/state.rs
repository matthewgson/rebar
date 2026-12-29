//! Everything the bar and its menus show.

use crate::sys::{audio, bluetooth, input, net, power, stats, wifi};
use crate::wm;

/// Apps that keep a folder in sync, by the order of `Name::Dropbox` and so on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cloud {
    Dropbox,
    Google,
    OneDrive,
}

impl Cloud {
    pub const ALL: [Cloud; 3] = [Cloud::Dropbox, Cloud::Google, Cloud::OneDrive];
    /// The app's name, and that of its process.
    pub fn app(self) -> &'static str {
        match self {
            Cloud::Dropbox => "Dropbox",
            Cloud::Google => "Google Drive",
            Cloud::OneDrive => "OneDrive",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub wm: wm::State,
    pub app: String,
    /// The track that plays, and the app that plays it.
    pub media: Option<(String, String)>,
    pub clouds: [bool; 3],
    pub load: stats::Load,
    pub input: input::Source,
    pub bluetooth: bluetooth::State,
    pub audio: audio::State,
    pub wifi: wifi::Link,
    pub net: net::State,
    pub battery: Option<power::Battery>,
    pub clock: String,
    /// Banners come up under the bar until the user lets Rebar move them.
    pub covered: bool,
    /// Apple's menu bar is under this one, though the settings want it hidden.
    pub menu_bar: bool,
}

/// Made-up data, for pictures and tests.
pub fn demo() -> State {
    use bluetooth::{Access, Device, Kind};
    let dev = |name: &str, kind, connected, battery: &[(&'static str, u8)]| Device { address: name.into(), name: name.into(), connected, kind, battery: battery.to_vec() };
    let snd = |id, name: &str, kind| audio::Device { id, name: name.into(), kind };
    State {
        wm: wm::State {
            spaces: [("9", 1, true, false), ("Q", 3, true, true), ("R", 3, false, true)].map(|(n, m, visible, occupied)| wm::Space { name: n.into(), monitor: wm::Monitor::Id(m), visible, occupied }).to_vec(),
            focused: "Q".into(),
            mode: "main".into(),
        },
        app: "Ghostty".into(),
        media: None,
        clouds: [true; 3],
        load: stats::Load { cpu: 23, ram: 26, net: Some((35.0 * 1024.0, 314.0 * 1024.0)) },
        input: input::Source { id: "com.apple.keylayout.ABC".into(), name: "ABC".into() },
        bluetooth: bluetooth::State {
            access: Access::Allowed,
            on: true,
            paired: vec![
                dev("AirPods Pro", Kind::Headphones, true, &[("L", 84), ("R", 81), ("Case", 60)]),
                dev("MX Master 3S", Kind::Mouse, true, &[("", 45)]),
                dev("Magic Keyboard", Kind::Keyboard, false, &[]),
                dev("Living Room Speaker", Kind::Speaker, false, &[]),
            ],
            nearby: vec![],
        },
        audio: audio::State {
            output: audio::Half {
                devices: vec![snd(1, "Studio Display", audio::Kind::Display), snd(2, "MacBook Pro Speakers", audio::Kind::Speaker), snd(3, "AirPods Pro", audio::Kind::Bluetooth)],
                current: 3,
                volume: Some(0.62),
                muted: false,
            },
            input: audio::Half { devices: vec![snd(4, "MacBook Pro Microphone", audio::Kind::Speaker), snd(5, "AirPods Pro", audio::Kind::Bluetooth)], current: 4, volume: Some(0.5), muted: false },
        },
        wifi: wifi::Link {
            interface: "en0".into(),
            on: true,
            joined: true,
            ssid: Some("Homestead".into()),
            signal: -52,
            noise: -94,
            mbps: 864.0,
            channel: 149,
            band: "5",
            width: 80,
            security: "WPA3",
            standard: "Wi-Fi 6",
        },
        net: net::State { interface: Some("en0".into()), address: Some("10.0.0.24".into()), router: Some("10.0.0.1".into()), dns: vec!["10.0.0.1".into()], wifi: Some("10.0.0.24".into()), vpn: Some("LAB".into()) },
        battery: Some(power::Battery { percent: 81, charging: false, plugged: true, full: false, minutes: None, watts: 0.0, adapter: Some(96), cycles: 143, health: Some(91), celsius: 30.6 }),
        clock: "Wed 23 Dec 18:33".into(),
        covered: false,
        menu_bar: false,
    }
}
