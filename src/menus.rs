//! What is in each menu. Pure: state in, rows out.

use crate::clock::month;
use crate::look::Name;
use crate::menu::{Act, Glyph, Item, Row};
use crate::state::State;
use crate::sys::audio::{self, Side};
use crate::sys::bluetooth::{Access, Device, Kind, Reply};
use crate::sys::wifi::{Lock, Network, bars};
use crate::sys::{input, stats};
use crate::theme::*;
use std::collections::VecDeque;

/// What only the open menu needs to know.
#[derive(Default)]
pub struct Extra {
    /// `None` until a scan has answered.
    pub networks: Option<Vec<Network>>,
    /// The scan found networks but macOS kept their names.
    pub withheld: bool,
    pub joining: Option<String>,
    /// The network whose password is being asked for.
    pub password: Option<String>,
    pub wifi_error: Option<(String, String)>,
    /// Address of the device being connected, disconnected or paired.
    pub busy: Option<String>,
    pub bluetooth_error: Option<(String, String)>,
    pub searching: bool,
    pub code: Option<Reply>,
    pub month: i32,
    pub apps: Vec<stats::App>,
    pub memory: stats::Memory,
    pub sources: Vec<input::Source>,
    /// The list of themes is folded out.
    pub themes: bool,
    /// The chosen theme could not be put into the settings file.
    pub unsaved: bool,
}

/// The last minutes of load, oldest first.
#[derive(Default)]
pub struct History {
    pub cpu: VecDeque<f32>,
    pub down: VecDeque<f32>,
    pub up: VecDeque<f32>,
}

impl History {
    pub const LEN: usize = 90;
    pub fn add(&mut self, l: &stats::Load) {
        let (d, u) = l.net.unwrap_or_default();
        for (q, v) in [(&mut self.cpu, l.cpu as f32 / 100.0), (&mut self.down, d as f32), (&mut self.up, u as f32)] {
            q.push_back(v);
            if q.len() > History::LEN {
                q.pop_front();
            }
        }
    }
    /// Filled up to full length, so a graph grows from the right.
    fn values(q: &VecDeque<f32>, top: f32) -> Vec<f32> {
        std::iter::repeat_n(0.0, History::LEN - q.len()).chain(q.iter().map(|v| v / top)).collect()
    }
}

fn settings(pane: &str) -> Act {
    Act::Open(format!("x-apple.systempreferences:{pane}"))
}
fn run(args: &[&str]) -> Act {
    Act::Run(args.iter().map(|a| a.to_string()).collect())
}
fn item(text: impl Into<String>, t: &Theme, act: Option<Act>) -> Item {
    Item { icon: None, text: text.into(), color: t.text, detail: String::new(), tail: None, act }
}
fn last(text: &str, t: &Theme, act: Act) -> [Row; 2] {
    [Row::Line, Row::Item(Item { color: t.dim, ..item(text, t, Some(act)) })]
}

/// The rows of an item's menu and the least width that suits them; nothing if it has no menu.
pub fn rows(name: Name, s: &State, x: &Extra, h: &History, t: &Theme) -> Option<(Vec<Row>, f64)> {
    Some(match name {
        Name::Apple => (apple(s, x, t), 200.0),
        Name::Wifi => (wifi(s, x, t), 300.0),
        Name::Bluetooth => (bluetooth(s, x, t), 300.0),
        Name::Sound => (sound(&s.audio, t), 290.0),
        Name::Battery => (battery(s, t), 250.0),
        Name::Clock => (calendar(x.month, s.covered, t), 264.0),
        Name::Cpu => (cpu(s, x, h, t), 280.0),
        Name::Ram => (memory(s, x, t), 280.0),
        Name::Net => (network(s, h, t), 280.0),
        Name::Input => (sources(s, x, t), 0.0),
        Name::Vpn => (vpn(s, t), 230.0),
        _ => return None,
    })
}

