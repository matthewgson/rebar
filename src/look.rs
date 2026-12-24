//! What the bar shows for a given state: islands of items with their words, colors and paddings,
//! and where each lands. Pure, no macOS calls.

use crate::config::Config;
use crate::ffi::{Argb, Rect};
use crate::state::{Cloud, State};
use crate::sys::{bluetooth, input, stats};
use crate::text::{Face, Weight::*, Word, word};
use crate::wm::Space;
use crate::theme::*;

/// An item as the settings call it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Name {
    Apple,
    Workspaces,
    App,
    Mode,
    Media,
    Cloud(Cloud),
    Cpu,
    Ram,
    Net,
    Input,
    Bluetooth,
    Sound,
    Wifi,
    Vpn,
    Battery,
    Clock,
}

impl Name {
    pub const ALL: [(Name, &str); 18] = [
        (Name::Apple, "apple"),
        (Name::Workspaces, "workspaces"),
        (Name::App, "app"),
        (Name::Mode, "mode"),
        (Name::Media, "media"),
        (Name::Cloud(Cloud::Dropbox), "dropbox"),
        (Name::Cloud(Cloud::Google), "gdrive"),
        (Name::Cloud(Cloud::OneDrive), "onedrive"),
        (Name::Cpu, "cpu"),
        (Name::Ram, "ram"),
        (Name::Net, "net"),
        (Name::Input, "input"),
        (Name::Bluetooth, "bluetooth"),
        (Name::Sound, "sound"),
        (Name::Wifi, "wifi"),
        (Name::Vpn, "vpn"),
        (Name::Battery, "battery"),
        (Name::Clock, "clock"),
    ];
    pub fn parse(s: &str) -> Option<Name> {
        Name::ALL.iter().find(|n| n.1 == s).map(|n| n.0)
    }
}

/// One thing on the bar that can be pointed at.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Item(Name),
    /// The second half of `Name::Net`.
    Up,
    Workspace(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pill {
    pub color: Argb,
    pub radius: f64,
}

/// Paddings: outside left, icon left and right, label left and right, outside right.
type Pads = [f64; 6];

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub part: Part,
    pub icon: Option<Word>,
    pub label: Option<Word>,
    pub pads: Pads,
    /// A label of fixed width, so the island does not move with every reading; and whether the
    /// text sits at its right end.
    pub fixed: Option<(f64, bool)>,
    pub pill: Option<Pill>,
    /// Shows a highlight under the pointer, this much narrower than the item at the left and
    /// right end. Items that do not respond have none.
    pub chip: Option<(f64, f64)>,
}

/// An item with its place. `rect` is the item without its outside paddings.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub look: Look,
    pub rect: Rect,
    pub icon_x: f64,
    pub label_x: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Island {
    pub rect: Rect,
    pub items: Vec<Placed>,
}

const BIG: Face = Face(Bold, 15);
const MID: Face = Face(Bold, 13);