fn apple(s: &State, x: &Extra, t: &Theme) -> Vec<Row> {
    // Restarting and shutting down go through System Events, so apps can still ask to save. macOS no longer has a
    // command to lock; the screen saver locks because it is set to ask for the password at once.
    let all: [(&str, Act); 7] = [
        ("About This Mac", settings("com.apple.SystemProfiler.AboutExtension")),
        ("System Settings", run(&["open", "-b", "com.apple.systempreferences"])),
        ("Activity Monitor", run(&["open", "-a", "Activity Monitor"])),
        ("Lock Screen", run(&["open", "-a", "ScreenSaverEngine"])),
        ("Sleep", run(&["pmset", "sleepnow"])),
        ("Restart", run(&["osascript", "-e", "tell application \"System Events\" to restart"])),
        ("Shut Down", run(&["osascript", "-e", "tell application \"System Events\" to shut down"])),
    ];
    let mut r: Vec<Row> = all.into_iter().map(|(n, a)| Row::Item(item(n, t, Some(a)))).collect();
    if s.menu_bar {
        r.extend([Row::Line, Row::Item(item("Hide Apple's Menu Bar", t, Some(Act::HideMenuBar)))]);
    }
    // At the end, so that folding it out does not move "Shut Down" to where the pointer is.
    let fold = if x.themes { icon::UNFOLDED } else { icon::RIGHT };
    r.extend([Row::Line, Row::Item(Item { color: t.dim, tail: Some((fold, t.dim)), ..item("Theme", t, Some(Act::Themes)) })]);
    if x.themes {
        let one = |c: &Theme| Row::Item(Item { icon: Some((if c.name == t.name { icon::CHECK } else { icon::DOT }, c.accent)), ..item(c.title(), t, Some(Act::Theme(c.name))) });
        r.extend(THEMES.iter().map(one));
    }
    if x.unsaved {
        r.extend(["Rebar could not change", "its settings file."].map(|s| Row::Note(s.into(), t.red)));
    }
    r
}

fn wifi(s: &State, x: &Extra, t: &Theme) -> Vec<Row> {
    let w = &s.wifi;
    let mut r = vec![Row::Head { title: "Wi-Fi".into(), detail: String::new(), switch: Some((w.on, Act::WifiPower(!w.on))) }];
    let end = last("Wi-Fi Settings…", t, settings("com.apple.wifi-settings-extension"));
    if !w.on {
        r.extend(end);
        return r;
    }
    if w.joined {
        r.push(Row::Item(Item {
            icon: Some((icon::BARS[bars(w.signal)], t.accent)),
            detail: format!("{} dBm", w.signal),
            tail: Some((icon::CHECK, t.accent)),
            ..item(w.ssid.as_deref().unwrap_or("Connected"), t, None)
        }));
        r.push(Row::Pair("Channel".into(), format!("{} · {} GHz · {} MHz", w.channel, w.band, w.width)));
        r.push(Row::Pair("Speed".into(), format!("{:.0} Mbps · {}", w.mbps, w.standard)));
        if !w.security.is_empty() {
            r.push(Row::Pair("Security".into(), w.security.into()));
        }
        if let Some(a) = &s.net.wifi {
            r.push(Row::Pair("IP address".into(), a.clone()));
            r.push(Row::Item(Item { color: t.dim, ..item("Copy IP Address", t, Some(Act::Copy(a.clone()))) }));
        }
    }
    r.push(Row::Line);
    if x.withheld {
        r.push(Row::Note("macOS shows network names only to apps".into(), t.dim));
        r.push(Row::Note("that may use your location.".into(), t.dim));
        r.push(Row::Item(item("Allow Rebar…", t, Some(Act::AllowLocation))));
        r.extend(end);
        return r;
    }
    let Some(all) = &x.networks else {
        r.push(Row::Note("Looking for networks…".into(), t.dim));
        r.extend(end);
        return r;
    };
    let others: Vec<&Network> = all.iter().filter(|n| Some(&n.ssid) != w.ssid.as_ref()).collect();
    for (title, known, most) in [("Known Networks", true, 8), ("Other Networks", false, 10)] {
        let some: Vec<&&Network> = others.iter().filter(|n| n.known == known).take(most).collect();
        if !some.is_empty() {
            r.push(Row::Small(title.into()));
        }
        for n in some {
            let joining = x.joining.as_ref() == Some(&n.ssid);
            let act = if n.lock == Lock::Enterprise && !n.known { settings("com.apple.wifi-settings-extension") } else { Act::WifiJoin(n.ssid.clone()) };
            r.push(Row::Item(Item {
                icon: Some((icon::BARS[bars(n.signal)], if joining { t.yellow } else { t.accent })),
                detail: if joining { "Joining…".into() } else { n.bands.iter().filter(|b| !b.is_empty()).copied().collect::<Vec<_>>().join(" / ") },
                tail: (n.lock != Lock::Open).then_some((icon::LOCK, t.dim)),
                ..item(&n.ssid, t, Some(act))
            }));
            if x.password.as_ref() == Some(&n.ssid) {
                r.push(Row::Password(n.ssid.clone()));
            }
            if let Some((_, e)) = x.wifi_error.as_ref().filter(|e| e.0 == n.ssid) {
                r.push(Row::Note(e.clone(), t.red));
            }
        }
    }
    if others.is_empty() {
        r.push(Row::Note("No other networks in range".into(), t.dim));
    }
    r.extend(end);
    r
}