/// The words and paddings of one item, or nothing if it has nothing to show.
fn looks(name: Name, s: &State, display: u32, t: &Theme) -> Vec<Look> {
    let base = |icon: Option<Word>, label: Option<Word>| Look { part: Part::Item(name), icon, label, pads: [1.0, 4.0, 4.0, 0.0, 4.0, 1.0], fixed: None, pill: None, chip: Some((0.0, 0.0)) };
    let icon = |g: &str, c| Some(word(g, BIG, c));
    let label = |s: String, c| Some(word(s, MID, c));
    let alarm = |v: u32, at: [u32; 2], c| if v >= at[1] { t.red } else if v >= at[0] { t.peach } else { c };
    let one = match name {
        Name::Apple => Look { pads: [3.0, 6.0, 5.0, 0.0, 0.0, 1.0], ..base(Some(word(icon::APPLE, Face(Bold, 16), t.text)), None) },
        Name::Workspaces => {
            let pill = |w: &Space| {
                let on = usize::from(w.name == s.wm.focused);
                // On show here while the keyboard is on another display.
                let here = on == 0 && w.visible;
                Look {
                    part: Part::Workspace(w.name.clone()),
                    pads: [2.0, 0.0, 0.0, PILL_PAD[on], PILL_PAD[on], 2.0],
                    pill: Some(Pill { color: if here { fade(t.accent, 0x59) } else { [t.overlay, t.accent][on] }, radius: PILL_RADIUS[on] }),
                    chip: None,
                    ..base(None, label(w.name.clone(), if here { t.text } else { [t.dim, t.bg][on] }))
                }
            };
            return s.wm.on(display).map(pill).collect();
        }
        // Only where the keyboard is, and not left over from the workspace before when this one is empty.
        Name::App if s.app.is_empty() || !s.wm.focus_on(display) || s.wm.focused_space().is_some_and(|w| !w.occupied) => return vec![],
        Name::App => Look { pads: [10.0, 0.0, 0.0, 0.0, 6.0, 1.0], chip: None, ..base(None, label(shorten(&s.app, APP), t.text)) },
        Name::Mode if s.wm.mode.is_empty() || s.wm.mode == "main" => return vec![],
        Name::Mode => Look { chip: None, ..base(icon(icon::MODE, t.red), Some(word(s.wm.mode.to_uppercase(), Face(Bold, 12), t.red))) },
        Name::Media => {
            let Some((track, _)) = &s.media else { return vec![] };
            base(icon(icon::MUSIC, t.mauve), Some(word(shorten(track, TRACK), Face(Medium, 12), t.dim)))
        }
        Name::Cloud(c) => {
            let (g, on) = match c {
                Cloud::Dropbox => (icon::DROPBOX, t.accent),
                Cloud::Google => (icon::GDRIVE, t.green),
                Cloud::OneDrive => (icon::ONEDRIVE, t.teal),
            };
            let runs = s.clouds[Cloud::ALL.iter().position(|a| *a == c).unwrap_or(0)];
            Look { pads: [1.0, 4.0, 4.0, 0.0, 0.0, 1.0], ..base(icon(g, if runs { on } else { t.dim }), None) }
        }
        Name::Cpu => {
            let c = alarm(s.load.cpu, [60, 85], t.mauve);
            Look { fixed: Some((28.0, true)), ..base(icon(icon::CPU, c), label(share(s.load.cpu), c)) }
        }
        Name::Ram => {
            let c = alarm(s.load.ram, [75, 90], t.teal);
            Look { fixed: Some((28.0, true)), ..base(icon(icon::RAM, c), label(share(s.load.ram), c)) }
        }
        Name::Net => {
            let rate = |f: fn((f64, f64)) -> f64| label(s.load.net.map_or("-".into(), |n| stats::rate(f(n))), t.dim);
            let down = Look { fixed: Some((32.0, false)), pads: [1.0, 5.0, 4.0, 0.0, 0.0, 0.0], ..base(icon(icon::DOWN, t.green), rate(|n| n.0)) };
            let up = Look { part: Part::Up, fixed: Some((32.0, false)), pads: [1.0, 4.0, 4.0, 0.0, 0.0, 4.0], chip: Some((0.0, -1.0)), ..base(icon(icon::UP, t.peach), rate(|n| n.1)) };
            return vec![down, up];
        }
        Name::Input if s.input.id.is_empty() => return vec![],
        Name::Input => {
            let (short, latin) = input::short(&s.input.id);
            base(icon(icon::KEYBOARD, t.dim), label(short, if latin { t.text } else { t.peach }))
        }
        Name::Bluetooth => {
            let (b, n) = (&s.bluetooth, s.bluetooth.paired.iter().filter(|d| d.connected).count());
            let off = b.access == bluetooth::Access::Allowed && !b.on;
            let (g, c) = if off { (icon::BLUETOOTH_OFF, t.dim) } else if n > 0 { (icon::BLUETOOTH_ON, t.accent) } else { (icon::BLUETOOTH, t.accent) };
            let l = if n > 0 && !off { label(n.to_string(), t.accent) } else { None };
            Look { pads: [1.0, 4.0, 4.0, 0.0, 4.0, 1.0], ..base(icon(g, c), l) }
        }
        Name::Sound => {
            // Without a number, so the island keeps its width; the menu has it.
            let o = &s.audio.output;
            let (g, c) = match o.volume.map(|v| (v * 100.0).round() as u32) {
                None if o.devices.is_empty() => return vec![],
                // A display with its own volume knob: any level would be made up.
                None => (icon::VOLUME[2], t.pink),
                Some(p) if o.muted || p == 0 => (icon::MUTE, t.dim),
                Some(p) => (icon::VOLUME[usize::from(p > 25) + usize::from(p > 60)], t.pink),
            };
            base(icon(g, c), None)
        }
        Name::Wifi => {
            let w = &s.wifi;
            let (g, c, l, lc) = if w.on && w.joined {
                (icon::WIFI, t.accent, w.ssid.as_deref().unwrap_or("Wi-Fi"), t.text)
            } else if let Some(i) = s.net.interface.as_deref().filter(|_| s.net.address.is_some()) {
                (if w.on { icon::WIFI } else { icon::WIFI_OFF }, t.dim, i, t.dim)
            } else {
                (icon::WIFI_OFF, t.red, if w.on { "Offline" } else { "off" }, t.dim)
            };
            base(icon(g, c), label(shorten(l, NETWORK), lc))
        }
        Name::Vpn => {
            let Some(v) = &s.net.vpn else { return vec![] };
            base(icon(icon::VPN, t.green), label(shorten(v, VPN), t.text))
        }
        Name::Battery => {
            let Some(b) = &s.battery else { return vec![] };
            let (level, mut c) = match b.percent {
                90.. => (4, t.green),
                65.. => (3, t.green),
                40.. => (2, t.yellow),
                15.. => (1, t.peach),
                _ => (0, t.red),
            };
            let mut g = icon::BATTERY[level];
            if b.charging {
                (g, c) = (icon::CHARGING, t.green);
            } else if b.full {
                (g, c) = (icon::BATTERY[4], t.green);
            } else if b.plugged {
                // On the adapter but held at a level: the true level, tinted to show the power.
                c = t.accent;
            }
            base(icon(g, c), label(format!("{}%", b.percent), t.dim))
        }
        Name::Clock => Look { pads: [3.0, 6.0, 4.0, 0.0, 6.0, 1.0], ..base(icon(icon::CALENDAR, t.yellow), label(s.clock.clone(), t.text)) },
    };
    vec![one]
}