fn device_icon(k: Kind) -> &'static str {
    match k {
        Kind::Headphones => icon::HEADPHONES,
        Kind::Speaker => icon::SPEAKER,
        Kind::Keyboard => icon::KEYBOARD,
        Kind::Mouse => icon::MOUSE,
        Kind::Trackpad => icon::TRACKPAD,
        Kind::Gamepad => icon::GAMEPAD,
        Kind::Phone => icon::PHONE,
        Kind::Computer => icon::LAPTOP,
        Kind::Watch => icon::WATCH,
        Kind::Other => icon::BLUETOOTH,
    }
}

fn bluetooth(s: &State, x: &Extra, t: &Theme) -> Vec<Row> {
    let b = &s.bluetooth;
    let end = last("Bluetooth Settings…", t, settings("com.apple.BluetoothSettings"));
    if b.access != Access::Allowed {
        let mut r = vec![Row::Head { title: "Bluetooth".into(), detail: String::new(), switch: None }];
        r.push(Row::Note("Rebar needs permission to show and".into(), t.dim));
        r.push(Row::Note("connect your devices.".into(), t.dim));
        r.push(Row::Item(item("Allow Rebar…", t, Some(Act::AllowBluetooth))));
        r.extend(end);
        return r;
    }
    let mut r = vec![Row::Head { title: "Bluetooth".into(), detail: String::new(), switch: Some((b.on, Act::BluetoothPower(!b.on))) }];
    if !b.on {
        r.extend(end);
        return r;
    }
    let row = |d: &Device, act: Act, wait: &str| {
        let busy = x.busy.as_ref() == Some(&d.address);
        let levels = d.battery.iter().map(|(n, v)| if n.is_empty() { format!("{v}%") } else { format!("{n} {v}%") }).collect::<Vec<_>>().join("  ");
        Row::Item(Item {
            icon: Some((device_icon(d.kind), if busy { t.yellow } else if d.connected { t.accent } else { t.dim })),
            detail: if busy { wait.into() } else { levels },
            tail: d.connected.then_some((icon::CHECK, t.accent)),
            ..item(&d.name, t, Some(act))
        })
    };
    let error = |d: &Device| x.bluetooth_error.iter().filter(|e| e.0 == d.address).map(|e| Row::Note(e.1.clone(), t.red)).collect::<Vec<_>>();
    if b.paired.is_empty() {
        r.push(Row::Note("No paired devices".into(), t.dim));
    }
    for (title, on) in [("Connected", true), ("Not Connected", false)] {
        let some: Vec<&Device> = b.paired.iter().filter(|d| d.connected == on).collect();
        if !some.is_empty() {
            r.push(Row::Small(title.into()));
        }
        for d in some {
            r.push(row(d, Act::BluetoothLink(d.address.clone(), !d.connected), if d.connected { "Disconnecting…" } else { "Connecting…" }));
            r.extend(error(d));
        }
    }
    r.push(Row::Line);
    if x.searching || !b.nearby.is_empty() {
        r.push(Row::Small("Nearby".into()));
        for d in &b.nearby {
            r.push(row(d, Act::BluetoothPair(d.address.clone()), "Pairing…"));
            r.extend(error(d));
        }
    }
    match &x.code {
        Some(Reply::Compare(n)) => {
            r.push(Row::Note(format!("Does the device show {n:06}?"), t.yellow));
            r.push(Row::Item(item("Yes, Pair", t, Some(Act::BluetoothConfirm(true)))));
            r.push(Row::Item(item("No", t, Some(Act::BluetoothConfirm(false)))));
        }
        Some(Reply::Type(n)) => r.push(Row::Note(format!("Type {n:06} on the device, then Return"), t.yellow)),
        _ => {}
    }
    r.push(if x.searching { Row::Item(Item { detail: "Stop".into(), color: t.dim, ..item("Searching…", t, Some(Act::BluetoothSearch(false))) }) } else { Row::Item(item("Pair New Device…", t, Some(Act::BluetoothSearch(true)))) });
    r.extend(end);
    r
}