/// Three characters at most, for a slot of fixed width.
fn share(percent: u32) -> String {
    if percent < 100 { format!("{percent}%") } else { "100".into() }
}

fn shorten(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.into() } else { s.chars().take(n - 1).collect::<String>().trim_end().to_owned() + "…" }
}

/// Room at an island's ends. An item with a highlight keeps it 3 away from the edge, so the
/// highlight's corners follow the island's.
fn ends(items: &mut [Look]) {
    if let Some(l) = items.first_mut().filter(|l| l.chip.is_some() && l.icon.is_some()) {
        // Items that announce no left edge of their own sit a point further in, as they always did.
        let total: f64 = if l.pads[0] >= 3.0 || matches!(l.part, Part::Item(Name::Cloud(_))) { 9.0 } else { 10.0 };
        (l.pads[0], l.pads[1]) = (3.0, total - 3.0);
        l.chip = l.chip.map(|c| (0.0, c.1));
    }
    if let Some(l) = items.last_mut().filter(|l| l.chip.is_some() && l.fixed.is_none()) {
        let total = if l.part == Part::Item(Name::Battery) { 10.0 } else { 9.0 };
        let inner = if l.label.is_some() { 4 } else { 2 };
        (l.pads[inner], l.pads[5]) = (total - 3.0, 3.0);
    }
}