fn sound(a: &audio::State, t: &Theme) -> Vec<Row> {
    let level = |h: &audio::Half| h.volume.map_or(String::new(), |v| if h.muted { "Muted".into() } else { format!("{:.0}%", v * 100.0) });
    let mut r = vec![Row::Head { title: "Sound".into(), detail: level(&a.output), switch: None }];
    let devices = |side: Side, h: &audio::Half| {
        let one = |d: &audio::Device| {
            let g = match (side, d.kind) {
                (_, audio::Kind::Bluetooth) => icon::HEADPHONES,
                (_, audio::Kind::Display) => icon::DISPLAY,
                (_, audio::Kind::Cast) => icon::CAST,
                (_, audio::Kind::Usb) => icon::USB,
                (Side::Input, _) => icon::MICROPHONE,
                (Side::Output, audio::Kind::Speaker) => icon::LAPTOP,
                (Side::Output, _) => icon::SPEAKER,
            };
            let on = d.id == h.current;
            Row::Item(Item { icon: Some((g, if on { t.accent } else { t.dim })), tail: on.then_some((icon::CHECK, t.accent)), ..item(&d.name, t, Some(Act::Device(side, d.id))) })
        };
        h.devices.iter().map(one).collect::<Vec<_>>()
    };
    let slider = |side: Side, h: &audio::Half, on: Glyph, off: &'static str| {
        let silent = h.muted || h.volume == Some(0.0);
        h.volume.map(|value| Row::Slider { icon: if silent { (off, t.dim) } else { on }, value, side, mute: Act::Mute(side, !h.muted) })
    };
    match slider(Side::Output, &a.output, (icon::VOLUME[2], t.pink), icon::MUTE) {
        Some(s) => r.push(s),
        None => r.push(Row::Note("This output has its own volume control".into(), t.dim)),
    }
    r.push(Row::Small("Output".into()));
    r.extend(devices(Side::Output, &a.output));
    if !a.input.devices.is_empty() {
        r.push(Row::Line);
        r.push(Row::Small("Input".into()));
        r.extend(slider(Side::Input, &a.input, (icon::MICROPHONE, t.green), icon::MICROPHONE_OFF));
        r.extend(devices(Side::Input, &a.input));
    }
    r.extend(last("Sound Settings…", t, settings("com.apple.Sound-Settings.extension")));
    r
}