fn island(names: &[Name], s: &State, display: u32, t: &Theme, width: &mut dyn FnMut(&Word) -> f64) -> Option<Island> {
    let mut items: Vec<Look> = names.iter().flat_map(|n| looks(*n, s, display, t)).collect();
    if items.is_empty() {
        return None;
    }
    ends(&mut items);
    let mut x = 0.0;
    let place = |l: Look| {
        let start = x + l.pads[0];
        let mut at = start;
        let mut icon_x = 0.0;
        if let Some(i) = &l.icon {
            icon_x = at + l.pads[1];
            at = icon_x + width(i) + l.pads[2];
        }
        let mut label_x = 0.0;
        if let Some(w) = &l.label {
            let text = width(w);
            label_x = at + l.pads[3];
            at = match l.fixed {
                Some((fixed, right)) => {
                    label_x += if right { fixed - text - l.pads[4] } else { 0.0 };
                    at + fixed
                }
                None => label_x + text + l.pads[4],
            };
        }
        x = at + l.pads[5];
        Placed { rect: Rect::new(start, (BAR - CHIP) / 2.0, at - start, CHIP), icon_x, label_x, look: l }
    };
    let items = items.into_iter().map(place).collect();
    Some(Island { rect: Rect::new(0.0, (BAR - ISLAND) / 2.0, x, ISLAND), items })
}

impl Island {
    fn shift(&mut self, dx: f64) {
        self.rect.x += dx;
        for i in &mut self.items {
            i.rect.x += dx;
            i.icon_x += dx;
            i.label_x += dx;
        }
    }
}

/// The longest names on the bar, in characters. With these the right side fits beside the camera of a
/// 16-inch MacBook Pro, whatever the names are.
const NETWORK: usize = 6;
const VPN: usize = 3;
const APP: usize = 16;
const TRACK: usize = 30;
/// Between an island and the camera housing.
const HOUSING_GAP: f64 = 6.0;

/// The same state with every text that comes and goes at its longest. Islands are put to the left or
/// right of the camera by this, so they do not jump across it when a number gets another digit.
fn fullest(s: &State) -> State {
    let mut s = s.clone();
    (s.wifi.on, s.wifi.joined, s.wifi.ssid) = (true, true, Some("W".repeat(NETWORK)));
    s.net.vpn = Some("W".repeat(VPN));
    if let Some(b) = &mut s.battery {
        b.percent = 100;
    }
    s.audio.output.volume = Some(1.0);
    s.bluetooth = bluetooth::State { access: bluetooth::Access::Allowed, on: true, nearby: vec![], paired: vec![bluetooth::Device { address: String::new(), name: String::new(), connected: true, kind: bluetooth::Kind::Other, battery: vec![] }] };
    s
}