fn battery(s: &State, t: &Theme) -> Vec<Row> {
    let Some(b) = &s.battery else { return vec![] };
    let mut r = vec![Row::Head { title: "Battery".into(), detail: format!("{}%", b.percent), switch: None }];
    let mut pair = |a: &str, b: String| r.push(Row::Pair(a.into(), b));
    pair("State", if b.charging { "Charging" } else if b.full { "Full" } else if b.plugged { "Plugged in, not charging" } else { "On battery" }.into());
    if let Some(m) = b.minutes.filter(|_| b.charging || !b.plugged) {
        pair(if b.charging { "Full in" } else { "Empty in" }, format!("{}:{:02}", m / 60, m % 60));
    }
    if b.watts.abs() >= 0.1 {
        pair(if b.watts > 0.0 { "Charging with" } else { "Using" }, format!("{:.1} W", b.watts.abs()));
    }
    if let Some(w) = b.adapter.filter(|_| b.plugged) {
        pair("Adapter", format!("{w} W"));
    }
    if let Some(h) = b.health {
        pair("Health", format!("{h}%"));
    }
    pair("Cycles", b.cycles.to_string());
    pair("Temperature", format!("{:.0} °C", b.celsius));
    r.extend(last("Battery Settings…", t, settings("com.apple.Battery-Settings.extension")));
    r
}

fn calendar(ahead: i32, covered: bool, t: &Theme) -> Vec<Row> {
    let m = month(ahead);
    let mut r = vec![Row::Month(m.title)];
    r.push(Row::Days(["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"].map(|d| (d.into(), t.dim, false)).to_vec()));
    let cell = |(d, inside, today): &(u32, bool, bool)| (d.to_string(), if *today { t.bg } else if *inside { t.text } else { t.overlay }, *today);
    r.extend(m.weeks.iter().map(|w| Row::Days(w.iter().map(cell).collect())));
    if ahead != 0 {
        r.push(Row::Item(Item { color: t.dim, ..item("Today", t, Some(Act::Month(-ahead))) }));
    }
    if covered {
        r.push(Row::Line);
        r.push(Row::Note("The bar covers notifications. macOS".into(), t.dim));
        r.push(Row::Note("lets Rebar move them if you allow it.".into(), t.dim));
        r.push(Row::Item(item("Allow Rebar…", t, Some(Act::AllowBanners))));
    }
    r.extend(last("Open Calendar", t, run(&["open", "-a", "Calendar"])));
    r
}

fn top(apps: &[stats::App], t: &Theme, by: fn(&stats::App) -> f64, show: fn(&stats::App) -> String) -> Vec<Row> {
    let mut a: Vec<&stats::App> = apps.iter().collect();
    a.sort_by(|a, b| by(b).total_cmp(&by(a)));
    let mut r = vec![Row::Small("Apps".into())];
    r.extend(a.into_iter().take(6).map(|a| Row::Item(Item { detail: show(a), ..item(&a.name, t, None) })));
    if apps.is_empty() {
        r.push(Row::Note("Measuring…".into(), t.dim));
    }
    r.extend(last("Activity Monitor", t, run(&["open", "-a", "Activity Monitor"])));
    r
}

fn cpu(s: &State, x: &Extra, h: &History, t: &Theme) -> Vec<Row> {
    let mut r = vec![Row::Head { title: "Processor".into(), detail: format!("{}%", s.load.cpu), switch: None }];
    r.push(Row::Plot(vec![(History::values(&h.cpu, 1.0), t.mauve)]));
    r.extend(top(&x.apps, t, |a| a.cpu, |a| format!("{:.1}%", a.cpu)));
    r
}

fn memory(s: &State, x: &Extra, t: &Theme) -> Vec<Row> {
    let m = &x.memory;
    let mut r = vec![Row::Head { title: "Memory".into(), detail: format!("{}%", s.load.ram), switch: None }];
    for (n, v) in [("Active", m.active), ("Wired", m.wired), ("Compressed", m.compressed), ("Total", m.total)] {
        r.push(Row::Pair(n.into(), stats::size(v)));
    }
    r.extend(top(&x.apps, t, |a| a.memory, |a| stats::size(a.memory)));
    r
}