/// All islands of a screen that is `screen` points wide. `notch` is the left and right edge of the
/// camera housing: islands that do not fit to the right of it go to its left, and so does the center.
/// If it gets too tight there, names are shortened first, then the leftmost of them are left out.
pub fn layout(c: &Config, s: &State, display: u32, screen: f64, notch: Option<(f64, f64)>, width: &mut dyn FnMut(&Word) -> f64) -> Vec<Island> {
    let mut side = |i: &[Vec<Name>], s: &State| i.iter().filter_map(|n| island(n, s, display, &c.theme, width)).collect::<Vec<_>>();
    let wide = |i: &[Island]| i.iter().map(|i| i.rect.w + ISLAND_GAP).sum::<f64>();
    // From left to right, starting at `x`.
    let place = |all: &mut [Island], mut x: f64| {
        for i in all {
            i.shift(x);
            x += i.rect.w + ISLAND_GAP;
        }
    };
    let (mut left, mut middle, mut right);
    if let Some((from, to)) = notch {
        let (full, mut split, mut end) = (fullest(s), c.right.len(), screen - MARGIN);
        while split > 0 {
            end -= wide(&side(&c.right[split - 1..split], &full));
            if end + ISLAND_GAP < to + HOUSING_GAP {
                break;
            }
            split -= 1;
        }
        right = side(&c.right[split..], s);
        let room = from - HOUSING_GAP + ISLAND_GAP - MARGIN;
        let mut tight = s.clone();
        (left, middle) = (vec![], vec![]);
        for (app, track) in [(APP, TRACK), (APP, 20), (12, 14), (8, 10)] {
            tight.app = shorten(&s.app, app);
            if let (Some(t), Some(m)) = (&mut tight.media, &s.media) {
                t.0 = shorten(&m.0, track);
            }
            left = side(&c.left, &tight);
            middle = side(&c.center, &tight);
            middle.append(&mut side(&c.right[..split], &tight));
            if wide(&left) + wide(&middle) <= room {
                break;
            }
        }
        while !middle.is_empty() && wide(&left) + wide(&middle) > room {
            middle.remove(0);
        }
        let start = from - HOUSING_GAP + ISLAND_GAP - wide(&middle);
        place(&mut middle, start);
    } else {
        (left, middle, right) = (side(&c.left, s), side(&c.center, s), side(&c.right, s));
        let total = wide(&middle) - ISLAND_GAP;
        let start = ((screen - total) / 2.0).round();
        if start < MARGIN + wide(&left) || start + total > screen - MARGIN - wide(&right) {
            middle.clear();
        }
        place(&mut middle, start);
    }
    place(&mut left, MARGIN);
    let start = screen - MARGIN + ISLAND_GAP - wide(&right);
    place(&mut right, start);
    left.append(&mut middle);
    left.append(&mut right);
    left
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;
    use crate::state::demo;
    use crate::text::Fonts;

    fn place(s: &State, screen: f64, notch: Option<(f64, f64)>) -> Vec<Island> {
        let c = config::read(config::BUILT_IN).unwrap();
        let mut f = Fonts::new(&c.font);
        layout(&c, s, 3, screen, notch, &mut |w| f.width(w))
    }
    fn find(all: &[Island], p: Part) -> (f64, f64) {
        let i = all.iter().flat_map(|i| &i.items).find(|i| i.look.part == p).unwrap_or_else(|| panic!("no {p:?}"));
        (i.rect.x, i.rect.w)
    }

    /// Measured with `sketchybar --query` on the bar that Rebar replaces. The right side has since been
    /// made narrower.
    #[test]
    fn same_places_as_the_old_bar() {
        let all = place(&demo(), 2560.0, None);
        assert_eq!(find(&all, Part::Item(Name::Apple)), (13.0, 23.0));
        assert_eq!(find(&all, Part::Workspace("Q".into())), (39.0, 35.0));
        assert_eq!(find(&all, Part::Item(Name::App)), (115.0, 60.0));
        assert_eq!(find(&all, Part::Item(Name::Clock)).0, 2394.0);
    }

    #[test]
    fn each_display_has_its_own_workspaces() {
        let mut s = demo(); // 9 on display 1, empty; Q and R on display 3.
        let t = Theme::default();
        let row = |s: &State, display| -> Vec<(String, Argb)> { looks(Name::Workspaces, s, display, &t).into_iter().map(|l| (l.label.unwrap().text, l.pill.unwrap().color)).collect() };
        let app = |s: &State, display| looks(Name::App, s, display, &t).len();
        let quiet = fade(t.accent, 0x59);
        assert_eq!(row(&s, 1), [("9".to_string(), quiet)]);
        assert_eq!(row(&s, 3), [("Q".to_string(), t.accent), ("R".to_string(), t.overlay)]);
        assert_eq!((app(&s, 1), app(&s, 3)), (0, 1));
        s.wm.focus("9");
        assert_eq!(row(&s, 1), [("9".to_string(), t.accent)]);
        assert_eq!(row(&s, 3), [("Q".to_string(), quiet), ("R".to_string(), t.overlay)]);
        assert_eq!((app(&s, 1), app(&s, 3)), (0, 0), "nothing is open there");
        s.wm = Default::default();
        assert_eq!((row(&s, 1).len(), app(&s, 1), app(&s, 3)), (0, 1, 1), "no window manager");
    }

    /// The built-in display of a 16-inch MacBook Pro.
    const LAPTOP: (f64, Option<(f64, f64)>) = (1728.0, Some((771.0, 956.0)));

    fn parts(all: &[Island]) -> Vec<Part> {
        let mut p: Vec<Part> = all.iter().flat_map(|i| &i.items).map(|i| i.look.part.clone()).collect();
        p.sort_by_key(|p| format!("{p:?}"));
        p
    }
    fn clear_of_the_camera(all: &[Island]) {
        assert!(all.iter().all(|i| i.rect.right() <= 765.0 || i.rect.x >= 962.0), "{all:?}");
        assert!(all.windows(2).all(|w| w[0].rect.right() + ISLAND_GAP <= w[1].rect.x), "they overlap");
        assert!(all[0].rect.x == MARGIN && all.last().unwrap().rect.right() <= 1718.0);
    }

    /// The right side looks the same everywhere, and names never widen it.
    #[test]
    fn long_names_end_without_a_gap() {
        assert_eq!(shorten("Cafe Guest", 6), "Cafe…");
        assert_eq!(shorten("Studio", 6), "Studio");
    }

    #[test]
    fn the_right_side_is_the_same_on_every_display() {
        let mut long = demo();
        long.wifi.ssid = Some("A Very Long Network Name Indeed".into());
        long.net.vpn = Some("A Very Long VPN Name".into());
        (long.load.cpu, long.load.ram) = (100, 100);
        long.battery.as_mut().unwrap().percent = 100;
        let from_the_right = |s: &State, screen: f64, notch| -> Vec<(Part, f64, f64)> {
            let all = place(s, screen, notch);
            let right = all.iter().filter(|i| i.rect.x > screen / 2.0);
            right.flat_map(|i| &i.items).map(|i| (i.look.part.clone(), screen - i.rect.x, i.label_x - i.rect.x)).collect()
        };
        for s in [demo(), long.clone(), fullest(&demo())] {
            clear_of_the_camera(&place(&s, LAPTOP.0, LAPTOP.1));
            let (wide, notched) = (from_the_right(&s, 2560.0, None), from_the_right(&s, LAPTOP.0, LAPTOP.1));
            assert_eq!(wide.len(), 14, "nothing is left out");
            assert_eq!(wide, notched);
        }
        let start = |s: &State| place(s, 2560.0, None)[1].rect.x;
        assert!(start(&long) >= start(&fullest(&demo())), "that is as wide as it gets");
    }

    /// On a smaller display the islands that do not fit go to the left of the camera.
    #[test]
    fn a_smaller_display() {
        let all = place(&demo(), 1512.0, Some((663.0, 848.0)));
        assert!(all.iter().all(|i| i.rect.right() <= 657.0 || i.rect.x >= 854.0));
        assert_eq!(parts(&all), parts(&place(&demo(), 2560.0, None)));
    }

    #[test]
    fn a_crowd_of_workspaces_stays_clear() {
        let mut s = demo();
        s.app = "An App With a Very Long Name".into();
        s.media = Some(("A Song With a Fairly Long Title - Some Artist".into(), "Music".into()));
        for n in ["A", "B", "C", "D", "E", "F", "G"] {
            s.wm.spaces.push(Space { name: n.into(), occupied: true, ..Space::default() });
        }
        let all = place(&s, LAPTOP.0, LAPTOP.1);
        clear_of_the_camera(&all);
        find(&all, Part::Item(Name::Cpu));
    }

    #[test]
    fn volume_and_battery_icons() {
        let c = config::read(config::BUILT_IN).unwrap();
        let mut s = demo();
        let icon = |s: &State, n| looks(n, s, 3, &c.theme)[0].icon.clone().unwrap().text;
        s.audio.output.volume = Some(0.2);
        assert_eq!(icon(&s, Name::Sound), icon::VOLUME[0]);
        s.audio.output.muted = true;
        assert_eq!(icon(&s, Name::Sound), icon::MUTE);
        s.battery.as_mut().unwrap().percent = 70;
        assert_eq!(icon(&s, Name::Battery), icon::BATTERY[3]);
        s.battery.as_mut().unwrap().charging = true;
        assert_eq!(icon(&s, Name::Battery), icon::CHARGING);
    }
}