fn network(s: &State, h: &History, t: &Theme) -> Vec<Row> {
    let n = &s.net;
    let mut r = vec![Row::Head { title: "Network".into(), detail: n.interface.clone().unwrap_or_else(|| "Offline".into()), switch: None }];
    // Both on one scale, at least 100 KB/s high so that noise stays low.
    let top = h.down.iter().chain(&h.up).copied().fold(102_400.0, f32::max);
    r.push(Row::Plot(vec![(History::values(&h.down, top), t.green), (History::values(&h.up, top), t.peach)]));
    r.push(Row::Pair("Highest".into(), format!("{}/s", stats::rate(f64::from(h.down.iter().chain(&h.up).copied().fold(0.0, f32::max))))));
    for (k, v) in [("IP address", n.address.clone()), ("Router", n.router.clone()), ("DNS", n.dns.first().cloned()), ("VPN", n.vpn.clone())] {
        r.extend(v.map(|v| Row::Pair(k.into(), v)));
    }
    if let Some(a) = &n.address {
        r.push(Row::Line);
        r.push(Row::Item(item("Copy IP Address", t, Some(Act::Copy(a.clone())))));
    }
    r.extend(last("Network Settings…", t, settings("com.apple.Network-Settings.extension")));
    r
}

fn sources(s: &State, x: &Extra, t: &Theme) -> Vec<Row> {
    let one = |i: &input::Source| {
        let on = i.id == s.input.id;
        Row::Item(Item { icon: Some((icon::CHECK, if on { t.accent } else { fade(t.bg, 0) })), ..item(&i.name, t, Some(Act::InputSource(i.id.clone()))) })
    };
    let mut r: Vec<Row> = x.sources.iter().map(one).collect();
    r.extend(last("Keyboard Settings…", t, settings("com.apple.Keyboard-Settings.extension")));
    r
}

fn vpn(s: &State, t: &Theme) -> Vec<Row> {
    let mut r = vec![Row::Head { title: "VPN".into(), detail: s.net.vpn.clone().unwrap_or_default(), switch: None }];
    for (k, v) in [("Interface", &s.net.interface), ("IP address", &s.net.address)] {
        r.extend(v.as_ref().map(|v| Row::Pair(k.into(), v.clone())));
    }
    r.extend(last("Network Settings…", t, settings("com.apple.Network-Settings.extension")));
    r
}

/// Made-up networks and apps, for pictures and tests.
pub fn demo() -> Extra {
    let n = |ssid: &str, signal, lock, known, bands: &[&'static str]| Network { ssid: ssid.into(), signal, lock, known, bands: bands.to_vec() };
    let a = |name: &str, cpu, gb: f64| stats::App { name: name.into(), cpu, memory: gb * 1073741824.0 };
    Extra {
        networks: Some(vec![
            n("Homestead", -52, Lock::Password, true, &["2.4", "5"]),
            n("Studio", -58, Lock::Password, true, &["5"]),
            n("Phone Hotspot", -71, Lock::Password, true, &["2.4"]),
            n("Cafe Guest", -49, Lock::Open, false, &["2.4", "5"]),
            n("eduroam", -54, Lock::Enterprise, false, &["5", "6"]),
            n("A Neighbor With Quite a Long Network Name", -83, Lock::Password, false, &["2.4"]),
        ]),
        apps: vec![a("Google Chrome", 34.2, 6.1), a("Ghostty", 8.4, 0.9), a("Dropbox", 3.1, 0.6), a("Slack", 1.9, 1.2), a("Tilescape", 0.4, 0.1), a("Rebar", 0.1, 0.02)],
        memory: stats::Memory { total: 96.0 * 1073741824.0, active: 17e9, wired: 6e9, compressed: 3e9 },
        sources: vec![input::Source { id: "com.apple.keylayout.ABC".into(), name: "ABC".into() }, input::Source { id: "com.apple.inputmethod.Korean.2SetKorean".into(), name: "2-Set Korean".into() }],
        ..Extra::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(name: Name, s: &State, x: &Extra) -> Vec<String> {
        let one = |r: Row| match r {
            Row::Item(i) => format!("{} | {}", i.text, i.detail),
            Row::Small(s) | Row::Note(s, _) => s,
            Row::Password(s) => format!("password for {s}"),
            r => format!("{r:?}"),
        };
        rows(name, s, x, &History::default(), &Theme::default()).unwrap().0.into_iter().map(one).collect()
    }
    fn after(all: &[String], what: &str) -> String {
        all[all.iter().position(|t| t.starts_with(what)).unwrap_or_else(|| panic!("no '{what}' in {all:?}")) + 1].clone()
    }

    #[test]
    fn wifi_lists_what_can_be_joined() {
        let (s, mut x) = (crate::state::demo(), demo());
        let all = texts(Name::Wifi, &s, &x);
        assert_eq!(after(&all, "Known Networks"), "Studio | 5", "the joined one is on top already");
        assert_eq!(after(&all, "Other Networks"), "Cafe Guest | 2.4 / 5");
        x.password = Some("Studio".into());
        x.wifi_error = Some(("Studio".into(), "Wrong password".into()));
        let all = texts(Name::Wifi, &s, &x);
        assert_eq!((after(&all, "Studio"), after(&all, "password for")), ("password for Studio".into(), "Wrong password".into()));
    }

    #[test]
    fn wifi_without_names_or_power() {
        let (mut s, mut x) = (crate::state::demo(), demo());
        x.withheld = true;
        assert!(texts(Name::Wifi, &s, &x).iter().any(|t| t.starts_with("Allow Rebar")));
        s.wifi.on = false;
        assert_eq!(texts(Name::Wifi, &s, &x).len(), 3);
    }

    #[test]
    fn bluetooth_sorts_and_reports() {
        let (mut s, mut x) = (crate::state::demo(), demo());
        x.busy = Some("Magic Keyboard".into());
        let all = texts(Name::Bluetooth, &s, &x);
        assert_eq!(after(&all, "Connected"), "AirPods Pro | L 84%  R 81%  Case 60%");
        assert_eq!(after(&all, "Not Connected"), "Magic Keyboard | Connecting…");
        x.code = Some(Reply::Compare(1234));
        assert!(texts(Name::Bluetooth, &s, &x).contains(&"Does the device show 001234?".to_string()));
        s.bluetooth.access = Access::Unasked;
        assert!(texts(Name::Bluetooth, &s, &x).iter().any(|t| t.starts_with("Allow Rebar")));
    }

    #[test]
    fn the_calendar_offers_to_move_banners() {
        let mut s = crate::state::demo();
        let offers = |s: &State| texts(Name::Clock, s, &demo()).iter().any(|t| t.starts_with("Allow Rebar"));
        assert!(!offers(&s));
        s.covered = true;
        assert!(offers(&s));
    }

    #[test]
    fn themes_fold_out_below_the_rest() {
        let (s, mut x, t) = (crate::state::demo(), demo(), THEMES[4]);
        let all = |x: &Extra| rows(Name::Apple, &s, x, &History::default(), &t).unwrap().0;
        let folded = all(&x).len();
        x.themes = true;
        let ticked = |r: &&Row| matches!(r, Row::Item(Item { icon: Some((icon::CHECK, _)), text, .. }) if text == "Nord");
        assert_eq!((all(&x).len(), all(&x)[folded..].iter().filter(ticked).count()), (folded + THEMES.len(), 1));
        assert_eq!(THEMES[0].title(), "Catppuccin Mocha");
    }

    #[test]
    fn the_menu_bar_can_be_hidden() {
        let mut s = crate::state::demo();
        let offers = |s: &State| texts(Name::Apple, s, &demo()).iter().any(|t| t.starts_with("Hide Apple"));
        assert!(!offers(&s));
        s.menu_bar = true;
        assert!(offers(&s));
    }

    #[test]
    fn a_display_has_no_slider() {
        let mut s = crate::state::demo();
        assert!(texts(Name::Sound, &s, &demo())[1].starts_with("Slider"));
        s.audio.output.volume = None;
        assert!(texts(Name::Sound, &s, &demo())[1].starts_with("This output"));
    }
}
